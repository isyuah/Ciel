use crate::{
    State,
    attachments::Attachment,
    blocks::{Copies, Part},
    chat::{Chat, Draft},
    items::{Item, Kind, UserPart},
    references::Inline,
    rpc::Request,
    ui::*,
};
use rune::{Color, El, Tx, el, row};
use rune_theme_opencode::icons as ic;
use serde_json::json;

impl Chat {
    pub fn can_change_history(&self) -> bool {
        self.thread.is_some()
            && !self.deleted
            && !self.archived
            && !self.busy()
            && !self.loading
            && self.queue.is_empty()
            && !self.waiting()
            && self.status != "active"
    }
}
impl State {
    pub fn confirm_revert(&mut self, i: usize) {
        if self.current().can_change_history() {
            self.timeline.editing = None;
            self.menu = Some(Menu::Revert(i));
        } else {
            self.menu = None;
            self.error = Some("请先结束当前请求并处理完队列。".into());
        }
    }
    fn edit_message(&mut self, i: usize) {
        self.confirm_revert(i);
        if self.menu == Some(Menu::Revert(i)) {
            self.timeline.editing = Some(self.current().history.items[i].key.clone());
        }
    }
    fn restore_message(&mut self, i: usize, resend: bool) {
        self.menu = None;
        self.timeline.editing = None;
        if !self.current().can_change_history() {
            self.toast("请先结束当前请求并处理完队列");
            return;
        }
        let item = &self.current().history.items[i];
        if resend && self.current().history.items.last().unwrap().turn() != item.turn() {
            self.toast("只能重新生成最后一轮回答");
            return;
        }
        let draft = match restore(item) {
            Ok(d) => d,
            Err(error) => {
                self.toast(error);
                return;
            }
        };
        self.chats[self.active].history_edit = Some((draft, resend));
        self.change_history(i, false);
    }
    pub fn change_history(&mut self, item: usize, fork: bool) {
        self.menu = None;
        self.timeline.editing = None;
        let id = self.active;
        let chat = &mut self.chats[id];
        if !chat.can_change_history() {
            self.error = Some("请等当前请求结束并处理完队列后再操作会话历史。".into());
            return;
        }
        chat.loading = true;
        let turn = chat.history.items[item].turn();
        if fork {
            let params = json!({"threadId":chat.thread,"lastTurnId":turn,"excludeTurns":true});
            self.request(Request::Fork(id), params);
        } else if chat.resumed {
            self.revert(id, item);
        } else {
            let params = json!({"threadId":chat.thread,"excludeTurns":true});
            self.request(Request::BeforeRevert(id, item), params);
        }
    }
    pub fn revert(&mut self, id: usize, item: usize) {
        let chat = &self.chats[id];
        let params = json!({"threadId":chat.thread,"beforeTurnId":chat.history.items[item].turn()});
        self.request(Request::Revert(id), params);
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
                    .on_press(move |s: &mut State| s.edit_message(i)),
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
                    .on_press(move |s: &mut State| s.restore_message(first, true)),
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
    let edit = s.timeline.editing.as_ref() == Some(&item.key);
    let title = if edit {
        "回退并编辑这条消息？"
    } else {
        "回退到这一轮之前？"
    };
    let mut warning = "将移除这一轮和之后的全部对话记录，包括同轮插队的消息。".to_owned();
    if edit {
        warning.push_str(if c.draft.empty() {
            "原文和附件将放回输入框。"
        } else {
            "已有草稿将保留，原消息会放入暂停的队列。"
        });
    }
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
    if !edit {
        panel = panel.child(crate::git::checkpoint(s, i));
    }
    let key = item.key.clone();
    let confirm = button(if edit {
        "回退并编辑"
    } else {
        "确认回退"
    })
    .focusable(true)
    .key("confirm-revert")
    .fill(Color::srgba(0xa24752bb))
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
        if edit {
            s.restore_message(i, false);
        } else {
            s.change_history(i, false);
        }
    });
    let cancel = button("取消")
        .focusable(true)
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.menu = None;
            s.timeline.editing = None;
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
        .fill(Color::BLACK.alpha(0.23))
        .center()
        .child(appear(panel))
}
