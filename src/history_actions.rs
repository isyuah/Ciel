use crate::ChatId;
use crate::Menu;
use crate::{
    State,
    attachments::Attachment,
    blocks::{Copies, Part},
    chat::Request,
    chat::{Chat, Draft},
    items::{Item, Kind, UserPart},
    references::Inline,
    ui::*,
};
use rune::{Color, El, Tx, el, row};
use rune_theme_opencode::icons as ic;
use serde_json::json;

pub struct HistoryEdit {
    pub original: Draft,
    pub key: String,
    tail: String,
    height: Option<f32>,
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
            && !self.meta.deleted
            && !self.busy()
            && !self.history.loading
            && self.outbox.queue.is_empty()
            && !self.waiting()
            && self.meta.status != "active"
    }
    pub fn can_release_history(&self) -> bool {
        self.input.history_edit.is_none() && self.idle_history()
    }
    fn available(&self) -> bool {
        !self.meta.archived && self.idle_history()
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
        let edit = c.input.history_edit.take().unwrap();
        let draft = std::mem::replace(&mut c.input.draft, edit.original);
        c.input.prompt_height = edit.height;
        self.reset_prompt_context(tx);
        self.resend_after_revert(i, draft, Some((edit.key, edit.tail)));
    }
    fn regenerate(&mut self, i: usize) {
        let c = self.current();
        if !c.can_change_history() {
            return;
        }
        let item = &c.history.items[i];
        if c.history.items.last().unwrap().turn() != item.turn() {
            self.toast("只能重新生成最后一轮回答");
            return;
        }
        match restore(item) {
            Ok(draft) => self.resend_after_revert(i, draft, None),
            Err(reason) => self.toast(reason),
        }
    }
    fn resend_after_revert(&mut self, i: usize, draft: Draft, edited: Option<(String, String)>) {
        let c = self.sessions.current_mut();
        c.outbox.next_message += 1;
        let message = crate::chat::Outgoing {
            id: c.outbox.next_message,
            draft,
            options: c.input.options.clone(),
            mode: crate::chat::SendMode::Queue,
        };
        c.turn_state.after_revert = Some(Resend { message, edited });
        self.change_history(i, false);
    }
    pub fn change_history(&mut self, item: usize, fork: bool) {
        self.menu = None;
        let id = self.sessions.active;
        let chat = &mut self.sessions[id];
        if !chat.can_change_history() {
            self.notices
                .report("请等当前请求结束并处理完队列后再操作会话历史。");
            return;
        }
        chat.history.loading = true;
        let turn = chat.history.items[item].turn();
        if fork {
            let params = json!({"threadId":chat.meta.thread,"lastTurnId":turn,"excludeTurns":true});
            self.chat_request(Request::Fork(id), params);
        } else if chat.session.resumed {
            self.revert(id, item);
        } else {
            let params = json!({"threadId":chat.meta.thread,"excludeTurns":true});
            self.chat_request(Request::BeforeRevert(id, item), params);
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

pub fn message_actions(s: &State, i: usize, copies: &Copies) -> El {
    let mut bar = row()
        .center_y()
        .gap(1.)
        .radius(10.)
        .fill(Color::srgba(0x29292bed))
        .px(2.)
        .group_opacity(0., 1.)
        .motion(rune::tok::motion::SNAPPY);
    let history = &s.current().history;
    let item = &history.items[i];
    if let Some(time) = item
        .started_ms
        .or_else(|| history.turns.get(item.turn())?.start)
        .and_then(crate::timing::local_time)
    {
        bar = bar.child(label(time, 12., 470.).px(6.).color(muted()));
    }
    if !s.current().history.items[i].body.is_empty() {
        bar = bar.child(
            copies
                .button(Part::Answer, "复制原消息", move |s| {
                    s.current().history.items[i].body.clone()
                })
                .size(27., 27.),
        );
    }
    if s.current().can_change_history() {
        bar = bar
            .child(
                icon_button(&ic::PENCIL_LINE, "编辑并重发")
                    .size(27., 27.)
                    .key(format!("edit-{i}"))
                    .on_press(move |s: &mut State, tx: &mut Tx| s.edit_message(i, tx)),
            )
            .child(
                icon_button(&ic::RESET, "回退到这一轮之前")
                    .size(27., 27.)
                    .key(format!("revert-{i}"))
                    .on_press(move |s: &mut State| s.confirm_revert(i)),
            );
    }
    bar.pin(None, None, Some(5.), Some(0.))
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

pub fn answer_actions(s: &State, i: usize, copies: &Copies) -> El {
    let c = s.current();
    let h = &c.history;
    let item = &h.items[i];
    let mut bar = row().center_y().gap(2.);
    if !item.body.is_empty() {
        bar = bar.child(copies.button(Part::Answer, "复制回答", move |s| {
            s.current().history.items[i].body.clone()
        }));
    }
    if c.can_change_history() {
        bar = bar.child(
            icon_button(&ic::BRANCH, "从此处创建分支")
                .key(format!("fork-{i}"))
                .on_press(move |s: &mut State| s.change_history(i, true)),
        );
        if h.items.last().unwrap().turn() == item.turn()
            && let Some(&first) = h
                .prompts
                .iter()
                .rev()
                .take_while(|&&j| h.items[j].turn() == item.turn())
                .last()
        {
            bar = bar.child(
                icon_button(&ic::REFRESH, "重新生成")
                    .key(format!("regenerate-{i}"))
                    .on_press(move |s: &mut State| s.regenerate(first)),
            );
        }
    }
    if let Some(duration) = h.turns.get(item.turn()).and_then(|time| time.elapsed(item)) {
        bar = bar.child(
            label(duration, 12., 450.)
                .color(muted())
                .group_opacity(0., 1.),
        );
    }
    bar
}

pub fn confirm(s: &State, i: usize) -> El {
    let c = s.current();
    let Some(item) = c
        .history
        .items
        .get(i)
        .filter(|item| item.kind == Kind::User)
    else {
        return el()
            .pin(Some(0.), Some(0.), Some(0.), Some(0.))
            .center()
            .child(button("消息已更新，关闭").on_press(|s: &mut State| s.menu = None));
    };
    let title = "回退到这一轮之前？";
    let warning = "将移除这一轮和之后的全部对话记录，包括同轮插队的消息。";
    let mut panel = floating_panel()
        .w(390.)
        .shrink()
        .min_h(0.)
        .scroll(rune::ScrollSpec::default())
        .padding(17.)
        .gap(12.)
        .hit()
        .child(label(title, 16., 620.))
        .child(label(&item.body, 13., 520.).truncate().color(accent()))
        .child(label(warning, 13., 460.).wrap_anywhere().color(muted()));
    panel = panel.child(crate::git::checkpoint(s, i));
    let key = item.key.clone();
    let confirm = danger("确认回退")
        .key("confirm-revert")
        .on_press(move |s: &mut State| {
            if !s
                .current()
                .history
                .items
                .get(i)
                .is_some_and(|m| m.key == key)
            {
                s.menu = None;
                s.toast("消息已更新，请重新选择");
                return;
            }
            s.change_history(i, false);
        });
    let cancel = button("取消")
        .focusable(true)
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.menu = None;
            tx.focus("prompt", false);
        });
    panel = panel.child(
        row()
            .w_full()
            .justify_end()
            .gap(6.)
            .child(cancel)
            .child(confirm),
    );
    el().pin(Some(0.), Some(0.), Some(0.), Some(0.))
        .fill(modal_scrim(false))
        .center()
        .child(appear(panel))
}
