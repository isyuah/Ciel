mod view;

use crate::{
    ChatId, Menu, State,
    attachments::Attachment,
    chat::{Chat, Draft, Request},
    items::{Item, UserPart},
    references::Inline,
};
use rune::Tx;
use serde_json::json;
pub use view::{answer_actions, confirm, confirm_resend, message_actions};

pub enum HistoryAction {
    ForkAt(usize),
    ForkBefore(usize),
    RevertBefore(usize),
}

pub struct HistoryEdit {
    pub original: Draft,
    pub key: String,
    tail: String,
    height: Option<f32>,
}

#[derive(Clone, Copy)]
pub(crate) enum Destination {
    Branch,
    Original,
}

pub struct Resend {
    pub message: crate::chat::Outgoing,
    edited: Option<(String, String)>,
}
impl Chat {
    fn begin_edit(&mut self, key: String, tail: String, draft: Draft) {
        self.input.history_edit = Some(HistoryEdit {
            original: std::mem::replace(&mut self.input.draft, draft),
            key,
            tail,
            height: self.input.prompt_height.take(),
        });
    }
    pub fn abort_revert(&mut self) {
        if let Some(Resend {
            message,
            edited: Some((key, tail)),
        }) = self.turn_state.after_revert.take()
        {
            self.begin_edit(key, tail, message.draft);
        }
    }
    fn idle_history(&self) -> bool {
        self.meta.thread.is_some()
            && !self.switching_directory()
            && !self.meta.deleted
            && !self.busy()
            && !self.turn_state.compacting
            && !self.outbox.state.stopping()
            && !self.history.loading
            && self.outbox.queue.is_empty()
            && !self.waiting()
            && self.meta.status != "active"
    }
    pub fn can_release_history(&self) -> bool {
        // An unsubscribe in flight does not need the cached pages.
        self.input.history_edit.is_none()
            && !self.session.subscription.restoring()
            && self.idle_history()
    }
    fn available(&self) -> bool {
        !self.meta.archived && !self.session.subscription.changing() && self.idle_history()
    }
    pub fn can_change_history(&self) -> bool {
        self.input.history_edit.is_none() && self.available()
    }
}
impl State {
    pub fn confirm_revert(&mut self, i: usize) {
        if self.current().can_change_history() {
            self.menu = Some(Menu::Revert(i));
        } else {
            self.menu = None;
            self.notices.report("请先结束当前请求并处理完队列。");
        }
    }
    pub fn edit_message(&mut self, i: usize, tx: &mut Tx) {
        if !self.current().can_change_history() || self.current().input.draft.text.is_composing() {
            return;
        }
        let item = &self.current().history.items[i];
        let draft = match restore(item) {
            Ok(d) => d,
            Err(reason) => {
                self.toast(reason);
                return;
            }
        };
        let key = item.key.clone();
        let tail = self.current().history.items.last().unwrap().key.clone();
        self.flush_draft();
        self.sessions.current_mut().begin_edit(key, tail, draft);
        self.reset_prompt_context(tx);
    }
    pub fn cancel_history_edit(&mut self, tx: &mut Tx) {
        let c = self.sessions.current_mut();
        let edit = c.input.history_edit.take().unwrap();
        c.input.draft = edit.original;
        c.input.prompt_height = edit.height;
        self.reset_prompt_context(tx);
    }
    pub fn submit_history_edit(&mut self, tx: &mut Tx) {
        let c = self.sessions.current_mut();
        if !c.available() {
            self.toast("请等当前会话空闲后重试");
            return;
        }
        let edit = c.input.history_edit.as_ref().unwrap();
        let Some(i) = c
            .history
            .index_of(&edit.key)
            .filter(|_| c.history.items.last().is_some_and(|m| m.key == edit.tail))
        else {
            self.toast("历史已更新，请重新选择要编辑的消息");
            return;
        };
        self.menu = Some(Menu::Resend(i, c.history.generation()));
        tx.focus("resend-branch", false);
    }
    fn regenerate(&mut self, i: usize, tx: &mut Tx) {
        let c = self.current();
        if c.can_change_history()
            && c.history.items.last().unwrap().turn() == c.history.items[i].turn()
        {
            self.menu = Some(Menu::Resend(i, c.history.generation()));
            tx.focus("resend-branch", false);
        }
    }
    pub(crate) fn confirm_resend(&mut self, destination: Destination, tx: &mut Tx) {
        let Some(Menu::Resend(i, generation)) = self.menu.take() else {
            return;
        };
        let c = self.sessions.current_mut();
        if !c.available() || c.history.generation() != generation {
            self.toast("会话已更新，请重新选择要发送的消息");
            return;
        }
        let (draft, edited) = if let Some(edit) = c.input.history_edit.take() {
            let draft = std::mem::replace(&mut c.input.draft, edit.original);
            c.input.prompt_height = edit.height;
            (draft, Some((edit.key, edit.tail)))
        } else {
            match restore(&c.history.items[i]) {
                Ok(draft) => (draft, None),
                Err(reason) => return self.toast(reason),
            }
        };
        c.outbox.next_message += 1;
        let message = crate::chat::Outgoing {
            id: c.outbox.next_message,
            draft,
            options: c.input.options.clone(),
            mode: crate::chat::SendMode::Queue,
        };
        c.turn_state.after_revert = Some(Resend { message, edited });
        self.reset_prompt_context(tx);
        self.change_history(match destination {
            Destination::Branch => HistoryAction::ForkBefore(i),
            Destination::Original => HistoryAction::RevertBefore(i),
        });
    }
    pub fn change_history(&mut self, action: HistoryAction) {
        self.menu = None;
        let id = self.sessions.active;
        let chat = &mut self.sessions[id];
        if !chat.can_change_history() {
            self.notices
                .report("请等当前请求结束并处理完队列后再操作会话历史。");
            return;
        }
        chat.history.loading = true;
        match action {
            HistoryAction::ForkBefore(item) => {
                let turn = chat.history.items[item].turn();
                let params =
                    json!({"threadId":chat.meta.thread,"beforeTurnId":turn,"excludeTurns":true});
                self.chat_request(Request::Fork(id), params);
            }
            HistoryAction::ForkAt(item) => {
                let turn = chat.history.items[item].turn();
                let params =
                    json!({"threadId":chat.meta.thread,"lastTurnId":turn,"excludeTurns":true});
                self.chat_request(Request::Fork(id), params);
            }
            HistoryAction::RevertBefore(item) if chat.session.subscribed() => self.revert(id, item),
            HistoryAction::RevertBefore(item) => {
                let params = chat.resume_identity();
                self.chat_request(Request::BeforeRevert(id, item), params);
            }
        }
    }
    pub fn revert(&mut self, id: ChatId, item: usize) {
        let chat = &self.sessions[id];
        let params =
            json!({"threadId":chat.meta.thread,"beforeTurnId":chat.history.items[item].turn()});
        self.chat_request(Request::Revert(id), params);
    }
}
pub fn restore(item: &Item) -> Result<Draft, &'static str> {
    let mut draft = Draft::default();
    let mut start = 0;
    let edit = &mut draft.text;
    for (span, reference) in &item.references {
        edit.insert(&item.body[start..span.start]);
        reference.insert(edit, edit.focus..edit.focus);
        start = span.end;
    }
    edit.insert(&item.body[start..]);
    for reference in &item.skills {
        reference.insert(edit, edit.focus..edit.focus);
    }
    let mut remote = item.remote_inputs.iter().peekable();
    for (index, part) in item.user_parts.iter().enumerate() {
        if let Some((_, value)) = remote.next_if(|(i, _)| *i == index) {
            if value["fileId"].is_string() {
                return Err("原附件只有云端文件 ID，请先重新添加附件");
            }
            match part {
                UserPart::Audio(url) => {
                    Inline::Audio(url).insert(edit, edit.focus..edit.focus, "音频")
                }
                UserPart::ImageUrl(url) => {
                    Inline::Image(url).insert(edit, edit.focus..edit.focus, "图片")
                }
                UserPart::Image(path) => draft.files.push(Attachment::Image(path.clone())),
                _ => return Err("原始附件无法恢复"),
            }
            continue;
        }
        draft.files.push(match part {
            UserPart::Image(path) => Attachment::Image(path.clone()),
            UserPart::ImageData(data) => Attachment::screenshot(data.clone()),
            UserPart::Audio(path) => Attachment::Audio(path.into()),
            UserPart::File(path) => Attachment::File(path.into()),
            UserPart::Skill(_) => continue,
            UserPart::ImageUrl(url) => {
                Inline::Image(url).insert(edit, edit.focus..edit.focus, "图片");
                continue;
            }
        });
    }
    if draft.empty() {
        return Err("这条消息没有可恢复的内容");
    }
    Ok(draft)
}

#[test]
fn editing_from_the_timeline_restores_the_draft_on_click_or_escape() {
    let mut rt = crate::app().headless_runtime((1040., 760.), rune::Env::new(true, 1.));
    let c = &mut rt.state.sessions[ChatId(0)];
    c.meta.thread = Some("thread".into());
    c.input.draft.text.insert("待发草稿");
    c.history.snapshot(Item::parse("turn", &json!({"type":"userMessage", "id":"question", "content":[{"type":"text","text":"历史消息"}]}), false).unwrap());
    rt.frame(0.);
    for escape in [false, true] {
        rt.click("edit-0");
        assert_eq!(rt.presented_focus_key(), Some("prompt"));
        assert_eq!(rt.state.current().input.draft.text.text, "历史消息");
        assert!(rt.find("history-edit").is_some());
        if escape {
            rt.key(rune::Key::Escape.into());
            rt.frame(0.);
        } else {
            rt.click("cancel-history-edit");
        }
        assert_eq!(rt.state.current().input.draft.text.text, "待发草稿");
        assert_eq!(rt.state.current().history.items.len(), 1);
        assert!(rt.state.current().input.history_edit.is_none());
    }
}
