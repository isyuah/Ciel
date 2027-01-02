use super::*;
use crate::ChatId;

#[derive(Clone, Copy)]
pub enum Request {
    Project(ChatId),
    DirectoryTurns(ChatId),
    DirectoryMetadata(ChatId),
    Threads,
    Turns(ChatId, u64),
    Fork(ChatId),
    BeforeCompact(ChatId),
    BeforeRevert(ChatId, usize),
    Revert(ChatId),
    Start(ChatId),
    Resume(ChatId),
    Unsubscribe(ChatId),
    Resubscribe(ChatId, bool),
    Mode(ChatId, crate::preferences::Generative),
    Send(ChatId),
    Steer(ChatId),
    Stop(ChatId),
    Name,
    Compact(ChatId),
    PlanProject(ChatId),
    NewPlan(ChatId),
    PreparePlan(ChatId, ChatId),
    Read(usize),
}
impl Request {
    pub fn method(self) -> &'static str {
        match self {
            Self::Project(_) | Self::PlanProject(_) => "config/read",
            Self::Threads => "thread/list",
            Self::DirectoryMetadata(_) => "thread/metadata/update",
            Self::DirectoryTurns(_) | Self::Turns(..) => "thread/turns/list",
            Self::Start(_) | Self::NewPlan(_) => "thread/start",
            Self::Mode(..) => "thread/inject_items",
            Self::Fork(_) => "thread/fork",
            Self::Revert(_) => "thread/revert",
            Self::BeforeCompact(_)
            | Self::BeforeRevert(..)
            | Self::Resume(_)
            | Self::Resubscribe(..) => "thread/resume",
            Self::Unsubscribe(_) => "thread/unsubscribe",
            Self::Send(_) => "turn/start",
            Self::Steer(_) => "turn/steer",
            Self::Stop(_) => "turn/interrupt",
            Self::Name => "thread/name/set",
            Self::Compact(_) => "thread/compact/start",
            Self::PreparePlan(..) => "thread/prepareApprovedPlan",
            Self::Read(_) => "thread/read",
        }
    }
}
impl State {
    pub fn chat_request(&mut self, request: Request, params: Value) {
        self.request(crate::rpc::Request::Chat(request), params);
    }
    pub fn chat_failed(&mut self, req: Request, error: &Value) {
        match req {
            Request::DirectoryTurns(id) => return self.cancel_directory(id),
            Request::DirectoryMetadata(id) => return self.rollback_directory(id),
            Request::Unsubscribe(id) => return self.unsubscribe_finished(id, None),
            Request::Resubscribe(id, retry) => return self.resubscribe_failed(id, retry, error),
            Request::Project(id)
            | Request::Start(id)
            | Request::Resume(id)
            | Request::Mode(id, _)
            | Request::Send(id)
            | Request::Steer(id) => {
                if matches!(req, Request::Send(_)) {
                    self.workbench.revoke_browser(id);
                }
                let c = &mut self.sessions[id];
                c.session.pending_config = Value::Null;
                if c.outbox.delivery.sending().is_some() {
                    let message = error["message"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("发送失败")
                        .to_owned();
                    c.fail_send(message);
                } else {
                    c.restore();
                    c.turn_state.issue = Some(Problem::new(error, false));
                }
                self.save_draft(id);
                self.park_history(id);
                return;
            }
            Request::Turns(id, _) => {
                let c = &mut self.sessions[id];
                c.history.loading = false;
                c.turn_state.failed = true;
                if !c.outbox.queue.is_empty() {
                    c.outbox.state.pause();
                }
                self.park_history(id);
            }
            Request::BeforeCompact(id) | Request::Compact(id) => {
                self.sessions[id].turn_state.compacting = false;
            }
            Request::Fork(id) | Request::BeforeRevert(id, _) | Request::Revert(id) => {
                if !matches!(req, Request::Fork(_)) {
                    crate::git::reverted(self, id, false);
                }
                self.sessions[id].history.loading = false;
                self.sessions[id].abort_revert();
                self.advance(id);
            }
            Request::Stop(id) => self.sessions[id].outbox.state.finish_stop(),
            Request::Threads => {
                self.sessions.loading = false;
                self.sessions.retry = true;
                self.nav.invalidate();
            }
            Request::Read(token) => {
                let open = self
                    .sessions
                    .open
                    .as_ref()
                    .is_some_and(|(_, id)| self.sessions.reading.get(id) == Some(&token));
                self.sessions.reading.retain(|_, v| *v != token);
                if !open {
                    return;
                }
                self.sessions.open = None;
            }
            Request::PlanProject(id) | Request::NewPlan(id) => {
                self.sessions[id].turn_state.plan.cancel()
            }
            Request::PreparePlan(id, dest) => {
                self.sessions[id].turn_state.plan.cancel();
                self.sessions[dest].history.loading = false;
            }
            Request::Name => (),
        }
        let message = error["message"].as_str().unwrap_or("请求失败");
        self.notices.report_from(req.method(), message);
    }
}
