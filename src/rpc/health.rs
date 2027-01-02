use super::*;

impl State {
    // Sweep alongside the connection heartbeat. A missing reply or close
    // notification must not block the send queue indefinitely.
    fn expire_subscriptions(&mut self, timeout: Duration) -> bool {
        let expired: Vec<_> = self
            .rpc
            .pending
            .extract_if(|_, (req, start)| {
                matches!(
                    req,
                    Request::Chat(
                        ChatRequest::Unsubscribe(_)
                            | ChatRequest::Resubscribe(..)
                            | ChatRequest::DirectoryTurns(_)
                            | ChatRequest::DirectoryMetadata(_)
                    )
                ) && start.elapsed() >= timeout
            })
            .collect();
        let mut changed = !expired.is_empty();
        for (request_id, (req, _)) in expired {
            tracing::warn!(request_id, method = req.method(), "会话订阅请求超时");
            self.failed_request(req, &Value::Null);
        }
        for id in self.sessions.ids() {
            if let crate::chat::Subscription::WaitingForClose(start) =
                self.sessions[id].session.subscription
                && start.elapsed() >= timeout
            {
                tracing::warn!(chat = id.0, "等待后台会话卸载超时");
                self.restore_failed(id);
                changed = true;
            }
        }
        changed
    }

    pub(super) fn health(&mut self, now: SystemTime, tx: &mut Tx) -> bool {
        if self.rpc.server.is_none() {
            return false;
        }
        if let Some(due) = self.rpc.handshake {
            if now >= due {
                self.disconnect(io::Error::other("Codex 初始化超时"));
                return true;
            }
            tx.wake_after(due.duration_since(now).unwrap_or_default());
            return false;
        }
        if !self.rpc.ready {
            return false;
        }
        let interval = Duration::from_secs(30);
        let mut changed = false;
        let due = self.rpc.next_check.get_or_insert(now + interval);
        if now >= *due || due.duration_since(now).is_ok_and(|d| d > interval) {
            *due = now + interval;
            changed = self.expire_subscriptions(interval);
            if self.rpc.probe.is_some() {
                // A pending deadline may have elapsed entirely during sleep.
                self.rpc.probe = Some(now + Duration::from_secs(12));
            } else {
                self.rpc.probe = Some(now + Duration::from_secs(12));
                self.request(Request::Probe, json!({"limit":1}));
            }
        }
        if let Some(deadline) = self.rpc.probe.or(self.rpc.next_check) {
            if now >= deadline {
                tracing::warn!("Codex 心跳超时，正在重连");
                self.reconnect();
                tx.request_poll();
                return true;
            }
            tx.wake_after(deadline.duration_since(now).unwrap_or_default());
        }
        changed
    }
}
