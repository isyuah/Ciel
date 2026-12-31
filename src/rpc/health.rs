use super::*;

impl State {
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
        let due = self.rpc.next_check.get_or_insert(now + interval);
        if now >= *due || due.duration_since(now).is_ok_and(|d| d > interval) {
            *due = now + interval;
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
        false
    }
}
