use super::*;

impl State {
    pub fn compact(&mut self) {
        self.menu = None;
        let id = self.active;
        let Some(thread) = self.chats[id].meta.thread.clone() else {
            self.toast("当前会话还没有可压缩的上下文");
            return;
        };
        if self.chats[id].turn_state.compacting {
            self.toast("正在压缩上下文，请稍候");
            return;
        }
        if self.chats[id].busy()
            || self.chats[id].waiting()
            || self.chats[id].meta.status == "active"
        {
            self.toast("请等当前回复完成后再压缩上下文");
            return;
        }
        self.chats[id].turn_state.compacting = true;
        if self.chats[id].session.resumed {
            self.start_compact(id);
        } else {
            self.chat_request(
                Request::BeforeCompact(id),
                json!({"threadId": thread, "excludeTurns": true}),
            );
        }
    }
    pub fn start_compact(&mut self, id: usize) {
        if let Some(thread) = &self.chats[id].meta.thread {
            self.chat_request(Request::Compact(id), json!({"threadId": thread}));
        }
    }
}
