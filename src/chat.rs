use crate::{State, attachments::Attachment, config::Config, items::History, rpc::Request};
use rune::{TextEdit, Tx};
use serde_json::{Value, json};
use std::{collections::VecDeque, path::PathBuf, time::Instant};

#[derive(Default, Clone)]
pub struct StreamMetrics {
    burst_start: Option<Instant>,
    burst_end: Option<Instant>,
    active_secs: f64,
    turn_start: Option<Instant>,
    pub last_tps: Option<f64>,
    pub last_duration_ms: Option<u64>,
}
impl StreamMetrics {
    pub fn on_turn_start(&mut self, now: Instant) {
        self.burst_start = None;
        self.burst_end = None;
        self.active_secs = 0.0;
        self.turn_start = Some(now);
    }
    pub fn on_delta(&mut self, now: Instant) {
        if self.burst_start.is_none() {
            self.burst_start = Some(now);
        }
        self.burst_end = Some(now);
    }
    pub fn close_burst(&mut self) {
        if let (Some(start), Some(end)) = (self.burst_start.take(), self.burst_end.take())
            && end > start
        {
            self.active_secs += (end - start).as_secs_f64();
        }
    }
    pub fn on_usage(&mut self, usage: &Value) {
        self.close_burst();
        let output = usage["last"]["outputTokens"].as_u64().unwrap_or_default();
        let secs = std::mem::take(&mut self.active_secs);
        if output > 0 && secs >= 0.05 {
            self.last_tps = Some(output as f64 / secs);
        }
    }
    pub fn on_turn_end(&mut self, now: Instant) {
        self.close_burst();
        if let Some(start) = self.turn_start.take()
            && now >= start
        {
            self.last_duration_ms = Some((now - start).as_millis() as u64);
        }
    }
    pub fn clear_live(&mut self) {
        self.burst_start = None;
        self.burst_end = None;
        self.active_secs = 0.0;
        self.turn_start = None;
    }
}

#[derive(Clone)]
pub struct Draft {
    pub text: TextEdit,
    pub files: Vec<Attachment>,
    pub quotes: Vec<String>,
}
impl Default for Draft {
    fn default() -> Self {
        Self {
            text: TextEdit::new(""),
            files: vec![],
            quotes: vec![],
        }
    }
}
impl Draft {
    pub fn empty(&self) -> bool {
        self.text.text.trim().is_empty() && self.files.is_empty() && self.quotes.is_empty()
    }
    pub fn summary(&self) -> String {
        if self.text.text.trim().is_empty() {
            if let Some(quote) = self.quotes.first() {
                return format!("引用 · {}", quote.chars().take(150).collect::<String>());
            }
            self.files
                .iter()
                .map(Attachment::name)
                .collect::<Vec<_>>()
                .join("、")
        } else {
            self.text.text.trim().chars().take(160).collect()
        }
    }
    pub fn display_text(&self) -> String {
        let (mut text, _, _) = crate::references::input(&self.text, &self.quotes);
        for f in &self.files {
            if let Attachment::File(path) = f {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push('@');
                text.push_str(&path.display().to_string());
            }
        }
        text
    }
    pub fn user_parts(&self) -> Vec<crate::items::UserPart> {
        use crate::items::UserPart;
        self.files
            .iter()
            .map(|f| match f {
                Attachment::Image(p) => UserPart::Image(p.clone()),
                Attachment::Clipboard { bytes, .. } => UserPart::ImageData(bytes.clone()),
                Attachment::Audio(p) => UserPart::Audio(p.to_string_lossy().into_owned()),
                Attachment::File(p) => UserPart::File(p.to_string_lossy().into_owned()),
            })
            .collect()
    }
    fn input(&self, model: &Value) -> Vec<Value> {
        let (mut text, elements, mut input) = crate::references::input(&self.text, &self.quotes);
        for f in &self.files {
            let part = f.input(model);
            // Codex consumes mentions as metadata. Include file references in the prompt too.
            if part["type"] == "mention" {
                text.push_str(&format!("\n@{}", part["path"].as_str().unwrap()));
            }
            input.push(part);
        }
        if !text.is_empty() {
            let mut body = json!({"type":"text","text":text});
            if !elements.is_empty() {
                body["text_elements"] = Value::Array(elements);
            }
            input.insert(0, body);
        }
        input
    }
}
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Options {
    pub plan: bool,
    pub controls: crate::controls::Overrides,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
}
pub struct Outgoing {
    pub id: u64,
    pub draft: Draft,
    pub options: Options,
    pub steer: bool,
}
pub struct FailedSend {
    pub message: Outgoing,
    pub error: String,
}
pub struct PendingEcho {
    pub id: u64,
    pub draft: Draft,
}
impl Outgoing {
    fn params(&self, c: &Chat, cfg: &Config) -> Value {
        let model = if self.steer {
            c.turn_model.as_deref()
        } else {
            self.options
                .model
                .as_deref()
                .or(c.resolved_model.as_deref())
        }
        .unwrap_or_else(|| cfg.default_model());
        let mut params = json!({"threadId":c.thread,"input":self.draft.input(cfg.model(model))});
        if self.steer {
            params["expectedTurnId"] = json!(c.turn);
            return params;
        }
        if let Some(m) = &self.options.model {
            params["model"] = json!(m);
        }
        if let Some(e) = &self.options.effort {
            params["effort"] = json!(e);
        }
        if let Some(speed) = &self.options.speed {
            params["serviceTierForTurn"] = json!(speed);
        }
        crate::controls::apply(&mut params, &self.options, c.policy.as_deref(), cfg);
        if !model.is_empty() && (cfg.collaboration || self.options.plan) {
            let mode = if self.options.plan { "plan" } else { "default" };
            let effort = self
                .options
                .effort
                .as_deref()
                .or_else(|| cfg.values["model_reasoning_effort"].as_str());
            params["collaborationMode"] = json!({"mode":mode,"settings":{"model":model,"reasoning_effort":effort,"developer_instructions":null}});
        }
        params
    }
}
#[derive(Default)]
pub struct Chat {
    pub project: PathBuf,
    pub loose: bool,
    pub thread: Option<String>,
    pub parent: Option<String>,
    pub subagent: bool,
    pub agent_role: String,
    pub nickname: String,
    pub branch: String,
    pub name: String,
    pub preview: String,
    pub updated: i64,
    pub metadata_updated: i64,
    pub status: String,
    pub history: History,
    pub loading: bool,
    pub read: bool,
    pub cursor: Option<String>,
    pub resumed: bool,
    pub thread_config: Value,
    pub policy: Option<Box<crate::controls::SessionPolicy>>,
    pub generative: Option<crate::preferences::Generative>,
    pub draft: Draft,
    pub prompt_height: Option<f32>,
    pub measured_prompt: f32,
    pub options: Options,
    pub usage: Value,
    pub metrics: StreamMetrics,
    pub model_provider: Option<String>,
    pub route: Option<crate::magpie::Route>,
    pub route_seq: u64,
    pub route_fetched: bool,
    pub rollout_path: Option<PathBuf>,
    pub usage_loaded: bool,
    pub approvals: VecDeque<crate::requests::Pending>,
    pub server_project: Option<String>,
    pub project_id: Option<String>,
    pub section: Value,
    pub unread: bool,
    pub archived: bool,
    pub deleted: bool,
    pub has_diff: bool,
    pub history_edit: Option<crate::history_actions::HistoryEdit>,
    pub after_revert: Option<crate::history_actions::Resend>,
    pub plan: crate::plan::Plan,
    pub turn: Option<String>,
    pub turn_model: Option<String>,
    pub resolved_model: Option<String>,
    pub completed_turn: Option<String>,
    pub stopping: bool,
    pub failed: bool,
    pub issue: Option<crate::turn_error::Problem>,
    pub retry: Option<Options>,
    pub queue: VecDeque<Outgoing>,
    pub editing: Option<crate::queue::Edit>,
    pub next_message: u64,
    pub sending: Option<Outgoing>,
    pub sending_echoed: bool,
    pub pending_echo: Option<PendingEcho>,
    pub failed_send: Option<FailedSend>,
    pub compacting: bool,
    pub paused: bool,
}
impl Chat {
    pub fn new(project: PathBuf, loose: bool) -> Self {
        Self {
            project,
            loose,
            ..Self::default()
        }
    }
    pub fn resumed_from(&mut self, response: &Value) {
        if !self.resumed {
            self.policy = Some(Box::new(crate::controls::SessionPolicy::read(response)));
        }
        self.resumed = true;
        self.resolved_model = response["model"].as_str().map(str::to_owned);
    }
    pub fn title(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        if !self.preview.is_empty() {
            return self
                .preview
                .lines()
                .next()
                .unwrap()
                .chars()
                .take(64)
                .collect();
        }
        "新对话".into()
    }
    pub fn clear_retry_notice(&mut self) {
        self.issue.take_if(|issue| issue.retrying);
    }
    pub fn busy(&self) -> bool {
        self.turn.is_some() || self.sending.is_some()
    }
    pub fn has_optimistic_message(&self) -> bool {
        self.sending.is_some() || self.pending_echo.is_some() || self.failed_send.is_some()
    }
    pub fn fail_send(&mut self, error: impl Into<String>) {
        self.pending_echo = None;
        self.sending_echoed = false;
        if let Some(mut msg) = self.sending.take() {
            msg.steer = false;
            self.failed_send = Some(FailedSend {
                message: msg,
                error: error.into(),
            });
        }
        self.paused = true;
        self.failed = true;
        self.stopping = false;
    }
    pub fn waiting(&self) -> bool {
        !self.approvals.is_empty()
            || self.status == "waitingOnApproval"
            || self.status == "waitingOnUserInput"
    }
    pub fn update_status(&mut self, status: &Value) {
        self.status = status["activeFlags"][0]
            .as_str()
            .or_else(|| status["type"].as_str())
            .unwrap_or_default()
            .to_owned();
    }
    pub fn restore(&mut self) {
        self.pending_echo = None;
        self.sending_echoed = false;
        if let Some(mut msg) = self.sending.take() {
            if self.editing.is_none() && self.draft.empty() {
                self.draft = msg.draft;
                self.options = msg.options;
            } else {
                msg.steer = false;
                self.queue.push_front(msg);
            }
        }
        self.paused = true;
        self.failed = true;
        self.stopping = false;
    }
}
impl State {
    pub fn current(&self) -> &Chat {
        &self.chats[self.active]
    }
    pub fn model_name(&self) -> &str {
        self.current()
            .options
            .model
            .as_deref()
            .or_else(|| self.current().resolved_model.as_deref())
            .unwrap_or_else(|| self.config.default_model())
    }
    pub fn select(&mut self, id: usize, tx: &mut Tx) {
        if self.settings {
            self.toggle_settings();
        }
        self.flush_draft();
        if let Err(e) = self.load_draft(id) {
            self.notices.report(format!("无法打开草稿，{e}"));
            return;
        }
        self.tip = None;
        self.rail = Default::default();
        crate::timeline::select(self, id, tx);
        crate::search::switch(self, id);
        self.recent.retain(|&v| v != id);
        self.recent.insert(0, id);
        self.activate_history(id, tx);
        self.prefs.last_thread = self.current().thread.clone();
        self.link_menu = None;
        self.stress = false;
        self.menu = None;
        self.notices.clear_error();
        if self.current().thread.is_some() && !self.current().read {
            self.earlier();
        }
        self.ensure_usage();
        crate::sidebar::selected(self, id);
        tx.focus("prompt", false);
    }
    pub fn new_chat(&mut self, tx: &mut Tx) {
        self.new_in(
            std::env::home_dir().unwrap_or_else(|| self.current().project.clone()),
            true,
            tx,
        );
    }
    pub fn new_in(&mut self, project: PathBuf, loose: bool, tx: &mut Tx) {
        let id = self
            .chats
            .iter()
            .position(|c| c.thread.is_none() && c.loose == loose && (loose || c.project == project))
            .unwrap_or_else(|| {
                self.chats.push(Chat::new(project, loose));
                self.chats.len() - 1
            });
        if !loose {
            self.chats[id].project_id = crate::sidebar::project_id(self, &self.chats[id].project);
        }
        self.select(id, tx);
    }
    pub fn switch_workspace(&mut self, project: PathBuf, loose: bool, tx: &mut Tx) {
        let from = self.active;
        let can_carry = {
            let c = &self.chats[from];
            if c.thread.is_none()
                && c.loose == loose
                && (loose || crate::sidebar::same_path(&c.project, &project))
            {
                tx.focus("prompt", false);
                return;
            }
            c.thread.is_none()
                && !c.busy()
                && c.editing.is_none()
                && c.queue.is_empty()
                && !c.draft.empty()
        };
        if !loose {
            crate::sidebar::reveal_project(self, &project);
        }
        self.new_in(project, loose, tx);
        let dest = self.active;
        if can_carry && dest != from {
            let target_empty = self.chats[dest].draft.empty()
                && self.chats[dest].queue.is_empty()
                && !self.chats[dest].busy();
            if target_empty {
                let draft = std::mem::take(&mut self.chats[from].draft);
                let height = self.chats[from].prompt_height.take();
                let options = self.chats[from].options.clone();
                self.chats[dest].draft = draft;
                self.chats[dest].prompt_height = height;
                self.chats[dest].options = options;
                self.save_draft(from);
                self.save_draft(dest);
            } else {
                self.toast("已切换项目，原草稿已保留");
            }
        }
    }
    pub fn earlier(&mut self) {
        self.load_turns(self.active);
    }
    pub fn load_turns(&mut self, id: usize) {
        let c = &mut self.chats[id];
        if c.loading {
            return;
        }
        c.loading = true;
        let params = json!({"threadId":c.thread,"limit":24,"sortDirection":"desc","itemsView":"full","cursor":c.cursor});
        let generation = c.history.generation();
        self.request(Request::Turns(id, generation), params);
    }
    pub fn submit(&mut self, steer: bool, tx: &mut Tx) {
        let id = self.active;
        let c = &mut self.chats[id];
        if c.archived || c.deleted {
            self.notices.report("请先恢复会话再发送消息");
            return;
        }
        if c.draft.empty() || c.draft.text.is_composing() {
            return;
        }
        if c.history_edit.is_some() {
            self.submit_history_edit(tx);
            return;
        }
        if c.editing.is_some() {
            use crate::queue::EditAction;
            self.finish_edit(
                if steer {
                    EditAction::Steer
                } else {
                    EditAction::Save
                },
                tx,
            );
            return;
        }
        let steer = steer && c.busy() && !c.stopping;
        c.prompt_height = None;
        c.failed_send = None;
        let draft = std::mem::take(&mut c.draft);
        c.draft.text.focused = draft.text.focused;
        tx.focus("prompt", false);
        c.next_message += 1;
        let message = Outgoing {
            id: c.next_message,
            draft,
            options: c.options.clone(),
            steer,
        };
        if steer {
            let pos = c.queue.partition_point(|m| m.steer);
            c.queue.insert(pos, message);
        } else {
            c.queue.push_back(message);
        }
        c.paused = false;
        self.menu = None;
        self.notices.clear_error();
        if c.unread && c.thread.is_some() {
            crate::sidebar::mark_read(self, id);
        }
        self.save_draft(id);
        tx.follow_edge();
        tx.scroll_to_bottom_instant("timeline");
        self.advance(id);
    }
    pub fn advance(&mut self, id: usize) {
        let c = &mut self.chats[id];
        if c.paused || c.stopping || c.sending.is_some() || c.queue.is_empty() || c.loading {
            return;
        }
        if c.editing
            .as_ref()
            .is_some_and(|edit| edit.id == c.queue[0].id)
            || c.turn.is_some() && !c.queue[0].steer
        {
            return;
        }
        let mut msg = c.queue.pop_front().unwrap();
        msg.steer &= c.turn.is_some();
        if !msg.steer {
            c.issue = None;
            c.retry = None;
        }
        c.failed_send = None;
        c.pending_echo = None;
        c.sending_echoed = false;
        self.nav.activity_changed();
        if id == self.active {
            self.nav.keep_active(id);
        }
        c.sending = Some(msg);
        c.failed = false;
        let config = c.sending.as_ref().unwrap().options.controls.config();
        let reconfigure = c.turn.is_none()
            && config != c.thread_config
            && (c.thread_config.is_object() || config != json!({}));
        if (!c.resumed || reconfigure) && c.thread.is_some() {
            let mut params = json!({"threadId":c.thread,"excludeTurns":true});
            if reconfigure || config != json!({}) {
                params["config"] = config;
            }
            self.request(Request::Resume(id), params);
        } else if !c.resumed {
            self.request(
                Request::Project(id),
                json!({"cwd":self.chats[id].project,"excludeOrigins":true}),
            );
        } else {
            self.dispatch(id);
        }
    }
    pub fn dispatch(&mut self, id: usize) {
        let c = &mut self.chats[id];
        if c.stopping && c.turn.is_none() {
            c.restore();
            c.failed = false;
            self.save_draft(id);
            return;
        }
        if c.turn.is_none() && c.generative != Some(self.prefs.generative) {
            let mode = self.prefs.generative;
            let instructions = crate::parts::instructions("", mode);
            let params = json!({"threadId":c.thread,"items":[{"type":"message","role":"developer","content":[{"type":"input_text","text":instructions}]}]});
            self.request(Request::Mode(id, mode), params);
            return;
        }
        let message = c.sending.as_ref().unwrap();
        let params = message.params(c, &self.config);
        let request = if message.steer {
            Request::Steer(id)
        } else {
            c.turn_model = Some(
                message
                    .options
                    .model
                    .clone()
                    .or_else(|| c.resolved_model.clone())
                    .unwrap_or_else(|| self.config.default_model().into()),
            );
            Request::Send(id)
        };
        self.request(request, params);
    }
    pub fn retry_failed_send(&mut self, tx: &mut Tx) {
        let id = self.active;
        let c = &mut self.chats[id];
        if c.busy() || c.loading || c.archived || c.deleted {
            return;
        }
        let Some(failed) = c.failed_send.take() else {
            return;
        };
        c.paused = false;
        c.failed = false;
        c.issue = None;
        c.queue.push_front(failed.message);
        self.notices.clear_error();
        self.save_draft(id);
        tx.scroll_to_bottom_instant("timeline");
        self.advance(id);
    }
    pub fn stop(&mut self) {
        self.stop_chat(self.active);
    }
    pub fn stop_chat(&mut self, id: usize) {
        if self.chats[id].stopping {
            return;
        }
        self.chats[id].stopping = true;
        self.chats[id].paused = true;
        self.save_draft(id);
        if self.chats[id].turn.is_some() {
            self.interrupt(id);
        }
    }
    pub fn interrupt(&mut self, id: usize) {
        let c = &self.chats[id];
        self.request(
            Request::Stop(id),
            json!({"threadId":c.thread,"turnId":c.turn}),
        );
    }
}
#[test]
fn markdown_quotes_precede_the_prompt_and_shift_reference_byte_offsets() {
    let mut draft = Draft::default();
    draft.quotes = vec!["你好\n\nWorld".into(), "下一段".into()];
    assert!(!draft.empty());
    crate::references::Reference::file(std::path::Path::new("abc.rs"))
        .insert(&mut draft.text, 0..0);
    let input = draft.input(&Value::Null);
    let text = input[0]["text"].as_str().unwrap();
    assert_eq!(text, "> 你好\n> \n> World\n\n> 下一段\n\n@abc.rs");
    assert_eq!(
        input[0]["text_elements"][0]["byteRange"]["start"],
        text.find('@').unwrap()
    );
}
