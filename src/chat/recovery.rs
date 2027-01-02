use super::*;
use crate::ChatId;

impl State {
    pub fn disconnect_chats(&mut self, error: &io::Error) {
        for id in self.sessions.ids() {
            if self.sessions[id].outbox.delivery.sending().is_some() {
                self.sessions[id].fail_send(format!("Codex 连接中断，{error}"));
                self.save_draft(id);
            } else if self.sessions[id].busy() {
                self.sessions[id].restore();
                self.sessions[id].turn_state.issue = Some(Problem::new(
                    &json!({"message":format!("Codex 连接中断，{error}")}),
                    false,
                ));
                self.save_draft(id);
            }
            let c = &mut self.sessions[id];
            c.outbox.delivery.clear_echo();
            if let Some(turn) = c.turn_state.id.take() {
                c.history.finish_turn(&turn);
                c.turn_state.plan.finish("interrupted");
            }
            c.workspace.change = None;
            c.session.subscription = Subscription::Inactive;
            c.session.pending_config = Value::Null;
            c.runtime.usage_loaded = false;
            c.runtime.route_fetched = false;
            c.runtime.metrics.clear_live();
            c.turn_state.compacting = false;
            c.history.loading = false;
            c.turn_state.approvals.clear();
            c.turn_state.plan.cancel();
            c.abort_revert();
            c.meta.status.clear();
            self.park_history(id);
        }
        self.notices.report(format!("Codex 连接中断，{error}"));
    }
    pub fn reset_after_revert(&mut self, id: ChatId) {
        self.discard_history(id);
        self.sessions.usage_probe.take_if(|job| job.chat == id);
        self.magpie.invalidate(id);
        self.sessions[id].reset_after_revert();
        if self.sessions.active == id {
            self.menu = None;
        }
    }
    pub fn ensure_usage(&mut self) {
        let id = self.sessions.active;
        let c = &self.sessions[id];
        if c.session.subscribed() || c.runtime.usage_loaded || c.meta.deleted {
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
            .sessions
            .usage_probe
            .as_ref()
            .is_some_and(|p| p.chat == id && p.thread == *thread)
        {
            return;
        }
        let job = rune::Latest::new(waker.clone());
        job.request(path.clone(), crate::rollout_usage::read_latest);
        self.sessions.usage_probe = Some(crate::sessions::UsageProbe {
            chat: id,
            thread: thread.clone(),
            job,
        });
    }
    pub fn poll_usage(&mut self) -> bool {
        let mut selected = false;
        if let Some(result) = self
            .sessions
            .usage_probe
            .as_ref()
            .and_then(|p| p.job.take())
        {
            let probe = self.sessions.usage_probe.take().unwrap();
            let c = &mut self.sessions[probe.chat];
            if c.meta.thread.as_deref() == Some(probe.thread.as_str()) {
                c.runtime.usage_loaded = true;
                if let Some(usage) = result
                    && (!c.session.subscribed() || c.runtime.usage.is_none())
                {
                    c.runtime.usage = Some(usage);
                    selected = true;
                }
            }
        }
        selected
    }
}
