use super::*;

#[derive(Clone, Copy)]
pub enum Request {
    Project(usize),
    Threads,
    Turns(usize, u64),
    Fork(usize),
    BeforeCompact(usize),
    BeforeRevert(usize, usize),
    Revert(usize),
    Start(usize),
    Resume(usize),
    Mode(usize, crate::preferences::Generative),
    Send(usize),
    Steer(usize),
    Stop(usize),
    Name,
    Compact(usize),
    NewPlan(usize),
    PreparePlan(usize, usize),
    Read(usize),
}
impl Request {
    pub fn method(self) -> &'static str {
        match self {
            Self::Project(_) => "config/read",
            Self::Threads => "thread/list",
            Self::Turns(..) => "thread/turns/list",
            Self::Start(_) => "thread/start",
            Self::Mode(..) => "thread/inject_items",
            Self::Fork(_) => "thread/fork",
            Self::Revert(_) => "thread/revert",
            Self::BeforeCompact(_) | Self::BeforeRevert(..) | Self::Resume(_) => "thread/resume",
            Self::Send(_) => "turn/start",
            Self::Steer(_) => "turn/steer",
            Self::Stop(_) => "turn/interrupt",
            Self::Name => "thread/name/set",
            Self::Compact(_) => "thread/compact/start",
            Self::NewPlan(_) => "thread/start",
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
            Request::Project(id)
            | Request::Start(id)
            | Request::Resume(id)
            | Request::Mode(id, _)
            | Request::Send(id)
            | Request::Steer(id) => {
                let c = &mut self.chats[id];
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
                let c = &mut self.chats[id];
                c.history.loading = false;
                c.turn_state.failed = true;
                if !c.outbox.queue.is_empty() {
                    c.outbox.state.pause();
                }
                self.park_history(id);
            }
            Request::BeforeCompact(id) | Request::Compact(id) => {
                self.chats[id].turn_state.compacting = false;
            }
            Request::Fork(id) | Request::BeforeRevert(id, _) | Request::Revert(id) => {
                if !matches!(req, Request::Fork(_)) {
                    crate::git::reverted(self, id, false);
                }
                self.chats[id].history.loading = false;
                self.chats[id].abort_revert();
                self.advance(id);
            }
            Request::Stop(id) => self.chats[id].outbox.state.finish_stop(),
            Request::Threads => self.rpc.loading = false,
            Request::Read(token) => {
                let open = self
                    .rpc
                    .open
                    .as_ref()
                    .is_some_and(|(_, id)| self.rpc.reading.get(id) == Some(&token));
                self.rpc.reading.retain(|_, v| *v != token);
                if !open {
                    return;
                }
                self.rpc.open = None;
            }
            Request::NewPlan(id) => self.chats[id].turn_state.plan.cancel(),
            Request::PreparePlan(id, dest) => {
                self.chats[id].turn_state.plan.cancel();
                self.chats[dest].history.loading = false;
            }
            Request::Name => (),
        }
        let message = error["message"].as_str().unwrap_or("请求失败");
        self.notices.report_from(req.method(), message);
    }
}
