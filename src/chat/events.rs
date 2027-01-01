use super::*;
use crate::ChatId;

impl State {
    pub(crate) fn notification(&mut self, id: ChatId, method: &str, p: &Value) {
        let c = &mut self.sessions[id];
        let turn = p["turnId"].as_str().unwrap_or_default();
        if (c.turn_state.id.as_deref() == Some(turn)
            && (method.starts_with("item/")
                || matches!(method, "turn/plan/updated" | "turn/diff/updated")
                || method.ends_with("/delta")))
            || method == "turn/started"
            || (method == "serverRequest/resolved"
                && c.turn_state
                    .approvals
                    .iter()
                    .any(|a| a.id == p["requestId"]))
        {
            c.clear_retry_notice();
        }
        if let Some(item) = c.history.event(method, p, self.prefs.follow_latest) {
            if method == "item/completed"
                || !matches!(
                    item.kind,
                    crate::items::Kind::Reply
                        | crate::items::Kind::Plan
                        | crate::items::Kind::Work(crate::items::Activity::Think)
                )
            {
                c.runtime.metrics.close_burst();
            }
            if method == "item/completed" && matches!(item.detail, crate::items::Detail::Compaction)
            {
                c.turn_state.compacting = false;
                self.nav.activity_changed();
            }
            if item.kind == crate::items::Kind::User {
                c.outbox.delivery.observe_echo();
            }
        }
        if method == "item/completed" {
            self.preview_agents(p);
            return;
        }
        let c = &mut self.sessions[id];
        match method {
            "thread/status/changed" => c.update_status(&p["status"]),
            "thread/compacted" => c.turn_state.compacting = false,
            "thread/name/updated" => {
                if !crate::auto_title::name_echo(self, id, &p["threadName"]) {
                    self.sessions[id].meta.name = string(&p["threadName"]).unwrap_or_default();
                }
            }
            "thread/archived" | "thread/deleted" | "thread/closed" | "thread/reverted" => {
                crate::auto_title::cancel(self, id, method);
            }
            "thread/tokenUsage/updated" => {
                let usage = crate::chat::TokenUsage::parse(&p["tokenUsage"]);
                c.runtime.usage = Some(usage);
                c.runtime.usage_loaded = true;
                c.runtime.metrics.on_usage(&usage);
            }
            "serverRequest/resolved" => c
                .turn_state
                .approvals
                .retain(|pending| pending.id != p["requestId"]),
            "error" if c.turn_state.id.as_deref() == Some(turn) => {
                let retrying = p["willRetry"] == true;
                let issue = Problem::new(&p["error"], retrying);
                tracing::warn!(
                    chat = id.0,
                    retrying,
                    code = issue.code,
                    "Codex 轮次返回错误"
                );
                c.turn_state.issue = Some(issue);
            }
            "turn/plan/updated" if c.turn_state.id.as_deref() == Some(turn) => {
                c.turn_state.plan.update(p)
            }
            "turn/started" => self.turn_started(id, p),
            "turn/completed" => self.turn_completed(id, p),
            "item/reasoning/summaryTextDelta"
            | "item/reasoning/textDelta"
            | "item/agentMessage/delta"
            | "item/plan/delta" => c.runtime.metrics.on_delta(std::time::Instant::now()),
            _ => (),
        }
    }
    fn turn_started(&mut self, id: ChatId, p: &Value) {
        tracing::info!(chat = id.0, "会话轮次开始");
        let c = &mut self.sessions[id];
        c.turn_state.plan.clear_progress();
        c.runtime.metrics.on_turn_start(std::time::Instant::now());
        let interrupt = c.outbox.state.stopping() && c.turn_state.id.is_none();
        c.turn_state.id = string(&p["turn"]["id"]);
        c.meta.updated = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        if interrupt {
            self.interrupt(id);
        }
    }
    fn turn_completed(&mut self, id: ChatId, p: &Value) {
        let active = id == self.sessions.active;
        let c = &mut self.sessions[id];
        c.turn_state.compacting = false;
        if c.turn_state.id.as_deref() != p["turn"]["id"].as_str() {
            tracing::debug!(chat = id.0, "忽略非当前轮次的结束通知");
            return;
        }
        tracing::info!(
            chat = id.0,
            status = p["turn"]["status"].as_str(),
            "会话轮次结束"
        );
        self.workbench.revoke_browser(id);
        if let Some(turn) = &c.turn_state.id {
            c.history.finish_turn(turn);
        }
        c.turn_state
            .plan
            .finish(p["turn"]["status"].as_str().unwrap_or_default());
        c.runtime.metrics.on_turn_end(std::time::Instant::now());
        if active {
            self.magpie.request_final_sync(id);
        }
        c.turn_state.completed = c.turn_state.id.take();
        c.outbox.delivery.clear_echo();
        c.outbox.state.finish_stop();
        c.turn_state.approvals.clear();
        c.turn_state.failed = p["turn"]["status"] == "failed";
        if c.turn_state.failed {
            c.outbox.state.pause();
            let issue = Problem::finish(&p["turn"]["error"], c.turn_state.issue.take());
            tracing::error!(
                chat = id.0,
                code = issue.code,
                "会话轮次失败，已暂停发送队列"
            );
            c.turn_state.issue = Some(issue);
        } else {
            c.turn_state.issue = None;
            c.turn_state.retry = None;
            self.advance(id);
        }
        self.save_draft(id);
        if let Some(turn) = p["turn"]["id"].as_str() {
            crate::auto_title::completed(self, id, turn, p["turn"]["status"] == "completed");
        }
    }
    fn preview_agents(&mut self, p: &Value) {
        if let Some(thread) = p["item"]["agentThreadId"].as_str() {
            self.preview_thread(thread);
        }
        if p["item"]["type"] == "collabAgentToolCall" {
            for target in p["item"]["receiverThreadIds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                self.preview_thread(target);
            }
        }
    }
}
