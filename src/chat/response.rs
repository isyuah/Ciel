use super::*;
use crate::items::Item;

impl State {
    pub fn chat_response(&mut self, req: Request, r: &Value) -> io::Result<()> {
        match req {
            Request::Project(id) => self.project_configured(id, r),
            Request::Mode(id, mode) => {
                self.chats[id].session.generative = Some(mode);
                self.dispatch(id);
            }
            Request::Threads => {
                self.nav.invalidate();
                self.rpc.loading = false;
                self.rpc.cursor = string(&r["nextCursor"]);
                for t in list(&r["data"]) {
                    self.register(t);
                }
                crate::sidebar::receipts(self, &r["readStates"]);
                if self.rpc.cursor.is_some()
                    && !crate::sidebar::server_pins(self)
                    && self
                        .prefs
                        .pinned
                        .iter()
                        .any(|id| !self.rpc.threads.contains_key(id))
                {
                    self.threads();
                }
            }
            Request::Fork(id) => self.fork_ready(id, r)?,
            Request::BeforeCompact(id) => {
                self.chats[id].resumed_from(r);
                self.start_compact(id);
            }
            Request::BeforeRevert(id, item) => {
                self.chats[id].resumed_from(r);
                self.revert(id, item);
            }
            Request::Revert(id) => self.reverted(id, r),
            Request::Turns(id, _) => self.turns_loaded(id, r),
            Request::Start(id) | Request::Resume(id) => self.session_ready(id, r, req)?,
            Request::Send(id) => self.send_accepted(id, r)?,
            Request::Steer(id) => {
                let c = &mut self.chats[id];
                c.outbox.delivery.acknowledge();
                self.save_draft(id);
                self.advance(id);
                self.park_history(id);
            }
            Request::NewPlan(id) => self.prepare_plan(id, r),
            Request::PreparePlan(id, dest) => self.plan_prepared(id, dest, r),
            Request::Read(token) => {
                self.rpc.reading.retain(|_, v| *v != token);
                self.register(&r["thread"]);
                crate::sidebar::receipt(self, &r["thread"]["id"], &r["readState"]);
            }
            Request::Stop(_) | Request::Name | Request::Compact(_) => (),
        }
        Ok(())
    }
    fn project_configured(&mut self, id: usize, r: &Value) {
        let c = &self.chats[id];
        if c.outbox.state.stopping() {
            let c = &mut self.chats[id];
            c.restore();
            c.turn_state.failed = false;
            self.save_draft(id);
            return;
        }
        let existing = r["config"]["developer_instructions"]
            .as_str()
            .unwrap_or_default();
        self.chats[id].session.generative = Some(self.prefs.generative);
        let mut params = json!({"cwd":self.chats[id].workspace.project,"projectId":self.chats[id].workspace.project_id,"developerInstructions":crate::parts::instructions(existing,self.prefs.generative)});
        let config = self.chats[id]
            .outbox
            .delivery
            .sending()
            .unwrap()
            .options
            .controls
            .config();
        if config != json!({}) {
            params["config"] = config;
        }
        self.chat_request(Request::Start(id), params);
    }
    fn fork_ready(&mut self, id: usize, r: &Value) -> io::Result<()> {
        let thread =
            string(&r["thread"]["id"]).ok_or_else(|| io::Error::other("分支缺少会话 ID"))?;
        self.register(&r["thread"]);
        let branch = self.rpc.threads[&thread];
        self.chats[id].history.loading = false;
        let options = self.chats[id].input.options.clone();

        let c = &mut self.chats[branch];

        c.resumed_from(r);
        c.input.options = options;

        self.rpc.select_branch = Some((id, branch));
        self.advance(id);
        Ok(())
    }
    fn reverted(&mut self, id: usize, r: &Value) {
        self.reset_after_revert(id);
        let c = &mut self.chats[id];
        c.meta.preview = string(&r["thread"]["preview"]).unwrap_or_default();
        c.history.cursor = string(&r["turnsBackwardsCursor"]);
        crate::git::reverted(self, id, true);
        if let Some(resend) = self.chats[id].turn_state.after_revert.take() {
            let c = &mut self.chats[id];
            c.outbox.queue.push_front(resend.message);
            c.outbox.state.resume();
            self.save_draft(id);
        }
        self.load_turns(id);
    }
    fn turns_loaded(&mut self, id: usize, r: &Value) {
        let c = &mut self.chats[id];
        let mut items = vec![];
        for turn in list(&r["data"]).rev() {
            let key = turn["id"].as_str().unwrap_or_default();
            let timing = c.history.turns.entry(key.to_owned()).or_default();
            timing.update(turn);
            items.extend(
                list(&turn["items"])
                    .filter_map(|i| Item::parse(key, i, false))
                    .inspect(|item| timing.observe(item)),
            );
        }
        if !c.history.loaded && r["data"][0]["status"] == "failed" {
            c.turn_state.issue = Some(Problem::new(&r["data"][0]["error"], false));
        }
        let cursor = if c.history.loaded {
            c.history.cursor.take()
        } else {
            None
        };
        c.history.prepend_page(items, cursor);
        c.outbox.delivery.clear_echo();
        c.history.loading = false;
        c.history.loaded = true;
        c.turn_state.failed = c
            .turn_state
            .issue
            .as_ref()
            .is_some_and(|issue| !issue.retrying);
        c.history.cursor = string(&r["nextCursor"]);
        crate::git::turns(self, id, r);
        crate::requests::restore(self, id);
        crate::timeline::reindexed(self, id);
        self.advance(id);
        self.park_history(id);
    }
    fn session_ready(&mut self, id: usize, r: &Value, req: Request) -> io::Result<()> {
        let thread = string(&r["thread"]["id"]).ok_or_else(|| io::Error::other("缺少会话 ID"))?;
        if matches!(req, Request::Start(_)) {
            if let Some(&other) = self.rpc.threads.get(&thread)
                && other != id
            {
                self.adopt_history(other, id);
            }
            self.assign_thread(id, thread.clone());
            if self.active == id {
                self.prefs.last_thread = Some(thread.clone());
            }
            if self.chats[id].input.options.plan {
                self.prefs.plan_threads.insert(thread.clone());
                self.save_prefs();
            }
        }
        let c = &mut self.chats[id];
        c.resumed_from(r);
        if let Some(provider) = string(&r["thread"]["modelProvider"])
            .or_else(|| string(&r["modelProvider"]))
            .filter(|s| !s.is_empty())
        {
            c.runtime.provider = Some(provider);
        }
        c.session.config = c
            .outbox
            .delivery
            .sending()
            .unwrap()
            .options
            .controls
            .config();
        c.history.loaded = true;
        c.workspace.branch = string(&r["thread"]["gitInfo"]["branch"]).unwrap_or_default();
        if c.meta.preview.is_empty() {
            c.meta.preview = c.outbox.delivery.sending().unwrap().draft.summary();
        }
        self.rpc.threads.insert(thread.clone(), id);
        crate::sidebar::resolve_project(self, id, string(&r["thread"]["projectId"]));
        self.dispatch(id);
        Ok(())
    }
    fn send_accepted(&mut self, id: usize, r: &Value) -> io::Result<()> {
        let c = &mut self.chats[id];
        let turn = string(&r["turn"]["id"]).ok_or_else(|| io::Error::other("缺少轮次 ID"))?;
        if let Some(policy) = &mut c.session.access {
            policy
                .applied
                .clone_from(&c.outbox.delivery.sending().unwrap().options.controls);
        }
        c.turn_state.retry = c.outbox.delivery.acknowledge();
        self.save_draft(id);
        let c = &mut self.chats[id];
        // Completion may precede the response to turn/start on a fast local server.
        if c.turn_state.completed.as_ref() == Some(&turn) {
            c.outbox.delivery.clear_echo();
            if !c.turn_state.failed {
                c.turn_state.retry = None;
            }
            self.advance(id);
            self.park_history(id);
            return Ok(());
        }
        let interrupt = c.outbox.state.stopping() && c.turn_state.id.is_none();
        c.turn_state.id = Some(turn);
        if interrupt {
            self.interrupt(id);
        } else {
            self.advance(id);
        }
        Ok(())
    }
}
