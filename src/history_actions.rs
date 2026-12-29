use crate::{State, chat::Chat, rpc::Request, ui::*};
use rune::{Align, Color, El, Side, row};
use rune_theme_opencode::icons as ic;
use serde_json::json;

impl Chat {
    pub fn can_change_history(&self) -> bool {
        self.thread.is_some()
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
            self.menu = Some(Menu::Revert(i));
        } else {
            self.menu = None;
            self.error = Some("请先结束当前请求并处理完队列。".into());
        }
    }
    pub fn change_history(&mut self, item: usize, fork: bool) {
        self.menu = None;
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
pub fn message_actions(i: usize) -> El {
    row()
        .center_y()
        .gap(1.)
        .child(
            icon_button(&ic::BRANCH, "从这一轮创建分支")
                .size(27., 27.)
                .key(format!("fork-{i}"))
                .on_press(move |s: &mut State| s.change_history(i, true)),
        )
        .child(
            icon_button(&ic::RESET, "回退到这一轮之前")
                .size(27., 27.)
                .key(format!("revert-{i}"))
                .on_press(move |s: &mut State| s.confirm_revert(i)),
        )
}
pub fn confirm(s: &State, i: usize) -> El {
    let history = &s.current().history;
    let turn = history.items[i].turn();
    let first = history
        .items
        .iter()
        .find(|m| m.turn() == turn && m.kind == crate::items::Kind::User)
        .unwrap();
    popup("chat-title", Side::Bottom, Align::Start, 340.)
        .padding(15.)
        .gap(10.)
        .child(label("回退到这一轮之前？", 15., 620.))
        .child(label(&first.body, 13., 520.).truncate().color(accent()))
        .child(
            label(
                "将移除这一轮和之后的全部对话记录，包括同轮插队的消息。本地文件和当前草稿会保留。",
                13.,
                460.,
            )
            .wrap_anywhere()
            .color(muted()),
        )
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(6.)
                .child(button("取消").on_press(|s: &mut State| s.menu = None))
                .child(
                    button("确认回退")
                        .key("confirm-revert")
                        .fill(Color::srgba(0xa24752bb))
                        .on_press(move |s: &mut State| s.change_history(i, false)),
                ),
        )
}
