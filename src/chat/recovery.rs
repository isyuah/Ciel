use super::*;

impl State {
    pub fn disconnect_chats(&mut self, error: &io::Error) {
        for id in 0..self.chats.len() {
            if self.chats[id].outbox.delivery.sending().is_some() {
                self.chats[id].fail_send(format!("Codex 连接中断，{error}"));
                self.save_draft(id);
            } else if self.chats[id].busy() {
                self.chats[id].restore();
                self.chats[id].turn_state.issue = Some(Problem::new(
                    &json!({"message":format!("Codex 连接中断，{error}")}),
                    false,
                ));
                self.save_draft(id);
            }
            let c = &mut self.chats[id];
            c.outbox.delivery.clear_echo();
            if let Some(turn) = c.turn_state.id.take() {
                c.history.finish_turn(&turn);
            }
            c.session.resumed = false;
            c.runtime.usage_loaded = false;
            c.runtime.route_fetched = false;
            c.runtime.metrics.clear_live();
            c.turn_state.compacting = false;
            c.history.loading = false;
            c.turn_state.approvals.clear();
            c.turn_state.plan = Default::default();
            c.abort_revert();
            c.meta.status.clear();
            self.park_history(id);
        }
        self.notices.report(format!("Codex 连接中断，{error}"));
    }
    pub fn reset_after_revert(&mut self, id: usize) {
        self.discard_history(id);
        self.rpc.usage_probe.take_if(|job| job.chat == id);
        self.magpie.invalidate(id);
        self.chats[id].reset_after_revert();
        if self.active == id {
            self.menu = None;
        }
    }
    pub fn ensure_usage(&mut self) {
        let id = self.active;
        let Some(c) = self.chats.get(id) else {
            return;
        };
        if c.session.resumed || c.runtime.usage_loaded || c.meta.deleted {
            return;
        }
        let (Some(thread), Some(path), Some(waker)) = (
            c.meta.thread.as_ref(),
            c.runtime.rollout_path.as_ref(),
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
        self.rpc.usage_probe = Some(crate::rpc::UsageProbe {
            chat: id,
            thread: thread.clone(),
            job,
        });
    }
    pub fn poll_usage(&mut self) -> bool {
        let mut selected = false;
        if let Some(result) = self.rpc.usage_probe.as_ref().and_then(|p| p.job.take()) {
            let probe = self.rpc.usage_probe.take().unwrap();
            if let Some(c) = self.chats.get_mut(probe.chat)
                && c.meta.thread.as_deref() == Some(probe.thread.as_str())
            {
                c.runtime.usage_loaded = true;
                if let Some(usage) = result
                    && (!c.session.resumed || c.runtime.usage.is_none())
                {
                    c.runtime.usage = Some(usage);
                    selected = true;
                }
            }
        }
        selected
    }
}
