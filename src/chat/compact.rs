use super::*;
use crate::ChatId;

impl State {
    pub fn compact(&mut self) {
        self.menu = None;
        let id = self.sessions.active;
        if self.sessions[id].meta.thread.is_none() {
            self.toast("当前会话还没有可压缩的上下文");
            return;
        }
        if self.sessions[id].turn_state.compacting {
            self.toast("正在压缩上下文，请稍候");
            return;
        }
        if self.sessions[id].switching_directory()
            || self.sessions[id].busy()
            || self.sessions[id].session.subscription.changing()
            || self.sessions[id].waiting()
            || self.sessions[id].meta.status == "active"
        {
            self.toast("请等当前回复完成后再压缩上下文");
            return;
        }
        self.sessions[id].turn_state.compacting = true;
        self.nav.activity_changed();
        if self.sessions[id].session.subscribed() {
            self.start_compact(id);
        } else {
            self.chat_request(
                Request::BeforeCompact(id),
                self.sessions[id].resume_identity(),
            );
        }
    }
    pub fn start_compact(&mut self, id: ChatId) {
        if let Some(thread) = &self.sessions[id].meta.thread {
            self.chat_request(Request::Compact(id), json!({"threadId": thread}));
        }
    }
}
