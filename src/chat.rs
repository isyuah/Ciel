use crate::{State, attachments::Attachment, config::Config, items::History, rpc::Request};
use rune::{TextEdit, Tx};
use serde_json::{Value, json};
use std::{collections::VecDeque, path::PathBuf};

#[derive(Clone)]
pub struct Draft {
    pub text: TextEdit,
    pub files: Vec<Attachment>,
}
impl Default for Draft {
    fn default() -> Self {
        Self {
            text: TextEdit::new(""),
            files: vec![],
        }
    }
}
impl Draft {
    pub fn empty(&self) -> bool {
        self.text.text.trim().is_empty() && self.files.is_empty()
    }
    pub fn summary(&self) -> String {
        if self.text.text.trim().is_empty() {
            self.files
                .iter()
                .map(Attachment::name)
                .collect::<Vec<_>>()
                .join("、")
        } else {
            self.text.text.trim().chars().take(160).collect()
        }
    }
    fn input(&self, model: &Value) -> Vec<Value> {
        let mut input = vec![];
        let mut text = String::new();
        let mut elements = vec![];
        let mut offset = 0;
        for (range, id) in self.text.pills() {
            let reference = crate::references::Reference::decode(id).unwrap();
            text.push_str(&self.text.text[offset..range.start]);
            let start = text.len();
            text.push_str(&reference.plain());
            elements.push(json!({
                "byteRange": {"start":start, "end":text.len()},
                "placeholder": &self.text.text[range.clone()]
            }));
            offset = range.end;
            input.push(json!(reference));
        }
        text.push_str(&self.text.text[offset..]);
        text.truncate(text.trim_end().len());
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
#[derive(Default, Clone)]
pub struct Options {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission: Option<usize>,
    pub speed: Option<String>,
}
pub const PERMISSIONS: [(&str, &str, &str); 3] = [
    ("只读", "readOnly", "on-request"),
    ("工作区写入", "workspaceWrite", "on-request"),
    ("完全访问", "dangerFullAccess", "never"),
];
pub struct Outgoing {
    pub id: u64,
    pub draft: Draft,
    pub options: Options,
    pub steer: bool,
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
        if let Some(i) = self.options.permission {
            let (_, mode, approval) = PERMISSIONS[i];
            params["sandboxPolicy"] = json!({"type":mode});
            if mode == "workspaceWrite" {
                params["sandboxPolicy"]["networkAccess"] =
                    json!(cfg.values["sandbox_workspace_write.network_access"] == true);
            }
            params["approvalPolicy"] = json!(approval);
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
    pub branch: String,
    pub name: String,
    pub preview: String,
    pub updated: i64,
    pub status: String,
    pub history: History,
    pub loading: bool,
    pub read: bool,
    pub cursor: Option<String>,
    pub resumed: bool,
    pub generative: Option<crate::preferences::Generative>,
    pub draft: Draft,
    pub options: Options,
    pub usage: Value,
    pub approvals: VecDeque<(Value, String)>,
    pub turn: Option<String>,
    pub turn_model: Option<String>,
    pub resolved_model: Option<String>,
    pub completed_turn: Option<String>,
    pub stopping: bool,
    pub failed: bool,
    pub issue: Option<crate::turn_error::Problem>,
    pub retry: Option<Outgoing>,
    pub queue: VecDeque<Outgoing>,
    pub editing: Option<crate::queue::Edit>,
    next_message: u64,
    pub sending: Option<Outgoing>,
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
    pub fn busy(&self) -> bool {
        self.turn.is_some() || self.sending.is_some()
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
            self.error = Some(format!("无法打开草稿，{e}"));
            return;
        }
        self.tip = None;
        self.rail = Default::default();
        self.active = id;
        self.link_menu = None;
        self.stress = false;
        self.menu = None;
        self.error = None;
        if self.current().thread.is_some() && !self.current().read {
            self.earlier();
        }
        tx.scroll_to_bottom_instant("timeline");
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
        self.select(id, tx);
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
        self.request(Request::Turns(id), params);
    }
    pub fn submit(&mut self, steer: bool, tx: &mut Tx) {
        let id = self.active;
        let c = &mut self.chats[id];
        if c.draft.empty() {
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
        self.error = None;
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
        c.sending = Some(msg);
        c.failed = false;
        if !c.resumed && c.thread.is_some() {
            let params = json!({"threadId":c.thread,"excludeTurns":true});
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
    pub fn stop(&mut self) {
        let id = self.active;
        if self.chats[id].stopping {
            return;
        }
        self.chats[id].stopping = true;
        self.chats[id].paused = true;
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
