use crate::turn_error::Problem;
use crate::{State, chat::Chat, codex::Server, items::Item};
use rune::Tx;
use serde_json::{Value, json};
use std::time::{Duration, SystemTime};
use std::{collections::HashMap, io, path::PathBuf, sync::mpsc::TryRecvError};

#[derive(Clone, Copy)]
pub enum Request {
    Account(crate::account::Request),
    Settings(crate::config::Request),
    Project(usize),
    Probe,
    Models,
    Threads,
    Turns(usize, u64),
    Fork(usize),
    BeforeCompact(usize),
    BeforeRevert(usize, usize),
    Revert(usize),
    Start(usize),
    Resume(usize),
    Mode(usize, crate::preferences::Generative),
    Send(usize),
    Steer(usize),
    Stop(usize),
    Name,
    Compact(usize),
    Modes,
    NewPlan(usize),
    PreparePlan(usize, usize),
    Read(usize),
    Interaction(crate::requests::Request),
    Sidebar(crate::sidebar::Request),
    Composer(crate::composer::Request),
    Hub(crate::hub::Request),
    Git(crate::git::Request),
    Search(crate::search::Request),
}
impl Request {
    fn method(self) -> &'static str {
        match self {
            Self::Account(r) => r.method(),
            Self::Settings(r) => r.method(),
            Self::Project(_) => "config/read",
            Self::Probe => "thread/loaded/list",
            Self::Models => "model/list",
            Self::Threads => "thread/list",
            Self::Turns(..) => "thread/turns/list",
            Self::Start(_) => "thread/start",
            Self::Mode(..) => "thread/inject_items",
            Self::Fork(_) => "thread/fork",
            Self::Revert(_) => "thread/revert",
            Self::BeforeCompact(_) | Self::BeforeRevert(..) | Self::Resume(_) => "thread/resume",
            Self::Send(_) => "turn/start",
            Self::Steer(_) => "turn/steer",
            Self::Stop(_) => "turn/interrupt",
            Self::Name => "thread/name/set",
            Self::Compact(_) => "thread/compact/start",
            Self::Modes => "collaborationMode/list",
            Self::NewPlan(_) => "thread/start",
            Self::PreparePlan(..) => "thread/prepareApprovedPlan",
            Self::Read(_) => "thread/read",
            Self::Interaction(r) => r.method(),
            Self::Sidebar(r) => r.method(),
            Self::Composer(r) => r.method(),
            Self::Hub(r) => r.method(),
            Self::Git(r) => r.method(),
            Self::Search(r) => r.method(),
        }
    }
}
struct UsageProbe {
    chat: usize,
    thread: String,
    job: rune::Latest<Option<Value>>,
}
#[derive(Default)]
pub struct Connection {
    pub server: Option<Server>,
    pub ready: bool,
    pub diagnostics: crate::codex::Logs,
    pub serial: u64,
    pub version: String,
    pub focus_prompt: bool,
    restore_done: bool,
    next_check: Option<SystemTime>,
    probe: Option<SystemTime>,
    handshake: Option<SystemTime>,
    pub open: Option<(usize, String)>,
    pub open_restoring: bool,
    pub restoring_select: bool,
    reading: HashMap<String, usize>,
    pending: HashMap<u64, Request>,
    pub threads: HashMap<String, usize>,
    pub cursor: Option<String>,
    pub loading: bool,
    pub select_branch: Option<(usize, usize)>,
    usage_probe: Option<UsageProbe>,
}
impl Connection {
    pub fn logs(&self) -> String {
        self.diagnostics.text()
    }
}
fn string(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}
fn list(v: &Value) -> impl DoubleEndedIterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
impl State {
    pub fn open_thread(&mut self, thread: &str) {
        self.menu = None;
        self.rpc.open = Some((self.active, thread.into()));
        self.rpc.open_restoring = false;
        self.preview_thread(thread);
    }
    pub fn preview_thread(&mut self, thread: &str) {
        if !self.rpc.ready
            || self.rpc.threads.contains_key(thread)
            || self.rpc.reading.contains_key(thread)
        {
            return;
        }
        let serial = self.rpc.serial as usize + 1;
        self.rpc.reading.insert(thread.into(), serial);
        self.request(
            Request::Read(serial),
            json!({"threadId":thread,"includeTurns":false}),
        );
    }
    pub fn reconnect(&mut self) {
        self.menu = None;
        if self.rpc.server.is_some() {
            self.disconnect(io::Error::other("正在重新连接"));
        }
        self.error = None;
        self.details = false;
        self.connect();
    }
    pub fn connect(&mut self) {
        if self.rpc.server.is_some() {
            return;
        }
        match Server::start(
            self.waker.as_ref().unwrap().clone(),
            &self.prefs.codex,
            self.rpc.diagnostics.clone(),
        ) {
            Ok(server) => {
                self.rpc.server = Some(server);
                self.rpc.handshake = Some(SystemTime::now() + Duration::from_secs(25));
            }
            Err(e) => self.error = Some(format!("无法启动 Codex，{e}")),
        }
    }
    pub fn fetching_history(&self, id: usize) -> bool {
        self.rpc.pending.values().any(|req| {
            matches!(req, Request::Turns(chat, generation)
            if *chat == id && *generation == self.chats[id].history.generation)
        })
    }
    pub fn request(&mut self, req: Request, params: Value) {
        if !self.rpc.ready {
            self.failed_request(req, &json!({"message":"Codex 尚未连接，请重新连接。"}));
            return;
        }
        self.rpc.serial += 1;
        let id = self.rpc.serial;
        self.rpc.pending.insert(id, req);
        if let Err(e) = self
            .rpc
            .server
            .as_mut()
            .unwrap()
            .send(json!({"id":id,"method":req.method(),"params":params}))
        {
            self.disconnect(e);
        }
    }
    pub fn threads(&mut self) {
        if self.rpc.loading {
            return;
        }
        self.nav.invalidate();
        self.rpc.loading = true;
        self.request(
            Request::Threads,
            json!({
                "cursor":self.rpc.cursor, "limit":80, "sortKey":"recency_at", "modelProviders":[],
                "sourceKinds":["cli","appServer","vscode","subAgentThreadSpawn"]
            }),
        );
    }
    pub fn disconnect(&mut self, error: io::Error) {
        self.nav.invalidate();
        self.rpc.ready = false;
        self.rpc.probe = None;
        self.rpc.next_check = None;
        self.rpc.handshake = None;
        self.rpc.server = None;
        self.rpc.pending.clear();
        self.rpc.reading.clear();
        self.rpc.open = None;
        self.rpc.open_restoring = false;
        self.rpc.restoring_select = false;
        self.rpc.select_branch = None;
        self.rpc.usage_probe = None;
        self.magpie.reset();
        crate::requests::disconnect(self);
        crate::composer::disconnect(self);
        crate::sidebar::disconnect(self);
        crate::hub::disconnect(self);
        crate::git::disconnect(self);
        crate::account::disconnect(self);
        crate::config::disconnect(self);
        self.config.collaboration = false;
        self.search = Default::default();
        self.config.writing = false;
        self.rpc.loading = false;
        for id in 0..self.chats.len() {
            if self.chats[id].sending.is_some() {
                self.chats[id].fail_send(format!("Codex 连接中断，{error}"));
                self.save_draft(id);
            } else if self.chats[id].busy() {
                self.chats[id].restore();
                self.chats[id].issue = Some(Problem::new(
                    &json!({"message":format!("Codex 连接中断，{error}")}),
                    false,
                ));
                self.save_draft(id);
            }
            let c = &mut self.chats[id];
            c.pending_echo = None;
            c.sending_echoed = false;
            if let Some(turn) = c.turn.take() {
                c.history.finish_turn(&turn);
            }
            c.resumed = false;
            c.usage_loaded = false;
            c.route_fetched = false;
            c.metrics.clear_live();
            c.compacting = false;
            c.loading = false;
            c.approvals.clear();
            c.plan = Default::default();
            c.abort_revert();
            c.status.clear();
            self.park_history(id);
        }
        self.error = Some(format!("Codex 连接中断，{error}"));
    }
    fn failed_request(&mut self, req: Request, error: &Value) {
        self.nav.activity_changed();
        match req {
            Request::Probe => {
                self.rpc.probe = None;
                return;
            }
            Request::Project(id)
            | Request::Start(id)
            | Request::Resume(id)
            | Request::Mode(id, _)
            | Request::Send(id)
            | Request::Steer(id) => {
                let c = &mut self.chats[id];
                if c.sending.is_some() {
                    let message = error["message"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("发送失败")
                        .to_owned();
                    c.fail_send(message);
                } else {
                    c.restore();
                    c.issue = Some(Problem::new(error, false));
                }
                self.save_draft(id);
                self.park_history(id);
                return;
            }
            Request::Turns(id, _) => {
                let c = &mut self.chats[id];
                c.loading = false;
                c.failed = true;
                if !c.queue.is_empty() {
                    c.paused = true;
                }
                self.park_history(id);
            }
            Request::BeforeCompact(id) | Request::Compact(id) => {
                self.chats[id].compacting = false;
            }
            Request::Fork(id) | Request::BeforeRevert(id, _) | Request::Revert(id) => {
                if !matches!(req, Request::Fork(_)) {
                    crate::git::reverted(self, id, false);
                }
                self.chats[id].loading = false;
                self.chats[id].abort_revert();
                self.advance(id);
            }
            Request::Stop(id) => self.chats[id].stopping = false,
            Request::Threads => self.rpc.loading = false,
            Request::Read(token) => {
                let open = self
                    .rpc
                    .open
                    .as_ref()
                    .is_some_and(|(_, id)| self.rpc.reading.get(id) == Some(&token));
                self.rpc.reading.retain(|_, v| *v != token);
                if !open {
                    return;
                }
                self.rpc.open = None;
            }
            Request::NewPlan(id) => self.chats[id].plan.cancel(),
            Request::PreparePlan(id, dest) => {
                self.chats[id].plan.cancel();
                self.chats[dest].loading = false;
            }
            Request::Account(r) => return crate::account::failed(self, r, error),
            Request::Settings(r) => return crate::config::failed(self, r, error),
            Request::Interaction(r) => return crate::requests::failed(self, r, error),
            Request::Sidebar(r) => return crate::sidebar::failed(self, r, error),
            Request::Composer(r) => return crate::composer::failed(self, r, error),
            Request::Hub(r) => return crate::hub::failed(self, r, error),
            Request::Git(r) => return crate::git::failed(self, r, error),
            Request::Search(r) => return crate::search::failed(self, r, error),
            _ => (),
        }
        let message = error["message"].as_str().unwrap_or("请求失败");
        self.error = Some(format!("{} • {message}", req.method()));
    }
    fn health(&mut self, now: SystemTime, tx: &mut Tx) -> bool {
        if self.rpc.server.is_none() {
            return false;
        }
        if let Some(due) = self.rpc.handshake {
            if now >= due {
                self.disconnect(io::Error::other("Codex 初始化超时"));
                return true;
            }
            tx.wake_after(due.duration_since(now).unwrap_or_default());
            return false;
        }
        if !self.rpc.ready {
            return false;
        }
        let interval = Duration::from_secs(30);
        let due = self.rpc.next_check.get_or_insert(now + interval);
        if now >= *due || due.duration_since(now).is_ok_and(|d| d > interval) {
            *due = now + interval;
            if self.rpc.probe.is_some() {
                // A pending deadline may have elapsed entirely during sleep.
                self.rpc.probe = Some(now + Duration::from_secs(12));
            } else {
                self.rpc.probe = Some(now + Duration::from_secs(12));
                self.request(Request::Probe, json!({"limit":1}));
            }
        }
        if let Some(deadline) = self.rpc.probe.or(self.rpc.next_check) {
            if now >= deadline {
                self.reconnect();
                tx.request_poll();
                return true;
            }
            tx.wake_after(deadline.duration_since(now).unwrap_or_default());
        }
        false
    }
    pub fn ensure_usage(&mut self) {
        let id = self.active;
        let Some(c) = self.chats.get(id) else {
            return;
        };
        if c.resumed || c.usage_loaded || c.deleted {
            return;
        }
        let (Some(thread), Some(path), Some(waker)) = (
            c.thread.as_ref(),
            c.rollout_path.as_ref(),
            self.waker.as_ref(),
        ) else {
            return;
        };
        if self
            .rpc
            .usage_probe
            .as_ref()
            .is_some_and(|p| p.chat == id && p.thread == *thread)
        {
            return;
        }
        let job = rune::Latest::new(waker.clone());
        job.request(path.clone(), crate::rollout_usage::read_latest);
        self.rpc.usage_probe = Some(UsageProbe {
            chat: id,
            thread: thread.clone(),
            job,
        });
    }
    pub fn poll_server(&mut self, tx: &mut Tx) -> bool {
        let mut selected = false;
        if let Some(result) = self.rpc.usage_probe.as_ref().and_then(|p| p.job.take()) {
            let probe = self.rpc.usage_probe.take().unwrap();
            if let Some(c) = self.chats.get_mut(probe.chat)
                && c.thread.as_deref() == Some(probe.thread.as_str())
            {
                c.usage_loaded = true;
                if let Some(usage) = result
                    && (!c.resumed || c.usage.is_null())
                {
                    c.usage = usage;
                    selected = true;
                }
            }
        }
        if let Some((source, thread)) = &self.rpc.open
            && let Some(&id) = self.rpc.threads.get(thread)
        {
            let restoring = std::mem::take(&mut self.rpc.open_restoring);
            if self.active == *source && !self.chats[id].deleted {
                self.rpc.restoring_select = restoring;
                self.select(id, tx);
                self.rpc.restoring_select = false;
                selected = true;
            }
            self.rpc.open = None;
        }
        if self.rpc.focus_prompt {
            self.rpc.focus_prompt = false;
            tx.focus("prompt", false);
            selected = true;
        }
        let start = std::time::Instant::now();
        for n in 0..128 {
            if n != 0 && start.elapsed() >= Duration::from_millis(3) {
                break;
            }
            let Some(server) = self.rpc.server.as_ref() else {
                self.ensure_usage();
                return selected;
            };
            let event = match server.events.try_recv() {
                Ok(v) => v,
                Err(TryRecvError::Empty) => {
                    self.ensure_usage();
                    return self.health(SystemTime::now(), tx) || selected;
                }
                Err(TryRecvError::Disconnected) => Err(io::Error::other("本地进程已退出")),
            };
            if let Err(e) = event.and_then(|v| self.receive(v).map(|changed| selected |= changed)) {
                self.disconnect(e);
                return true;
            }
            if self.rpc.focus_prompt || self.rpc.open.is_some() {
                tx.request_poll();
            }
            if let Some((source, branch)) = self.rpc.select_branch.take()
                && self.active == source
                && !self.settings
                && self.viewer.is_none()
            {
                self.select(branch, tx);
                selected = true;
            }
        }
        self.ensure_usage();
        tx.request_poll();
        selected
    }
    fn receive(&mut self, event: Value) -> io::Result<bool> {
        if let Some(method) = event["method"].as_str() {
            let p = &event["params"];
            let thread = p["threadId"]
                .as_str()
                .or_else(|| p["conversationId"].as_str());
            let mut id = thread.and_then(|t| self.rpc.threads.get(t)).copied();
            if let Some(call) = event.get("id") {
                if let Some(t) = thread
                    && id.is_none()
                {
                    self.preview_thread(t);
                    self.register(&json!({"id":t,"name":"待处理的请求"}));
                    id = self.rpc.threads.get(t).copied();
                }
                if let Some(id) = id
                    && p["turnId"]
                        .as_str()
                        .is_none_or(|turn| self.chats[id].turn.as_deref() == Some(turn))
                {
                    self.chats[id].clear_retry_notice();
                }
                if !id.is_some_and(|id| crate::requests::receive(self, id, call, method, p)) {
                    self.error = Some(format!("无法处理该交互请求 {method}"));
                    self.rpc.server.as_mut().unwrap().send(json!({"id":call,"error":{"code":-32601,"message":"Unsupported client request"}}))?;
                }
            } else {
                if method.starts_with("item/")
                    && (method.ends_with("/delta") || method.ends_with("Delta"))
                {
                    let Some(id) = id else {
                        return Ok(false);
                    };
                    let retrying = self.chats[id]
                        .issue
                        .as_ref()
                        .is_some_and(|issue| issue.retrying);
                    let defer_reply = id == self.active
                        && method == "item/agentMessage/delta"
                        && !retrying
                        && !crate::timeline::redraw_reply(self, p);
                    self.notification(id, method, p);
                    if method == "item/reasoning/textDelta" {
                        crate::timeline::notify(self, method, p);
                    }
                    return Ok(!self.settings
                        && !defer_reply
                        && (id == self.active
                            || thread.is_some_and(|t| {
                                self.current().history.agent_events.contains_key(t)
                            })));
                }
                if method == "thread/started" {
                    self.register(&p["thread"]);
                }
                if let Some(id) = id {
                    self.notification(id, method, p);
                }
                crate::requests::notify(self, method, p);
                crate::sidebar::notify(self, method, p);
                crate::composer::notify(self, method, p);
                crate::hub::notify(self, method, p);
                crate::git::notify(self, method, p);
                crate::search::notify(self, method, p);
                crate::timeline::notify(self, method, p);
                crate::desktop::notify(self, method, p);
                crate::account::notify(self, method, p);
                crate::config::notify(self, method, p);
                if let Some(id) = id
                    && matches!(
                        method,
                        "turn/completed"
                            | "thread/status/changed"
                            | "thread/closed"
                            | "serverRequest/resolved"
                            | "item/completed"
                            | "hook/completed"
                    )
                {
                    self.park_history(id);
                }
            }
            return Ok(true);
        }
        if event["id"] == "initialize" {
            if event["error"].is_object() {
                return Err(io::Error::other("初始化失败"));
            }
            self.rpc
                .server
                .as_mut()
                .unwrap()
                .send(json!({"method":"initialized"}))?;
            self.config.models.clear();
            self.rpc.cursor = None;
            self.rpc.ready = true;
            self.rpc.handshake = None;
            self.rpc.version = string(&event["result"]["userAgent"]).unwrap_or_default();
            self.config.home = event["result"]["codexHome"].as_str().map(PathBuf::from);
            self.toast("Codex 已连接");
            self.request(Request::Models, json!({}));
            self.threads();
            self.request(Request::Modes, json!({}));
            crate::account::ready(self);
            crate::config::ready(self);
            crate::hub::ready(self);
            crate::sidebar::ready(self);
            crate::composer::ready(self);
            if self.rpc.restore_done {
                if let Some(thread) = self.current().thread.clone() {
                    self.request(
                        Request::Read(0),
                        json!({"threadId":thread,"includeTurns":false}),
                    );
                    if !self.current().read && !self.current().loading {
                        self.earlier();
                    }
                }
            } else {
                self.rpc.restore_done = true;
                if let Some(t) = self.prefs.last_thread.clone() {
                    self.open_thread(&t);
                    self.rpc.open_restoring = true;
                }
            }
            return Ok(true);
        }
        if let Some(request) = event["id"]
            .as_u64()
            .and_then(|i| self.rpc.pending.remove(&i))
        {
            if let Request::Turns(id, generation) = request
                && self.chats[id].history.generation != generation
            {
                return Ok(false);
            }
            if let Some(error) = event.get("error").filter(|v| v.is_object()) {
                self.failed_request(request, error);
                return Ok(true);
            } else {
                self.response(request, &event["result"])?;
                return Ok(!matches!(request, Request::Probe));
            }
        }
        Ok(false)
    }
    pub fn register(&mut self, t: &Value) {
        let Some(thread) = string(&t["id"]) else {
            return;
        };
        let id = *self.rpc.threads.entry(thread.clone()).or_insert_with(|| {
            self.chats.push(Chat::default());
            self.chats.len() - 1
        });
        let c = &mut self.chats[id];
        if c.deleted {
            return;
        }
        let fresh = c.thread.is_none();
        let prev_updated = c.metadata_updated;
        if !fresh
            && t["updatedAt"]
                .as_i64()
                .is_some_and(|time| time < c.metadata_updated)
        {
            return;
        }
        c.metadata_updated = t["updatedAt"].as_i64().unwrap_or(c.metadata_updated);
        if let Some(path) = t["path"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            && c.rollout_path.as_ref() != Some(&path)
        {
            c.rollout_path = Some(path);
            c.usage_loaded = false;
        }
        if !fresh && !c.resumed && c.metadata_updated > prev_updated {
            c.usage_loaded = false;
            c.route_fetched = false;
        }
        if let Some(provider) = string(&t["modelProvider"]).filter(|s| !s.is_empty()) {
            c.model_provider = Some(provider);
        }
        c.project = PathBuf::from(t["cwd"].as_str().unwrap_or_default());
        c.section = t["section"].clone();
        c.thread = Some(thread.clone());
        c.preview = string(&t["preview"]).unwrap_or_default();
        let source = &t["source"]["subAgent"];
        let spawn = &source["thread_spawn"];
        c.parent = string(&t["parentThreadId"])
            .or_else(|| string(&spawn["parent_thread_id"]))
            .or_else(|| string(&t["attachedToThreadId"]));
        c.subagent = !source.is_null() || c.parent.is_some();
        c.nickname = string(&t["agentNickname"])
            .or_else(|| string(&spawn["agent_nickname"]))
            .unwrap_or_default();
        c.agent_role = string(&t["agentRole"])
            .or_else(|| string(&spawn["agent_role"]))
            .unwrap_or_default();
        c.name = string(&t["name"]).unwrap_or_else(|| c.nickname.clone());
        c.branch = string(&t["gitInfo"]["branch"]).unwrap_or_default();
        c.updated = t["recencyAt"]
            .as_i64()
            .or_else(|| t["updatedAt"].as_i64())
            .unwrap_or_default();
        c.update_status(&t["status"]);
        c.resolved_model = string(&t["model"]);
        if fresh {
            c.options.model = string(&t["model"]);
            c.options.effort = string(&t["reasoningEffort"]);
            c.options.plan = self.prefs.plan_threads.contains(&thread);
        }
        crate::sidebar::resolve_project(self, id, string(&t["projectId"]));
    }
    fn response(&mut self, req: Request, r: &Value) -> io::Result<()> {
        match req {
            Request::Probe => self.rpc.probe = None,
            Request::Account(rpc) => crate::account::response(self, rpc, r),
            Request::Settings(rpc) => crate::config::response(self, rpc, r),
            Request::Project(id) => {
                let c = &self.chats[id];
                if c.stopping {
                    let c = &mut self.chats[id];
                    c.restore();
                    c.failed = false;
                    self.save_draft(id);
                    return Ok(());
                }
                let existing = r["config"]["developer_instructions"]
                    .as_str()
                    .unwrap_or_default();
                self.chats[id].generative = Some(self.prefs.generative);
                let mut params = json!({"cwd":self.chats[id].project,"projectId":self.chats[id].project_id,"developerInstructions":crate::parts::instructions(existing,self.prefs.generative)});
                let config = self.chats[id]
                    .sending
                    .as_ref()
                    .unwrap()
                    .options
                    .controls
                    .config();
                if config != json!({}) {
                    params["config"] = config;
                }
                self.request(Request::Start(id), params);
            }
            Request::Mode(id, mode) => {
                self.chats[id].generative = Some(mode);
                self.dispatch(id);
            }
            Request::Models => {
                self.config.models.extend(list(&r["data"]).cloned());
                if self.menu == Some(crate::Menu::Model) {
                    self.refresh_models();
                }
                if let Some(cursor) = r["nextCursor"].as_str() {
                    self.request(Request::Models, json!({"cursor":cursor}));
                }
            }
            Request::Threads => {
                self.nav.invalidate();
                self.rpc.loading = false;
                self.rpc.cursor = string(&r["nextCursor"]);
                for t in list(&r["data"]) {
                    self.register(t);
                }
                crate::sidebar::receipts(self, &r["readStates"]);
                if self.rpc.cursor.is_some()
                    && !crate::sidebar::server_pins(self)
                    && self
                        .prefs
                        .pinned
                        .iter()
                        .any(|id| !self.rpc.threads.contains_key(id))
                {
                    self.threads();
                }
            }
            Request::Fork(id) => {
                let thread = string(&r["thread"]["id"])
                    .ok_or_else(|| io::Error::other("分支缺少会话 ID"))?;
                self.register(&r["thread"]);
                let branch = self.rpc.threads[&thread];
                self.chats[id].loading = false;
                let options = self.chats[id].options.clone();

                let c = &mut self.chats[branch];

                c.resumed_from(r);
                c.options = options;

                self.rpc.select_branch = Some((id, branch));
                self.advance(id);
            }
            Request::BeforeCompact(id) => {
                self.chats[id].resumed_from(r);
                self.start_compact(id);
            }
            Request::BeforeRevert(id, item) => {
                self.chats[id].resumed_from(r);
                self.revert(id, item);
            }
            Request::Revert(id) => {
                self.discard_history(id);
                let c = &mut self.chats[id];
                c.generative = None;
                c.usage = Value::Null;
                c.metrics = Default::default();
                c.route = None;
                c.route_fetched = false;
                c.usage_loaded = false;
                c.preview = string(&r["thread"]["preview"]).unwrap_or_default();
                c.cursor = string(&r["turnsBackwardsCursor"]);
                c.completed_turn = None;
                c.pending_echo = None;
                c.sending_echoed = false;
                c.failed_send = None;
                c.issue = None;
                c.retry = None;
                if id == self.active {
                    self.menu = None;
                }
                crate::git::reverted(self, id, true);
                if let Some(resend) = self.chats[id].after_revert.take() {
                    let c = &mut self.chats[id];
                    c.queue.push_front(resend.message);
                    c.paused = false;
                    self.save_draft(id);
                }
                self.load_turns(id);
            }
            Request::Turns(id, _) => {
                let c = &mut self.chats[id];
                let mut items = vec![];
                for turn in list(&r["data"]).rev() {
                    let key = turn["id"].as_str().unwrap_or_default();
                    let timing = c.history.turns.entry(key.to_owned()).or_default();
                    timing.update(turn);
                    items.extend(
                        list(&turn["items"])
                            .filter_map(|i| Item::parse(key, i, false))
                            .inspect(|item| timing.observe(item)),
                    );
                }
                if !c.read && r["data"][0]["status"] == "failed" {
                    c.issue = Some(Problem::new(&r["data"][0]["error"], false));
                }
                let cursor = if c.read { c.cursor.take() } else { None };
                c.history.prepend_page(items, cursor);
                c.pending_echo = None;
                c.loading = false;
                c.read = true;
                c.failed = c.issue.as_ref().is_some_and(|issue| !issue.retrying);
                c.cursor = string(&r["nextCursor"]);
                crate::git::turns(self, id, r);
                crate::requests::restore(self, id);
                crate::timeline::reindexed(self, id);
                self.advance(id);
                self.park_history(id);
            }
            Request::Start(id) | Request::Resume(id) => {
                let thread =
                    string(&r["thread"]["id"]).ok_or_else(|| io::Error::other("缺少会话 ID"))?;
                if matches!(req, Request::Start(_)) {
                    if let Some(&other) = self.rpc.threads.get(&thread)
                        && other != id
                    {
                        self.adopt_history(other, id);
                    }
                    self.assign_thread(id, thread.clone());
                    if self.active == id {
                        self.prefs.last_thread = Some(thread.clone());
                    }
                    if self.chats[id].options.plan {
                        self.prefs.plan_threads.insert(thread.clone());
                        self.save_prefs();
                    }
                }
                let c = &mut self.chats[id];
                c.resumed_from(r);
                if let Some(provider) = string(&r["thread"]["modelProvider"])
                    .or_else(|| string(&r["modelProvider"]))
                    .filter(|s| !s.is_empty())
                {
                    c.model_provider = Some(provider);
                }
                c.thread_config = c.sending.as_ref().unwrap().options.controls.config();
                c.read = true;
                c.branch = string(&r["thread"]["gitInfo"]["branch"]).unwrap_or_default();
                if c.preview.is_empty() {
                    c.preview = c.sending.as_ref().unwrap().draft.summary();
                }
                self.rpc.threads.insert(thread.clone(), id);
                crate::sidebar::resolve_project(self, id, string(&r["thread"]["projectId"]));
                self.dispatch(id);
            }
            Request::Send(id) => {
                let c = &mut self.chats[id];
                let turn =
                    string(&r["turn"]["id"]).ok_or_else(|| io::Error::other("缺少轮次 ID"))?;
                if let Some(policy) = &mut c.policy {
                    policy
                        .applied
                        .clone_from(&c.sending.as_ref().unwrap().options.controls);
                }
                let sent = c.sending.take();
                c.retry = sent.as_ref().map(|message| message.options.clone());
                let echoed = std::mem::take(&mut c.sending_echoed);
                if !echoed
                    && c.completed_turn.as_ref() != Some(&turn)
                    && let Some(message) = sent
                {
                    c.pending_echo = Some(crate::chat::PendingEcho {
                        id: message.id,
                        draft: message.draft,
                    });
                }
                self.save_draft(id);
                let c = &mut self.chats[id];
                // Completion may precede the response to turn/start on a fast local server.
                if c.completed_turn.as_ref() == Some(&turn) {
                    c.pending_echo = None;
                    if !c.failed {
                        c.retry = None;
                    }
                    self.advance(id);
                    self.park_history(id);
                    return Ok(());
                }
                let interrupt = c.stopping && c.turn.is_none();
                c.turn = Some(turn);
                if interrupt {
                    self.interrupt(id);
                } else {
                    self.advance(id);
                }
            }
            Request::Steer(id) => {
                let c = &mut self.chats[id];
                let sent = c.sending.take();
                let echoed = std::mem::take(&mut c.sending_echoed);
                if !echoed && let Some(message) = sent {
                    c.pending_echo = Some(crate::chat::PendingEcho {
                        id: message.id,
                        draft: message.draft,
                    });
                }
                self.save_draft(id);
                self.advance(id);
                self.park_history(id);
            }
            Request::Modes => {
                self.config.collaboration = list(&r["data"]).any(|m| m["mode"] == "plan")
            }
            Request::NewPlan(id) => self.prepare_plan(id, r),
            Request::PreparePlan(id, dest) => self.plan_prepared(id, dest, r),
            Request::Read(token) => {
                self.rpc.reading.retain(|_, v| *v != token);
                self.register(&r["thread"]);
                crate::sidebar::receipt(self, &r["thread"]["id"], &r["readState"]);
            }
            Request::Interaction(req) => crate::requests::response(self, req, r),
            Request::Sidebar(req) => crate::sidebar::response(self, req, r),
            Request::Composer(req) => crate::composer::response(self, req, r),
            Request::Hub(req) => crate::hub::response(self, req, r),
            Request::Git(req) => crate::git::response(self, req, r),
            Request::Search(req) => crate::search::response(self, req, r),
            _ => (),
        }
        Ok(())
    }
    fn notification(&mut self, id: usize, method: &str, p: &Value) {
        let c = &mut self.chats[id];
        let turn = p["turnId"].as_str().unwrap_or_default();
        if (c.turn.as_deref() == Some(turn)
            && (method.starts_with("item/")
                || matches!(method, "turn/plan/updated" | "turn/diff/updated")
                || method.ends_with("/delta")))
            || method == "turn/started"
            || (method == "serverRequest/resolved"
                && c.approvals.iter().any(|a| a.id == p["requestId"]))
        {
            c.clear_retry_notice();
        }
        if matches!(method, "turn/started" | "turn/completed")
            && let Some(key) = p["turn"]["id"].as_str()
        {
            c.history
                .turns
                .entry(key.into())
                .or_default()
                .update(&p["turn"]);
        }
        match method {
            "thread/status/changed" => c.update_status(&p["status"]),
            "thread/compacted" => c.compacting = false,
            "thread/name/updated" => c.name = string(&p["threadName"]).unwrap_or_default(),
            "thread/tokenUsage/updated" => {
                c.usage = p["tokenUsage"].clone();
                c.usage_loaded = true;
                c.metrics.on_usage(&c.usage);
            }
            "serverRequest/resolved" => c.approvals.retain(|pending| pending.id != p["requestId"]),
            "error" if c.turn.as_deref() == Some(turn) => {
                let retrying = p["willRetry"] == true;
                c.issue = Some(Problem::new(&p["error"], retrying));
            }
            "turn/plan/updated" if c.turn.as_deref() == Some(turn) => c.plan.update(p),
            "turn/started" => {
                c.plan.finish();
                c.metrics.on_turn_start(std::time::Instant::now());
                let interrupt = c.stopping && c.turn.is_none();
                c.turn = string(&p["turn"]["id"]);
                c.updated = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs() as i64;
                if interrupt {
                    self.interrupt(id);
                }
            }
            "turn/completed" => {
                c.compacting = false;
                if c.turn.as_deref() != p["turn"]["id"].as_str() {
                    return;
                }
                if let Some(turn) = &c.turn {
                    c.history.finish_turn(turn);
                }
                c.plan.finish();
                c.metrics.on_turn_end(std::time::Instant::now());
                if id == self.active {
                    self.magpie.request_final_sync(id);
                }
                c.completed_turn = c.turn.take();
                c.pending_echo = None;
                c.stopping = false;
                c.approvals.clear();
                c.failed = p["turn"]["status"] == "failed";
                if c.failed {
                    c.paused = true;
                    c.issue = Some(Problem::finish(&p["turn"]["error"], c.issue.take()));
                } else {
                    c.issue = None;
                    c.retry = None;
                    self.advance(id);
                }
                self.save_draft(id);
            }
            "item/started" | "item/completed" => {
                if let Some(item) = Item::parse(turn, &p["item"], method == "item/started") {
                    if method == "item/completed"
                        || !matches!(
                            item.kind,
                            crate::items::Kind::Reply
                                | crate::items::Kind::Plan
                                | crate::items::Kind::Work(crate::items::Activity::Think)
                        )
                    {
                        c.metrics.close_burst();
                    }
                    if method == "item/completed"
                        && matches!(item.detail, crate::items::Detail::Compaction)
                    {
                        c.compacting = false;
                    }
                    if item.kind == crate::items::Kind::User {
                        c.pending_echo = None;
                        if c.sending.is_some() {
                            c.sending_echoed = true;
                        }
                    }
                    c.history.snapshot(item);
                }
            }
            "item/fileChange/patchUpdated" => {
                if let Some(item) = p["itemId"].as_str() {
                    c.history.patch_updated(turn, item, &p["changes"]);
                }
            }
            "item/reasoning/summaryPartAdded"
            | "item/reasoning/summaryTextDelta"
            | "item/mcpToolCall/progress" => {
                if method == "item/reasoning/summaryTextDelta" {
                    c.metrics.on_delta(std::time::Instant::now());
                }
                if let Some(item) = p["itemId"].as_str() {
                    c.history.progress(turn, item, p);
                }
            }
            "item/reasoning/textDelta" => {
                c.metrics.on_delta(std::time::Instant::now());
            }
            "item/agentMessage/delta"
            | "item/commandExecution/outputDelta"
            | "item/plan/delta"
            | "item/fileChange/outputDelta" => {
                if matches!(method, "item/agentMessage/delta" | "item/plan/delta") {
                    c.metrics.on_delta(std::time::Instant::now());
                }
                if let (Some(item), Some(text)) = (p["itemId"].as_str(), p["delta"].as_str()) {
                    c.history.delta(turn, item, text);
                }
            }
            _ => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attachments::Attachment;
    use std::sync::mpsc::Receiver;
    fn connected() -> (State, Receiver<Value>) {
        let mut state = State::new();
        let (server, requests) = Server::in_memory();
        state.rpc.server = Some(server);
        state.rpc.ready = true;
        state.rpc.threads.insert("thread".into(), 0);
        state.chats[0].thread = Some("thread".into());
        state.chats[0].resumed = true;
        state.chats[0].generative = Some(state.prefs.generative);
        state.config.models = vec![
            json!({"model":"voice","inputModalities":["audio","text"]}),
            json!({"model":"simple","inputModalities":["text"]}),
        ];
        (state, requests)
    }
    #[test]
    fn late_page_cannot_replace_a_reloaded_history_or_end_its_request() {
        let (mut state, requests) = connected();
        state.earlier();
        let old = requests.try_recv().unwrap();
        state
            .receive(json!({"method":"thread/reverted", "params":{"threadId":"thread"}}))
            .unwrap();
        let new = requests.try_recv().unwrap();
        assert_eq!(new["method"], "thread/turns/list");
        let result = json!({"data":[{"id":"turn","items":[{"id":"msg","type":"agentMessage","text":"current"}]}]});
        state
            .receive(json!({"id":old["id"],"result":result}))
            .unwrap();
        assert!(state.current().loading && state.current().history.items.is_empty());
        state
            .receive(json!({"id":new["id"],"result":result}))
            .unwrap();
        assert_eq!(state.current().history.items[0].body, "current");
        assert!(!state.current().loading);
    }

    #[test]
    fn scrolling_past_large_pages_releases_them_and_restores_the_server_cursor() {
        let (mut state, requests) = connected();
        let page = |s: &mut State, turn: &str, cursor: Option<&str>, next: Option<&str>| {
            s.earlier();
            let request = requests.try_recv().unwrap();
            assert_eq!(request["params"]["cursor"], json!(cursor));
            let msg = json!({"type":"agentMessage","id":"msg","text":turn});
            let result = json!({"data":[{"id":turn,"items":[msg]}], "nextCursor":next});
            s.receive(json!({"id":request["id"],"result":result}))
                .unwrap();
        };
        page(&mut state, "tail", None, Some("middle"));
        page(&mut state, "middle", Some("middle"), Some("old"));
        page(&mut state, "old", Some("old"), None);
        state.chats[0].history.items[0].body = "x".repeat(17 * 1024 * 1024);
        let mut tx = Tx::default();
        crate::rail::Rail::observe(&mut state, 0, 0..2);
        assert!(!state.trim_memory(&mut tx));
        crate::rail::Rail::observe(&mut state, 0, 1..3);
        state.search.finding = true;
        assert!(!state.trim_memory(&mut tx));
        state.search.finding = false;
        assert!(state.trim_memory(&mut tx));
        assert!(!state.current().history.turns.contains_key("old"));
        assert_eq!(state.current().history.items[0].body, "middle");
        page(&mut state, "old", Some("old"), None);
        let messages: Vec<_> = state
            .current()
            .history
            .items
            .iter()
            .map(|i| i.body.as_str())
            .collect();
        assert_eq!(messages, ["old", "middle", "tail"]);
    }

    fn send(state: &mut State, msg: &str, steer: bool) {
        state.chats[0].draft.text.insert(msg);
        state.submit(steer, &mut Tx::default());
    }
    fn accept(state: &mut State, request: &Value, turn: &str) {
        state
            .receive(json!({"id":request["id"],"result":{"turn":{"id":turn}}}))
            .unwrap();
    }
    fn complete(state: &mut State, turn: &str) {
        state.receive(json!({"method":"turn/completed","params":{"threadId":"thread","turn":{"id":turn,"status":"completed"}}})).unwrap();
    }
    #[test]
    fn reset_after_queued_turn_restores_the_session_policy_on_the_server() {
        let (mut state, requests) = connected();
        let c = &mut state.chats[0];
        c.resumed = false;
        c.resumed_from(&json!({
            "activePermissionProfile":{"id":":workspace"},
            "approvalPolicy":"on-request", "approvalsReviewer":"user",
            "runtimeWorkspaceRoots":["/project"]
        }));
        c.options.controls = crate::controls::Overrides {
            sandbox: Some("read-only".into()),
            approval: Some("untrusted".into()),
            reviewer: Some("auto_review".into()),
            roots: vec!["/extra".into()],
            ..Default::default()
        };
        send(&mut state, "first", false);
        let first = requests.try_recv().unwrap();
        assert_eq!(first["params"]["sandboxPolicy"]["type"], "readOnly");
        assert_eq!(
            first["params"]["runtimeWorkspaceRoots"],
            json!(["/project", "/extra"])
        );
        assert_eq!(
            state.current().options.controls.sandbox.as_deref(),
            Some("read-only")
        );
        state.chats[0].options.controls = Default::default();
        send(&mut state, "next", false);
        accept(&mut state, &first, "one");
        complete(&mut state, "one");
        let next = requests
            .try_iter()
            .find(|r| r["method"] == "turn/start")
            .unwrap();
        let p = &next["params"];
        assert_eq!(p["permissions"], ":workspace");
        assert!(p.get("sandboxPolicy").is_none());
        assert_eq!(p["approvalPolicy"], "on-request");
        assert_eq!(p["approvalsReviewer"], "user");
        assert_eq!(p["runtimeWorkspaceRoots"], json!(["/project"]));
    }
    #[test]
    fn background_deltas_and_health_checks_do_not_redraw_an_idle_chat() {
        let (mut s, _requests) = connected();
        s.register(&json!({"id":"background"}));
        let item = json!({"threadId":"background","turnId":"t","item":{"type":"agentMessage","id":"i","text":""}});
        s.receive(json!({"method":"item/started","params":item}))
            .unwrap();
        let delta = json!({"method":"item/agentMessage/delta","params":{"threadId":"background","turnId":"t","itemId":"i","delta":"hello"}});
        assert!(!s.receive(delta.clone()).unwrap());
        assert_eq!(s.chats[1].history.items[0].body, "hello");
        s.active = 1;
        assert!(s.receive(delta).unwrap());
        s.rpc.pending.insert(1, Request::Probe);
        assert!(!s.receive(json!({"id":1,"result":{}})).unwrap());
    }
    #[test]
    fn offscreen_streaming_updates_history_and_redraws_on_return() {
        let mut rt = crate::app().headless_runtime((1000., 660.), rune::Env::new(true, 1.));
        let s = &mut rt.state;
        s.rpc.threads.insert("thread".into(), 0);
        s.chats[0].thread = Some("thread".into());
        s.chats[0].turn = Some("t".into());
        for i in 0..50 {
            let item = json!({"id":i.to_string(),"type":"agentMessage","text":"visible text"});
            s.chats[0]
                .history
                .snapshot(Item::parse("t", &item, i == 49).unwrap());
        }
        let delta = json!({"method":"item/agentMessage/delta","params":{"threadId":"thread","turnId":"t","itemId":"49","delta":"!"}});
        rt.frame(0.);
        rt.update(|_, tx| tx.scroll_to_y("timeline", 0.));
        rt.frame(0.);
        assert!(!rt.state.receive(delta.clone()).unwrap());
        assert_eq!(rt.state.current().history.items[49].body, "visible text!");
        rt.state.notification(
            0,
            "error",
            &json!({"turnId":"t","willRetry":true,"error":{"message":"Reconnecting... 1/5"}}),
        );
        assert!(rt.state.receive(delta.clone()).unwrap());
        assert!(rt.state.current().issue.is_none());
        rt.update(|_, tx| tx.scroll_to_bottom_instant("timeline"));
        rt.frame(0.);
        assert!(rt.state.receive(delta).unwrap());
    }
    #[test]
    fn retry_clears_on_current_progress_only() {
        let (mut s, _requests) = connected();
        s.chats[0].turn = Some("live".into());
        for method in [
            "item/started",
            "item/reasoning/summaryTextDelta",
            "item/agentMessage/delta",
            "turn/plan/updated",
        ] {
            s.notification(0,"error",&json!({"turnId":"live","willRetry":true,"error":{"message":"Reconnecting... 1/5"}}));
            s.notification(0, method, &json!({"turnId":"old"}));
            assert!(s.current().issue.is_some());
            s.notification(0, method, &json!({"turnId":"live","plan":[]}));
            assert!(s.current().issue.is_none());
        }
    }
    #[test]
    fn metadata_refresh_keeps_local_draft_and_rejects_stale_pages() {
        let (mut s, _) = connected();
        s.chats[0].draft.text.insert("editing");
        s.register(&json!({"id":"thread","updatedAt":9,"recencyAt":12,"projectId":"p","section":{"id":"x"},"name":"new","preview":"body","status":{"type":"active"},"gitInfo":{"branch":"main"},"parentThreadId":"parent"}));
        s.register(&json!({"id":"thread","updatedAt":8,"name":"old"}));
        let c = s.current();
        assert_eq!(
            (&*c.name, &*c.preview, &*c.branch, &*c.status, c.updated),
            ("new", "body", "main", "active", 12)
        );
        assert_eq!(
            (
                &c.section["id"],
                c.project_id.as_deref(),
                c.parent.as_deref()
            ),
            (&json!("x"), Some("p"), Some("parent"))
        );
        assert_eq!(c.draft.text.text, "editing");
    }
    #[test]
    fn wake_probes_once_and_a_reply_cancels_restart() {
        let (mut s, requests) = connected();
        let now = SystemTime::now();
        let mut tx = Tx::default();
        s.health(now, &mut tx);
        let wake = now + Duration::from_secs(3600);
        s.health(wake, &mut tx);
        s.health(wake, &mut tx);
        let call = requests.try_recv().unwrap();
        assert_eq!(call["method"], "thread/loaded/list");
        assert!(requests.try_recv().is_err());
        s.receive(json!({"id":call["id"],"result":{"data":[]}}))
            .unwrap();
        assert!(!s.health(wake + Duration::from_secs(14), &mut tx));
        assert!(s.rpc.probe.is_none());
    }
    #[test]
    fn live_summary_advances_across_sections_and_interrupted_tools_stop() {
        let (mut state, _requests) = connected();
        state.notification(0, "turn/started", &json!({"turn":{"id":"one"}}));
        let mut event =
            json!({"turnId":"one","itemId":"r","item":{"id":"r","type":"reasoning","summary":[]}});
        state.notification(0, "item/started", &event);
        for (part, delta) in [
            (0, "**Design"),
            (0, "ing image fallback**\n\nDetails"),
            (1, "**检查预览**"),
        ] {
            event["summaryIndex"] = json!(part);
            event["delta"] = json!(delta);
            if part == 1 {
                assert_eq!(
                    state.current().history.items[0].activity_text(),
                    "Designing image fallback"
                );
                state.notification(
                    0,
                    "item/reasoning/summaryPartAdded",
                    &json!({"turnId":"one","itemId":"r","summaryIndex":part}),
                );
            }
            state.notification(0, "item/reasoning/summaryTextDelta", &event);
        }
        let step = &state.current().history.items[0];
        assert_eq!(step.activity_text(), "检查预览");
        assert_eq!(
            step.body,
            "**Designing image fallback**\n\nDetails\n\n**检查预览**"
        );
        state.notification(0, "item/completed", &event);
        state.notification(
            0,
            "item/started",
            &json!({"turnId":"one","item":{"id":"tool","type":"mcpToolCall","tool":"render"}}),
        );
        let update = json!({"turnId":"one","itemId":"tool","message":"渲染第 2 帧"});
        state.notification(0, "item/mcpToolCall/progress", &update);
        assert_eq!(
            state.current().history.items[1].activity_text(),
            "渲染第 2 帧"
        );
        state.notification(
            0,
            "turn/completed",
            &json!({"turn":{"id":"one","status":"interrupted"}}),
        );
        state.notification(0, "item/mcpToolCall/progress", &update);
        assert!(state.current().history.items.iter().all(|i| !i.live()));
    }
    #[test]
    fn inline_references_roundtrip_with_utf8_ranges_and_attachments() {
        use crate::references::{Kind, Reference};
        let (mut state, requests) = connected();
        let draft = &mut state.chats[0].draft;
        let edit = &mut draft.text;
        edit.insert("请看");
        let path = "D:/项目/文 档.md";
        Reference::file(std::path::Path::new(path)).insert(edit, edit.focus..edit.focus);
        edit.key(&rune::Key::Backspace.into(), None);
        assert_eq!(edit.text, "请看");
        edit.undo();
        assert_eq!(edit.pills().count(), 1);
        edit.redo();
        assert_eq!(edit.pills().count(), 0);
        edit.undo();
        edit.insert("，用");
        Reference {
            kind: Kind::Skill,
            name: "review".into(),
            path: "D:/review/SKILL.md".into(),
        }
        .insert(edit, edit.focus..edit.focus);
        draft.files.push(Attachment::Image("sample.png".into()));
        state.submit(false, &mut Tx::default());
        let input = &requests.try_recv().unwrap()["params"]["input"];
        let text = input[0]["text"].as_str().unwrap();
        assert_eq!(text, "请看@D:/项目/文 档.md，用$review");
        assert_eq!(input[1]["path"], path);
        assert_eq!(input[2]["type"], "skill");
        assert_eq!(input[3]["type"], "localImage");
        let item = Item::parse(
            "t",
            &json!({"type":"userMessage", "id":"m", "content":input}),
            false,
        )
        .unwrap();
        assert_eq!(item.body, "请看@文 档.md，用$review");
        assert_eq!(
            item.user_parts,
            [crate::items::UserPart::Image("sample.png".into())]
        );
    }
    #[test]
    fn queue_edit_holds_its_slot_and_restores_the_unsent_draft() {
        let (mut state, requests) = connected();
        let mut tx = Tx::default();
        send(&mut state, "first", false);
        accept(&mut state, &requests.try_recv().unwrap(), "one");
        state.chats[0].options.model = Some("voice".into());
        state.chats[0]
            .draft
            .files
            .push(Attachment::Audio("note.wav".into()));
        send(&mut state, "second", false);
        send(&mut state, "third", false);
        let id = state.current().queue[0].id;
        state.chats[0].options.model = Some("simple".into());
        state.chats[0].draft.text.insert("unsent");
        state.chats[0]
            .draft
            .files
            .push(Attachment::File("draft.md".into()));
        state.edit_pending(id, &mut tx);
        state.chats[0].draft.files.clear();
        state.chats[0].draft.text.insert(" cancelled");
        state.finish_edit(crate::queue::EditAction::Cancel, &mut tx);
        assert_eq!(state.current().draft.text.text, "unsent");
        state.edit_pending(id, &mut tx);
        assert_eq!(state.current().saved_draft().files[0].name(), "draft.md");
        complete(&mut state, "one");
        assert!(requests.try_recv().is_err());
        send(&mut state, " updated", false);
        let second = requests.try_recv().unwrap();
        assert_eq!(second["params"]["input"][0]["text"], "second updated");
        assert_eq!(second["params"]["input"][1]["type"], "localAudio");
        assert_eq!(second["params"]["model"], "voice");
        assert_eq!(state.current().queue[0].draft.text.text, "third");
        assert_eq!(state.current().draft.text.text, "unsent");
        assert_eq!(state.current().options.model.as_deref(), Some("simple"));
        assert_eq!(state.current().draft.files[0].name(), "draft.md");
    }
    #[test]
    fn promoting_pending_targets_the_right_message_during_a_turn() {
        let (mut state, requests) = connected();
        send(&mut state, "start", false);
        accept(&mut state, &requests.try_recv().unwrap(), "running");
        send(&mut state, "wait", false);
        send(&mut state, "urgent", false);
        let id = state.current().queue[1].id;
        state.steer_pending(id);
        state.steer_pending(id);
        let request = requests.try_recv().unwrap();
        assert_eq!(request["method"], "turn/steer");
        assert_eq!(request["params"]["expectedTurnId"], "running");
        assert_eq!(request["params"]["input"][0]["text"], "urgent");
        accept(&mut state, &request, "running");
        assert!(requests.try_recv().is_err());
        assert_eq!(state.current().queue[0].draft.text.text, "wait");
    }
    #[test]
    fn steer_uses_running_model_and_queue_keeps_its_own_options() {
        let (mut state, requests) = connected();
        let options = &mut state.chats[0].options;
        options.model = Some("voice".into());
        options.speed = Some("ultrafast".into());
        options.effort = Some("persistent".into());
        send(&mut state, "first", false);
        let first = requests.try_recv().unwrap();
        assert_eq!(first["params"]["effort"], "persistent");
        assert_eq!(first["params"]["serviceTierForTurn"], "ultrafast");
        state.chats[0].options = crate::chat::Options {
            model: Some("simple".into()),
            ..Default::default()
        };
        let voice = Attachment::Audio("test.wav".into());
        state.chats[0].draft.files.push(voice.clone());
        send(&mut state, "queued", false);
        state.chats[0].draft.files.push(voice);
        send(&mut state, "interrupting note", true);
        assert!(requests.try_recv().is_err());
        accept(&mut state, &first, "one");
        let steer = requests.try_recv().unwrap();
        assert_eq!(steer["method"], "turn/steer");
        assert_eq!(steer["params"]["expectedTurnId"], "one");
        assert_eq!(steer["params"]["input"][1]["type"], "localAudio");
        assert!(steer["params"].get("model").is_none());
        complete(&mut state, "one");
        assert!(requests.try_recv().is_err());
        accept(&mut state, &steer, "one");
        let next = requests.try_recv().unwrap();
        assert_eq!(next["method"], "turn/start");
        assert_eq!(next["params"]["model"], "simple");
        assert_eq!(next["params"]["input"][1]["type"], "mention");
        assert!(
            next["params"]["input"][0]["text"]
                .as_str()
                .unwrap()
                .contains("test.wav")
        );
        accept(&mut state, &next, "two");
        complete(&mut state, "one");
        assert_eq!(state.current().turn.as_deref(), Some("two"));
    }
    #[test]
    fn interrupt_during_start_does_not_start_waiting_messages() {
        let (mut state, requests) = connected();
        send(&mut state, "first", false);
        let first = requests.try_recv().unwrap();
        send(&mut state, "later", false);
        state.stop();
        state.notification(0, "turn/started", &json!({"turn":{"id":"a"}}));
        let stop = requests.try_recv().unwrap();
        assert_eq!(stop["method"], "turn/interrupt");
        complete(&mut state, "a");
        accept(&mut state, &first, "a");
        assert!(!state.current().busy());
        assert_eq!(state.current().queue.len(), 1);
        assert!(requests.try_recv().is_err());
    }
    #[test]
    fn rejected_send_preserves_attachments_and_new_draft() {
        let (mut state, requests) = connected();
        state.chats[0]
            .draft
            .files
            .push(Attachment::File("report.pdf".into()));
        send(&mut state, "queued", false);
        let first = requests.try_recv().unwrap();
        state.chats[0].draft.text.insert("unsent draft");
        state
            .receive(json!({"id":first["id"],"error":{"message":"unavailable"}}))
            .unwrap();
        assert_eq!(state.current().draft.text.text, "unsent draft");
        let failed = state.current().failed_send.as_ref().unwrap();
        assert_eq!(failed.message.draft.files[0].name(), "report.pdf");
        assert_eq!(failed.error, "unavailable");
        assert!(state.current().paused);
        // Retrying re-sends the failed message in place without duplicating or touching draft.
        state.retry_failed_send(&mut Tx::default());
        assert!(state.current().failed_send.is_none());
        let retry = requests.try_recv().unwrap();
        assert_eq!(retry["params"]["input"][1]["type"], "mention");
        assert_eq!(state.current().draft.text.text, "unsent draft");
        // Failing again and sending a brand new message clears the old failed send.
        state
            .receive(json!({"id":retry["id"],"error":{"message":"still down"}}))
            .unwrap();
        assert!(state.current().failed_send.is_some());
        state.submit(false, &mut Tx::default());
        assert!(state.current().failed_send.is_none());
        let replacement = requests.try_recv().unwrap();
        assert_eq!(replacement["params"]["input"][0]["text"], "unsent draft");
        // Receiving server userMessage clears pending echo cleanly without double bubbles.
        accept(&mut state, &replacement, "t1");
        assert!(state.current().pending_echo.is_some());
        state.notification(
            0,
            "item/started",
            &json!({"turnId":"t1","item":{"id":"u1","type":"userMessage","content":[{"type":"text","text":"unsent draft"}]}}),
        );
        assert!(state.current().pending_echo.is_none());
        assert_eq!(state.current().history.items.len(), 1);
    }
    #[test]
    fn mode_change_is_applied_before_the_next_turn() {
        let (mut state, requests) = connected();
        state.prefs.generative = crate::preferences::Generative::Off;
        send(&mut state, "hello", false);
        let change = requests.try_recv().unwrap();
        assert_eq!(change["method"], "thread/inject_items");
        assert!(
            change["params"]["items"][0]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Disable generative UI")
        );
        assert!(requests.try_recv().is_err());
        state
            .receive(json!({"id":change["id"],"result":{}}))
            .unwrap();
        assert_eq!(requests.try_recv().unwrap()["method"], "turn/start");
    }
    #[test]
    fn edit_is_local_until_send_and_can_be_cancelled_or_retried() {
        let (mut s, requests) = connected();
        let mut tx = Tx::default();
        s.chats[0].history.snapshot(
            Item::parse(
                "a",
                &json!({"id":"1","type":"userMessage","content":[{"type":"text","text":"old"}]}),
                false,
            )
            .unwrap(),
        );
        s.chats[0].draft.text.insert("unsent");
        s.chats[0].draft.quotes.push("quote".into());
        s.edit_message(0, &mut tx);
        assert_eq!(s.current().draft.text.text, "old");
        assert_eq!(s.current().saved_draft().text.text, "unsent");
        crate::shortcuts::handle(&mut s, &rune::Key::Escape.into(), &mut tx);
        assert_eq!(s.current().draft.quotes, ["quote"]);
        assert!(requests.try_recv().is_err());
        s.edit_message(0, &mut tx);
        send(&mut s, " edited", false);
        let first = requests.try_recv().unwrap();
        assert_eq!(first["method"], "thread/revert");
        s.receive(json!({"id":first["id"],"error":{"message":"busy"}}))
            .unwrap();
        assert_eq!(s.current().draft.text.text, "old edited");
        assert!(s.current().history_edit.is_some());
        s.submit(false, &mut tx);
        let revert = requests.try_recv().unwrap();
        assert_eq!(revert["params"]["beforeTurnId"], "a");
        assert!(requests.try_recv().is_err());
        s.receive(json!({"id":revert["id"],"result":{"thread":{"id":"thread"}}}))
            .unwrap();
        let page = requests.try_recv().unwrap();
        s.receive(json!({"id":page["id"],"result":{"data":[]}}))
            .unwrap();
        let mode = requests.try_recv().unwrap();
        s.receive(json!({"id":mode["id"],"result":{}})).unwrap();
        let start = requests.try_recv().unwrap();
        assert_eq!(start["method"], "turn/start");
        assert_eq!(start["params"]["input"][0]["text"], "old edited");
        assert_eq!(s.current().draft.text.text, "unsent");
    }
    #[test]
    fn revert_restores_only_the_server_prefix_and_fork_includes_the_selected_turn() {
        let (mut state, requests) = connected();
        for id in ["a", "b"] {
            state.chats[0]
                .history
                .snapshot(Item::parse(id, &json!({"type":"userMessage","id":"1"}), false).unwrap());
        }
        state.chats[0].draft.text.insert("unrelated draft");
        state.change_history(0, true);
        let fork = requests.try_recv().unwrap();
        assert_eq!(fork["params"]["lastTurnId"], "a");
        state
            .receive(json!({"id":fork["id"],"result":{"thread":{"id":"copy","cwd":"work"}}}))
            .unwrap();
        assert_eq!(state.rpc.threads["copy"], 1);
        assert!(state.chats[1].draft.empty());
        state.chats[0].resumed = false;
        state.change_history(1, false);
        let load = requests.try_recv().unwrap();
        assert_eq!(load["method"], "thread/resume");
        state
            .receive(json!({"id":load["id"],"result":{"thread":{"id":"thread"}}}))
            .unwrap();
        let revert = requests.try_recv().unwrap();
        assert_eq!(revert["params"]["beforeTurnId"], "b");
        state
            .receive(json!({"id":revert["id"],"result":{"thread":{"id":"thread","turns":[]}}}))
            .unwrap();
        let page = requests.try_recv().unwrap();
        assert_eq!(page["method"], "thread/turns/list");
        state.receive(json!({"id":page["id"],"result":{"data":[{"id":"a","items":[{"id":"1","type":"userMessage"}]}]}})).unwrap();
        assert_eq!(state.current().history.items.len(), 1);
        assert_eq!(state.current().draft.text.text, "unrelated draft");
        assert!(requests.try_recv().is_err());
    }
    #[test]
    fn compact_resumes_unloaded_thread_before_starting_compaction() {
        let (mut state, requests) = connected();
        state.chats[0].thread = Some("thread-compact".into());
        state.chats[0].resumed = false;
        state.compact();
        assert!(state.chats[0].compacting);
        let resume = requests.try_recv().unwrap();
        assert_eq!(resume["method"], "thread/resume");
        assert_eq!(resume["params"]["threadId"], "thread-compact");
        assert_eq!(resume["params"]["excludeTurns"], true);
        assert!(requests.try_recv().is_err());
        state
            .receive(json!({"id":resume["id"],"result":{"thread":{"id":"thread-compact"}}}))
            .unwrap();
        assert!(state.chats[0].resumed);
        assert!(state.chats[0].compacting);
        let compact = requests.try_recv().unwrap();
        assert_eq!(compact["method"], "thread/compact/start");
        assert_eq!(compact["params"]["threadId"], "thread-compact");
        assert!(requests.try_recv().is_err());
        // Duplicate /compact while compacting is ignored.
        state.compact();
        assert!(requests.try_recv().is_err());
        state.notification(0, "thread/compacted", &json!({"turnId": "t-1"}));
        assert!(!state.chats[0].compacting);

        // Already resumed thread sends compact directly, and error clears compacting.
        state.compact();
        assert!(state.chats[0].compacting);
        let direct = requests.try_recv().unwrap();
        assert_eq!(direct["method"], "thread/compact/start");
        assert_eq!(direct["params"]["threadId"], "thread-compact");
        state
            .receive(json!({"id":direct["id"],"error":{"message":"failed"}}))
            .unwrap();
        assert!(!state.chats[0].compacting);
    }
    #[test]
    fn rollout_usage_recovers_for_unloaded_thread_without_resuming_and_refreshes_on_update() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout.jsonl");
        let line = |total: u64, window: u64| {
            json!({
                "type": "event_msg",
                "payload": {
                    "type": "token_count",
                    "info": {
                        "last_token_usage": {
                            "input_tokens": total,
                            "cached_input_tokens": total / 2,
                            "output_tokens": 0,
                            "total_tokens": total
                        },
                        "model_context_window": window
                    }
                }
            })
            .to_string()
        };
        std::fs::write(&path, format!("{}\n", line(42000, 272000))).unwrap();

        let (mut state, requests) = connected();
        let (wake, ready) = std::sync::mpsc::channel();
        state.waker = Some(std::sync::Arc::new(move || {
            let _ = wake.send(());
        }));
        state.register(&json!({
            "id": "history-thread",
            "cwd": ".",
            "path": path.to_string_lossy(),
            "updatedAt": 100
        }));
        let id = state.rpc.threads["history-thread"];
        let mut tx = Tx::default();
        state.select(id, &mut tx);
        // Should only request turns, never thread/resume.
        let req = requests.try_recv().unwrap();
        assert_eq!(req["method"], "thread/turns/list");
        assert!(requests.try_recv().is_err());

        ready
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(state.poll_server(&mut tx));
        assert_eq!(state.chats[id].usage["last"]["totalTokens"], 42000);
        assert_eq!(state.chats[id].usage["modelContextWindow"], 272000);
        assert!(state.chats[id].usage_loaded);

        // External client appends a newer turn and bumps updatedAt -> refreshes rollout usage.
        std::fs::write(&path, format!("{}\n", line(98000, 875900))).unwrap();
        state.register(&json!({
            "id": "history-thread",
            "cwd": ".",
            "path": path.to_string_lossy(),
            "updatedAt": 200
        }));
        assert!(!state.chats[id].usage_loaded);
        state.ensure_usage();
        ready
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(state.poll_server(&mut tx));
        assert_eq!(state.chats[id].usage["last"]["totalTokens"], 98000);
        assert_eq!(state.chats[id].usage["modelContextWindow"], 875900);
    }
    #[test]
    fn automatic_retries_hold_queue_and_continue_sends_only_new_text() {
        let (mut state, requests) = connected();
        state.chats[0]
            .draft
            .files
            .push(Attachment::File("example.txt".into()));
        state.chats[0].draft.quotes.push("quote".into());
        state.chats[0].options.model = Some("simple".into());
        send(&mut state, "first", false);
        let first = requests.try_recv().unwrap();
        accept(&mut state, &first, "one");
        state.chats[0].options.model = Some("voice".into());
        send(&mut state, "queued", false);
        state.chats[0].draft.text.insert("new draft");
        state.notification(0,"error",&json!({"turnId":"one","willRetry":true,"error":{"message":"Gateway error","codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":502}}}}));
        let issue = state.current().issue.as_ref().unwrap();
        assert_eq!(issue.code, Some(502));
        assert!(issue.retrying && requests.try_recv().is_err());
        state.notification(0,"turn/completed",&json!({"turn":{"id":"one","status":"failed","error":{"message":"HTTP 503 Service Unavailable"}}}));
        let issue = state.current().issue.as_ref().unwrap();
        assert_eq!(issue.code, Some(503));
        assert!(!issue.retrying && state.current().paused && requests.try_recv().is_err());
        state.retry(&mut Tx::default());
        let retry = requests.try_recv().unwrap();
        assert_eq!(retry["method"], "turn/start");
        assert_eq!(retry["params"]["threadId"], "thread");
        assert_eq!(retry["params"]["model"], "simple");
        assert_eq!(
            retry["params"]["input"],
            json!([{"type":"text","text":"继续"}])
        );
        state.retry(&mut Tx::default());
        assert!(requests.try_recv().is_err());
        accept(&mut state, &retry, "two");
        state.notification(
            0,
            "error",
            &json!({"turnId":"two","willRetry":true,"error":{"message":"HTTP 429"}}),
        );
        assert_eq!(state.current().issue.as_ref().unwrap().code, Some(429));
        complete(&mut state, "two");
        assert!(state.current().issue.is_none());
        assert_eq!(
            requests.try_recv().unwrap()["params"]["input"][0]["text"],
            "queued"
        );
        assert_eq!(state.current().draft.text.text, "new draft");
        assert!(requests.try_recv().is_err());
    }
}
