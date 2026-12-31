use super::*;

impl State {
    pub(crate) fn receive(&mut self, event: Value) -> io::Result<bool> {
        if let Some(method) = event["method"].as_str() {
            return self.handle_event(method, &event);
        }
        if event["id"] == "initialize" {
            return self.initialized(&event);
        }
        if let Some(request) = event["id"]
            .as_u64()
            .and_then(|i| self.rpc.pending.remove(&i))
        {
            if let Request::Chat(ChatRequest::Turns(id, generation)) = request
                && self.sessions[id].history.generation() != generation
            {
                return Ok(false);
            }
            if let Some(error) = event.get("error").filter(|v| v.is_object()) {
                self.failed_request(request, error);
                return Ok(true);
            } else {
                self.response(request, &event["result"])?;
                return Ok(!matches!(
                    request,
                    Request::Probe
                        | Request::Workbench(
                            crate::workbench::Request::Write(_)
                                | crate::workbench::Request::Resize(_)
                        )
                ));
            }
        }
        Ok(false)
    }
    fn handle_event(&mut self, method: &str, event: &Value) -> io::Result<bool> {
        let p = &event["params"];
        if matches!(method, "process/outputDelta" | "process/exited") {
            return Ok(crate::workbench::notify(self, method, p));
        }
        let thread = p["threadId"]
            .as_str()
            .or_else(|| p["conversationId"].as_str());
        let mut id = thread.and_then(|t| self.sessions.threads.get(t)).copied();
        if id.is_none() && crate::auto_title::event(self, method, event, thread)? {
            return Ok(false);
        }
        if let Some(call) = event.get("id") {
            if let Some(t) = thread
                && id.is_none()
            {
                self.preview_thread(t);
                self.register(&json!({"id":t,"name":"待处理的请求"}));
                id = self.sessions.threads.get(t).copied();
            }
            if let Some(id) = id
                && p["turnId"]
                    .as_str()
                    .is_none_or(|turn| self.sessions[id].turn_state.id.as_deref() == Some(turn))
            {
                self.sessions[id].clear_retry_notice();
            }
            if !id.is_some_and(|id| crate::requests::receive(self, id, call, method, p)) {
                self.notices.report(format!("无法处理该交互请求 {method}"));
                self.rpc.server.as_mut().unwrap().send(json!({"id":call,"error":{"code":-32601,"message":"Unsupported client request"}}))?;
            }
        } else {
            if method.starts_with("item/")
                && (method.ends_with("/delta") || method.ends_with("Delta"))
            {
                let Some(id) = id else {
                    return Ok(false);
                };
                let retrying = self.sessions[id]
                    .turn_state
                    .issue
                    .as_ref()
                    .is_some_and(|issue| issue.retrying);
                let defer_reply = id == self.sessions.active
                    && method == "item/agentMessage/delta"
                    && !retrying
                    && !crate::timeline::redraw_reply(self, p);
                self.notification(id, method, p);
                return Ok(!self.settings
                    && !defer_reply
                    && (id == self.sessions.active
                        || thread.is_some_and(|t| {
                            self.current().history.agent_events.contains_key(t)
                        })));
            }
            if method == "thread/started" {
                self.register(&p["thread"]);
            }
            if let Some(id) = id {
                self.notification(id, method, p);
            }
            crate::requests::notify(self, method, p);
            crate::sidebar::notify(self, method, p);
            crate::composer::notify(self, method, p);
            crate::hub::notify(self, method, p);
            crate::git::notify(self, method, p);
            crate::search::notify(self, method, p);
            crate::desktop::notify(self, method, p);
            crate::account::notify(self, method, p);
            crate::config::notify(self, method, p);
            if let Some(id) = id
                && matches!(
                    method,
                    "turn/completed"
                        | "thread/status/changed"
                        | "thread/closed"
                        | "serverRequest/resolved"
                        | "item/completed"
                        | "hook/completed"
                )
            {
                self.park_history(id);
            }
        }
        Ok(true)
    }
}
