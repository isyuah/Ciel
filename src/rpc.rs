use crate::turn_error::Problem;
use crate::{State, chat::Chat, codex::Server, items::Item};
use rune::Tx;
use serde_json::{Value, json};
use std::{collections::HashMap, io, path::PathBuf, sync::mpsc::TryRecvError};

#[derive(Clone, Copy)]
pub enum Request {
    Config,
    Project(usize),
    Write,
    Models,
    Threads,
    Turns(usize),
    Fork(usize),
    BeforeRevert(usize, usize),
    Revert(usize),
    Start(usize),
    Resume(usize),
    Mode(usize, crate::preferences::Generative),
    Send(usize),
    Steer(usize),
    Stop(usize),
    Name,
    Compact,
    Plugins,
    Files(u64),
    Skills(u64),
}
impl Request {
    fn method(self) -> &'static str {
        match self {
            Self::Config | Self::Project(_) => "config/read",
            Self::Write => "config/batchWrite",
            Self::Models => "model/list",
            Self::Threads => "thread/list",
            Self::Turns(_) => "thread/turns/list",
            Self::Start(_) => "thread/start",
            Self::Mode(..) => "thread/inject_items",
            Self::Fork(_) => "thread/fork",
            Self::Revert(_) => "thread/revert",
            Self::BeforeRevert(..) | Self::Resume(_) => "thread/resume",
            Self::Send(_) => "turn/start",
            Self::Steer(_) => "turn/steer",
            Self::Stop(_) => "turn/interrupt",
            Self::Name => "thread/name/set",
            Self::Compact => "thread/compact/start",
            Self::Plugins => "plugin/installed",
            Self::Files(_) => "fuzzyFileSearch",
            Self::Skills(_) => "skills/list",
        }
    }
}
#[derive(Default)]
pub struct Connection {
    pub server: Option<Server>,
    pub ready: bool,
    pub diagnostics: crate::codex::Logs,
    serial: u64,
    pending: HashMap<u64, Request>,
    pub threads: HashMap<String, usize>,
    pub cursor: Option<String>,
    pub loading: bool,
    select_branch: Option<(usize, usize)>,
    pub plugins: Vec<(String, bool)>,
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
            Ok(server) => self.rpc.server = Some(server),
            Err(e) => self.error = Some(format!("无法启动 Codex，{e}")),
        }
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
    pub fn read_config(&mut self) {
        self.request(Request::Config, json!({"includeLayers":true}));
    }
    pub fn threads(&mut self) {
        if self.rpc.loading {
            return;
        }
        self.rpc.loading = true;
        self.request(
            Request::Threads,
            json!({
                "cursor":self.rpc.cursor, "limit":80, "sortKey":"updated_at", "modelProviders":[],
                "sourceKinds":["cli","appServer","vscode","subAgentThreadSpawn"]
            }),
        );
    }
    fn disconnect(&mut self, error: io::Error) {
        self.rpc.ready = false;
        self.rpc.server = None;
        self.rpc.pending.clear();
        self.config.writing = false;
        self.rpc.loading = false;
        for id in 0..self.chats.len() {
            if self.chats[id].busy() {
                self.chats[id].restore();
                self.chats[id].issue = Some(Problem::new(
                    &json!({"message":format!("Codex 连接中断，{error}")}),
                    false,
                ));
                self.save_draft(id);
            }
            let c = &mut self.chats[id];
            if let Some(turn) = c.turn.take() {
                c.history.finish_turn(&turn);
            }
            c.resumed = false;
            c.loading = false;
            c.approvals.clear();
        }
        self.error = Some(format!("Codex 连接中断，{error}"));
    }
    fn failed_request(&mut self, req: Request, error: &Value) {
        match req {
            Request::Project(id)
            | Request::Start(id)
            | Request::Resume(id)
            | Request::Mode(id, _)
            | Request::Send(id)
            | Request::Steer(id) => {
                let c = &mut self.chats[id];
                c.restore();
                c.issue = Some(Problem::new(error, false));
                self.save_draft(id);
                return;
            }
            Request::Turns(id) => {
                let c = &mut self.chats[id];
                c.loading = false;
                c.failed = true;
                if !c.queue.is_empty() {
                    c.paused = true;
                }
            }
            Request::Fork(id) | Request::BeforeRevert(id, _) | Request::Revert(id) => {
                self.chats[id].loading = false;
                self.advance(id);
            }
            Request::Stop(id) => self.chats[id].stopping = false,
            Request::Config => self.config.writing = false,
            Request::Write => {
                self.config.writing = false;
                if self.rpc.ready {
                    self.read_config();
                }
            }
            Request::Threads => self.rpc.loading = false,
            Request::Files(version) | Request::Skills(version) => {
                if version != self.suggest.version {
                    return;
                }
                self.suggest.loading = false;
            }
            _ => (),
        }
        let message = error["message"].as_str().unwrap_or("请求失败");
        self.error = Some(format!("{} • {message}", req.method()));
    }
    pub fn poll_server(&mut self, tx: &mut Tx) -> bool {
        for n in 0..128 {
            let Some(server) = self.rpc.server.as_ref() else {
                return n > 0;
            };
            let event = match server.events.try_recv() {
                Ok(v) => v,
                Err(TryRecvError::Empty) => return n > 0,
                Err(TryRecvError::Disconnected) => Err(io::Error::other("本地进程已退出")),
            };
            if let Err(e) = event.and_then(|v| self.receive(v)) {
                self.disconnect(e);
                return true;
            }
            if let Some((source, branch)) = self.rpc.select_branch.take()
                && self.active == source
                && !self.settings
                && self.viewer.is_none()
            {
                self.select(branch, tx);
            }
        }
        tx.request_poll();
        true
    }
    fn receive(&mut self, event: Value) -> io::Result<()> {
        if let Some(method) = event["method"].as_str() {
            let p = &event["params"];
            let id = p["threadId"]
                .as_str()
                .and_then(|t| self.rpc.threads.get(t))
                .copied();
            if let Some(call) = event.get("id") {
                if let Some(id) = id
                    && matches!(
                        method,
                        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval"
                    )
                {
                    let detail = p["command"]
                        .as_str()
                        .or_else(|| p["reason"].as_str())
                        .unwrap_or("允许此次文件更改？");
                    self.chats[id]
                        .approvals
                        .push_back((call.clone(), detail.into()));
                } else {
                    self.error = Some(format!("无法处理该交互请求 {method}"));
                    self.rpc.server.as_mut().unwrap().send(json!({"id":call,"error":{"code":-32601,"message":"Unsupported client request"}}))?;
                }
            } else if method == "thread/started" && p["thread"]["parentThreadId"].is_string() {
                self.register(&p["thread"]);
            } else if let Some(id) = id {
                self.notification(id, method, p);
            }
            return Ok(());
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
            self.toast("Codex 已连接");
            self.read_config();
            self.request(Request::Models, json!({}));
            self.threads();
            return Ok(());
        }
        if let Some(request) = event["id"]
            .as_u64()
            .and_then(|i| self.rpc.pending.remove(&i))
        {
            if let Some(error) = event.get("error").filter(|v| v.is_object()) {
                self.failed_request(request, error);
            } else {
                self.response(request, &event["result"])?;
            }
        }
        Ok(())
    }
    fn register(&mut self, t: &Value) {
        let Some(thread) = string(&t["id"]) else {
            return;
        };
        if self.rpc.threads.contains_key(&thread) {
            return;
        }
        let project = PathBuf::from(t["cwd"].as_str().unwrap_or_default());
        let loose = project.as_os_str().is_empty() || self.prefs.loose.contains(&thread);
        let mut c = Chat::new(project, loose);
        c.thread = Some(thread.clone());
        c.preview = string(&t["preview"]).unwrap_or_default();
        c.name = string(&t["name"])
            .or_else(|| string(&t["agentNickname"]))
            .unwrap_or_default();
        c.branch = string(&t["gitInfo"]["branch"]).unwrap_or_default();
        c.parent = string(&t["parentThreadId"]);
        c.updated = t["updatedAt"].as_i64().unwrap_or_default();
        c.update_status(&t["status"]);
        c.options.model = string(&t["model"]);
        c.options.effort = string(&t["reasoningEffort"]);
        self.rpc.threads.insert(thread, self.chats.len());
        self.chats.push(c);
    }
    fn response(&mut self, req: Request, r: &Value) -> io::Result<()> {
        match req {
            Request::Config => {
                self.config.read(r);
                if self.menu == Some(crate::Menu::Model) {
                    self.refresh_models();
                }
                self.config.writing = false;
            }
            Request::Write => self.read_config(),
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
                let params = json!({"cwd":self.chats[id].project,"developerInstructions":crate::parts::instructions(existing,self.prefs.generative)});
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
                self.rpc.loading = false;
                self.rpc.cursor = string(&r["nextCursor"]);
                for t in list(&r["data"]) {
                    self.register(t);
                }
                if self.rpc.cursor.is_some()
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
                let loose = self.chats[id].loose;
                let c = &mut self.chats[branch];
                c.loose = loose;
                c.resumed = true;
                c.resolved_model = string(&r["model"]);
                c.options = options;
                if loose && self.prefs.loose.insert(thread) {
                    self.save_prefs();
                }
                self.rpc.select_branch = Some((id, branch));
                self.advance(id);
            }
            Request::BeforeRevert(id, item) => {
                self.chats[id].resumed = true;
                self.chats[id].resolved_model = string(&r["model"]);
                self.revert(id, item);
            }
            Request::Revert(id) => {
                let c = &mut self.chats[id];
                let generation = c.history.generation + 1;
                c.history = Default::default();
                c.history.generation = generation;
                c.generative = None;
                c.usage = Value::Null;
                c.preview = string(&r["thread"]["preview"]).unwrap_or_default();
                c.cursor = string(&r["turnsBackwardsCursor"]);
                c.loading = false;
                c.read = false;
                c.completed_turn = None;
                c.issue = None;
                c.retry = None;
                if id == self.active {
                    self.rail = Default::default();
                    self.tip = None;
                    self.menu = None;
                }
                self.load_turns(id);
            }
            Request::Turns(id) => {
                let c = &mut self.chats[id];
                let mut items = vec![];
                for turn in list(&r["data"]).rev() {
                    let key = turn["id"].as_str().unwrap_or_default();
                    items.extend(list(&turn["items"]).filter_map(|i| Item::parse(key, i, false)));
                }
                if !c.read && r["data"][0]["status"] == "failed" {
                    c.issue = Some(Problem::new(&r["data"][0]["error"], false));
                }
                c.history.prepend(items);
                c.loading = false;
                c.read = true;
                c.failed = c.issue.as_ref().is_some_and(|issue| !issue.retrying);
                c.cursor = string(&r["nextCursor"]);
                self.advance(id);
            }
            Request::Start(id) | Request::Resume(id) => {
                let thread =
                    string(&r["thread"]["id"]).ok_or_else(|| io::Error::other("缺少会话 ID"))?;
                if matches!(req, Request::Start(_)) {
                    self.assign_thread(id, thread.clone());
                }
                let c = &mut self.chats[id];
                c.resumed = true;
                c.resolved_model = string(&r["model"]);
                c.read = true;
                c.branch = string(&r["thread"]["gitInfo"]["branch"]).unwrap_or_default();
                if c.preview.is_empty() {
                    c.preview = c.sending.as_ref().unwrap().draft.summary();
                }
                self.rpc.threads.insert(thread.clone(), id);
                if c.loose && self.prefs.loose.insert(thread) {
                    self.save_prefs();
                }
                self.dispatch(id);
            }
            Request::Send(id) => {
                let c = &mut self.chats[id];
                let turn =
                    string(&r["turn"]["id"]).ok_or_else(|| io::Error::other("缺少轮次 ID"))?;
                c.retry = c.sending.take();
                // Completion may precede the response to turn/start on a fast local server.
                if c.completed_turn.as_ref() == Some(&turn) {
                    if !c.failed {
                        c.retry = None;
                    }
                    self.advance(id);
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
                self.chats[id].sending = None;
                self.advance(id);
            }
            Request::Plugins => {
                self.rpc.plugins = list(&r["marketplaces"])
                    .flat_map(|m| list(&m["plugins"]))
                    .filter_map(|p| Some((string(&p["name"])?, p["enabled"] == true)))
                    .collect()
            }
            Request::Files(version) if self.suggest.version == version => {
                let files = list(&r["files"]).take(30).filter_map(|f| {
                    Some(PathBuf::from(f["root"].as_str()?).join(f["path"].as_str()?))
                });
                self.suggest.files(files, &self.chats[self.active].project);
            }
            Request::Skills(version) if self.suggest.version == version => {
                let items = list(&r["data"])
                    .flat_map(|group| list(&group["skills"]))
                    .filter(|skill| skill["enabled"] == true)
                    .filter_map(|skill| {
                        let reference = crate::references::Reference {
                            kind: crate::references::Kind::Skill,
                            name: string(&skill["name"])?,
                            path: string(&skill["path"])?,
                        };
                        let description = string(&skill["interface"]["shortDescription"])
                            .or_else(|| string(&skill["shortDescription"]))
                            .or_else(|| string(&skill["description"]))
                            .unwrap_or_default();
                        Some((reference, description))
                    });
                self.suggest.skills(version, items);
            }
            _ => (),
        }
        Ok(())
    }
    fn notification(&mut self, id: usize, method: &str, p: &Value) {
        let c = &mut self.chats[id];
        let turn = p["turnId"].as_str().unwrap_or_default();
        match method {
            "thread/status/changed" => c.update_status(&p["status"]),
            "thread/name/updated" => c.name = string(&p["threadName"]).unwrap_or_default(),
            "thread/tokenUsage/updated" => c.usage = p["tokenUsage"].clone(),
            "serverRequest/resolved" => c.approvals.retain(|(call, _)| call != &p["requestId"]),
            "error" if c.turn.as_deref() == Some(turn) => {
                let retrying = p["willRetry"] == true;
                c.issue = Some(Problem::new(&p["error"], retrying));
            }
            "turn/started" => {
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
                if c.turn.as_deref() != p["turn"]["id"].as_str() {
                    return;
                }
                if let Some(turn) = &c.turn {
                    c.history.finish_turn(turn);
                }
                c.completed_turn = c.turn.take();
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
            }
            "item/started" | "item/completed" => {
                if let Some(item) = Item::parse(turn, &p["item"], method == "item/started") {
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
                if let Some(item) = p["itemId"].as_str() {
                    c.history.progress(turn, item, p);
                }
            }
            "item/agentMessage/delta"
            | "item/commandExecution/outputDelta"
            | "item/plan/delta"
            | "item/fileChange/outputDelta" => {
                if let (Some(item), Some(text)) = (p["itemId"].as_str(), p["delta"].as_str()) {
                    c.history.delta(turn, item, text);
                }
            }
            _ => (),
        }
    }
    pub fn decide(&mut self, decision: &str) {
        if let Some((id, _)) = self.chats[self.active].approvals.pop_front()
            && let Err(e) = self
                .rpc
                .server
                .as_mut()
                .unwrap()
                .send(json!({"id":id,"result":{"decision":decision}}))
        {
            self.disconnect(e);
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
        assert_eq!(state.current().queue[0].draft.files[0].name(), "report.pdf");
        assert!(state.current().paused);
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
    fn automatic_retries_hold_queue_and_manual_retry_preserves_input() {
        let (mut state, requests) = connected();
        state.chats[0]
            .draft
            .files
            .push(Attachment::File("example.txt".into()));
        send(&mut state, "first", false);
        let first = requests.try_recv().unwrap();
        accept(&mut state, &first, "one");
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
        assert_eq!(retry["params"], first["params"]);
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
