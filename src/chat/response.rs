use super::*;
use crate::ChatId;
use crate::items::Item;

impl Chat {
    pub fn start_params(
        &self,
        project: &Value,
        config: &Value,
        mode: crate::preferences::Generative,
    ) -> Value {
        let existing = project["config"]["developer_instructions"]
            .as_str()
            .unwrap_or_default();
        let mut params = json!({
            "cwd": self.workspace.project,
            "projectId": self.workspace.project_id,
            "developerInstructions": crate::parts::instructions(existing, mode),
        });
        if config != &json!({}) {
            params["config"] = config.clone();
        }
        params
    }
    pub fn configure_session(&mut self, r: &Value) {
        self.resumed_from(r);
        if let Some(provider) = string(&r["thread"]["modelProvider"])
            .or_else(|| string(&r["modelProvider"]))
            .filter(|s| !s.is_empty())
        {
            self.runtime.provider = Some(provider);
        }
        self.history.loaded = true;
        self.workspace.branch = string(&r["thread"]["gitInfo"]["branch"]).unwrap_or_default();
    }
}

impl State {
    pub fn chat_response(&mut self, req: Request, r: &Value) -> io::Result<()> {
        if let Request::BeforeCompact(id) | Request::BeforeRevert(id, _) = req
            && !self.sessions[id].matches_resume(r)
        {
            self.chat_failed(req, &json!({"message":"恢复会话的工作目录不匹配"}));
            return Ok(());
        }
        match req {
            Request::DirectoryTurns(id) => self.directory_turns(id, r),
            Request::DirectoryMetadata(id) => self.directory_saved(id, r),
            Request::Project(id) => self.project_configured(id, r),
            Request::Mode(id, mode) => {
                self.sessions[id].session.generative = Some(mode);
                self.dispatch(id);
            }
            Request::Threads => {
                let (data, next) = match crate::rpc::thread_page(r, self.sessions.cursor.as_deref())
                {
                    Ok(page) => page,
                    Err(message) => {
                        tracing::warn!(stage = "thread/list", message, "会话列表分页失败");
                        self.chat_failed(req, &json!({"message":message}));
                        return Ok(());
                    }
                };
                self.nav.invalidate();
                self.sessions.loading = false;
                self.sessions.cursor = next;
                for t in data {
                    self.register(t);
                }
                crate::sidebar::receipts(self, &r["readStates"]);
                if self.sessions.cursor.is_some()
                    && !crate::sidebar::server_pins(self)
                    && self
                        .prefs
                        .pinned
                        .iter()
                        .any(|id| !self.sessions.threads.contains_key(id))
                {
                    self.threads();
                }
            }
            Request::Fork(id) => self.fork_ready(id, r)?,
            Request::BeforeCompact(id) => {
                self.sessions[id].resumed_from(r);
                self.start_compact(id);
            }
            Request::BeforeRevert(id, item) => {
                self.sessions[id].resumed_from(r);
                self.revert(id, item);
            }
            Request::Revert(id) => self.reverted(id, r),
            Request::Turns(id, _) => self.turns_loaded(id, r),
            Request::Unsubscribe(id) => self.unsubscribe_finished(id, r["status"].as_str()),
            Request::Resubscribe(id, _) => self.subscription_restored(id, r),
            Request::Start(id) | Request::Resume(id) => self.session_ready(id, r, req)?,
            Request::Send(id) => self.send_accepted(id, r)?,
            Request::Steer(id) => {
                let c = &mut self.sessions[id];
                c.outbox.delivery.acknowledge();
                self.save_draft(id);
                self.advance(id);
                self.park_history(id);
            }
            Request::PlanProject(id) => self.start_plan_thread(id, r),
            Request::NewPlan(id) => self.prepare_plan(id, r),
            Request::PreparePlan(id, dest) => self.plan_prepared(id, dest, r),
            Request::Read(token) => {
                self.sessions.reading.retain(|_, v| *v != token);
                self.register(&r["thread"]);
                crate::sidebar::receipt(self, &r["thread"]["id"], &r["readState"]);
            }
            Request::Stop(_) | Request::Name | Request::Compact(_) => (),
        }
        Ok(())
    }
    fn project_configured(&mut self, id: ChatId, r: &Value) {
        let c = &mut self.sessions[id];
        if c.outbox.state.stopping() {
            c.restore();
            c.turn_state.failed = false;
            self.save_draft(id);
            return;
        }
        let options = &c.outbox.delivery.sending().unwrap().options;
        let config =
            options.thread_config(r["config"]["model"].as_str(), &self.config, &self.prefs);
        let params = c.start_params(r, &config, self.prefs.generative);
        c.session.pending_config = config;
        c.session.generative = Some(self.prefs.generative);
        self.chat_request(Request::Start(id), params);
    }
    fn fork_ready(&mut self, id: ChatId, r: &Value) -> io::Result<()> {
        let thread =
            string(&r["thread"]["id"]).ok_or_else(|| io::Error::other("分支缺少会话 ID"))?;
        self.register(&r["thread"]);
        let branch = self.sessions.threads[&thread];
        if branch == id {
            self.chat_failed(Request::Fork(id), &json!({"message":"服务未创建独立分支"}));
            return Ok(());
        }
        self.sessions[id].history.loading = false;
        let options = self.sessions[id].input.options.clone();

        let c = &mut self.sessions[branch];

        c.resumed_from(r);
        c.input.options = options;

        if let Some(resend) = self.sessions[id].turn_state.after_revert.take() {
            let target = &mut self.sessions[branch];
            target.outbox.next_message += 1;
            let mut message = resend.message;
            message.id = target.outbox.next_message;
            target.outbox.queue.push_front(message);
            target.outbox.state.resume();
            self.save_submission(branch);
            self.load_turns(branch);
        }
        self.sessions.select_branch = Some((id, branch));
        self.advance(id);
        Ok(())
    }
    fn reverted(&mut self, id: ChatId, r: &Value) {
        self.reset_after_revert(id);
        let c = &mut self.sessions[id];
        c.meta.preview = string(&r["thread"]["preview"]).unwrap_or_default();
        c.history.cursor = string(&r["turnsBackwardsCursor"]);
        crate::git::reverted(self, id, true);
        if let Some(resend) = self.sessions[id].turn_state.after_revert.take() {
            let c = &mut self.sessions[id];
            c.outbox.queue.push_front(resend.message);
            c.outbox.state.resume();
            self.save_draft(id);
        }
        self.load_turns(id);
    }
    fn turns_loaded(&mut self, id: ChatId, r: &Value) {
        let c = &mut self.sessions[id];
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
        self.nav.activity_changed();
    }
    fn session_ready(&mut self, id: ChatId, r: &Value, req: Request) -> io::Result<()> {
        let thread = string(&r["thread"]["id"]).ok_or_else(|| io::Error::other("缺少会话 ID"))?;
        if matches!(req, Request::Resume(_)) && !self.sessions[id].matches_resume(r) {
            self.sessions[id].session.subscription = Subscription::Inactive;
            self.chat_failed(
                req,
                &json!({"message":"服务端工作目录不匹配，已停止发送，请重新切换目录"}),
            );
            return Ok(());
        }
        if matches!(req, Request::Start(_)) {
            crate::auto_title::created(self, id, &r["thread"]);
            self.bind_thread(id, thread.clone());
            if self.sessions[id].input.options.plan {
                self.prefs.plan_threads.insert(thread.clone());
                self.save_prefs();
            }
        }
        let c = &mut self.sessions[id];
        c.configure_session(r);
        if c.meta.preview.is_empty() {
            c.meta.preview = c.outbox.delivery.sending().unwrap().draft.summary();
        }

        crate::sidebar::resolve_project(self, id, string(&r["thread"]["projectId"]));
        self.dispatch(id);
        Ok(())
    }
    fn send_accepted(&mut self, id: ChatId, r: &Value) -> io::Result<()> {
        let turn = string(&r["turn"]["id"]).ok_or_else(|| io::Error::other("缺少轮次 ID"))?;
        crate::auto_title::accepted(self, id, &turn);
        crate::workbench::browser::agent::accepted(self, id);
        let c = &mut self.sessions[id];
        if let Some(policy) = &mut c.session.access {
            policy
                .applied
                .clone_from(&c.outbox.delivery.sending().unwrap().options.controls);
        }
        c.turn_state.retry = c.outbox.delivery.acknowledge();
        self.save_draft(id);
        let c = &mut self.sessions[id];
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
