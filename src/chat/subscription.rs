use super::{Request, SessionPolicy};
use crate::{ChatId, State};
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Subscription {
    /// Opening a thread from the list only reads its history.
    #[default]
    Inactive,
    Subscribed,
    Releasing,
    /// Only threads we previously owned are resumed on selection.
    Released,
    Restoring {
        closed: bool,
    },
    WaitingForClose(Instant),
}

impl Subscription {
    pub(crate) fn restoring(self) -> bool {
        matches!(self, Self::Restoring { .. } | Self::WaitingForClose(_))
    }

    pub(crate) fn changing(self) -> bool {
        self == Self::Releasing || self.restoring()
    }
}

impl SessionPolicy {
    pub(crate) fn subscribed(&self) -> bool {
        self.subscription == Subscription::Subscribed
    }
}

impl State {
    pub(crate) fn can_release_subscription(&self, id: ChatId) -> bool {
        let chat = &self.sessions[id];
        self.rpc.ready && chat.session.subscribed() && !chat.meta.subagent && !chat.meta.archived
    }

    pub(crate) fn release_subscription(&mut self, id: ChatId) {
        if !self.can_release_subscription(id) {
            return;
        }
        let chat = &mut self.sessions[id];
        chat.session.subscription = Subscription::Releasing;
        let params = json!({"threadId":chat.meta.thread});
        self.chat_request(Request::Unsubscribe(id), params);
    }

    pub(super) fn unsubscribe_finished(&mut self, id: ChatId, status: Option<&str>) {
        let chat = &mut self.sessions[id];
        if chat.session.subscription != Subscription::Releasing {
            return;
        }
        match status {
            Some(status @ ("unsubscribed" | "notLoaded" | "notSubscribed")) => {
                if status == "notLoaded" {
                    chat.session.access = None;
                }
                tracing::debug!(chat = id.0, status, "后台会话订阅已释放");
            }
            _ => tracing::warn!(chat = id.0, "取消订阅结果未知，下次使用时重新恢复"),
        }
        // A re-selection can fetch history immediately, but must not race the
        // unsubscribe with another resume or a turn/start on the same connection.
        chat.session.subscription = Subscription::Released;
        self.restore_subscription(id);
    }

    pub(super) fn restore_subscription(&mut self, id: ChatId) {
        if self.sessions[id].session.subscription == Subscription::Released {
            self.resubscribe(id, false);
        }
    }

    pub(crate) fn subscribe_for_memory(&mut self, id: ChatId) {
        if matches!(
            self.sessions[id].session.subscription,
            Subscription::Inactive | Subscription::Released
        ) {
            self.resubscribe(id, false);
        }
    }

    fn resubscribe(&mut self, id: ChatId, retry: bool) {
        let active = self.sessions.active == id;
        let chat = &mut self.sessions[id];
        if (!active && chat.outbox.queue.is_empty())
            || chat.meta.archived
            || chat.meta.deleted
            || self.nav.deleting(id)
        {
            chat.session.subscription = Subscription::Released;
            return;
        }
        chat.session.subscription = Subscription::Restoring { closed: false };
        let mut params = json!({"threadId":chat.meta.thread, "excludeTurns":true});
        if chat
            .session
            .config
            .as_object()
            .is_some_and(|config| !config.is_empty())
        {
            params["config"] = chat.session.config.clone();
        }
        self.chat_request(Request::Resubscribe(id, retry), params);
    }

    pub(super) fn subscription_restored(&mut self, id: ChatId, response: &Value) {
        let chat = &mut self.sessions[id];
        if !matches!(chat.session.subscription, Subscription::Restoring { .. }) {
            return;
        }
        if response["thread"]["id"].as_str() != chat.meta.thread.as_deref() {
            self.restore_failed(id);
            return;
        }
        chat.resumed_from(response);
        tracing::debug!(chat = id.0, "已恢复会话订阅");
        crate::hub::subscription_ready(self, id);
        self.advance(id);
        self.park_history(id);
    }

    pub(super) fn resubscribe_failed(&mut self, id: ChatId, retry: bool, error: &Value) {
        let chat = &mut self.sessions[id];
        let Subscription::Restoring { closed } = chat.session.subscription else {
            return;
        };
        // Codex rejects resume during the actual unload. The close notification
        // may arrive on either side of that reply. Retry once, after the event.
        if !retry
            && error["message"]
                .as_str()
                .is_some_and(|msg| msg.contains("is closing"))
        {
            if closed {
                self.resubscribe(id, true);
            } else {
                chat.session.subscription = Subscription::WaitingForClose(Instant::now());
            }
            return;
        }
        self.restore_failed(id);
    }

    pub(crate) fn restore_failed(&mut self, id: ChatId) {
        tracing::warn!(chat = id.0, "恢复会话订阅失败");
        let chat = &mut self.sessions[id];
        chat.session.subscription = Subscription::Released;
        if !chat.outbox.queue.is_empty() {
            chat.outbox.state.pause();
        }
        if self.sessions.active == id {
            self.notices
                .report("恢复会话订阅失败，请重新打开会话或重试发送");
        }
        self.park_history(id);
    }

    /// A close caused by cold eviction belongs to the previous subscription.
    /// Leave drafts and newly queued messages alone while restoring it.
    pub(crate) fn eviction_closed(&mut self, id: ChatId) -> bool {
        let chat = &mut self.sessions[id];
        chat.session.access = None;
        match chat.session.subscription {
            Subscription::Inactive | Subscription::Subscribed => return false,
            Subscription::Releasing | Subscription::Released => (),
            Subscription::Restoring { .. } => {
                chat.session.subscription = Subscription::Restoring { closed: true };
            }
            Subscription::WaitingForClose(_) => self.resubscribe(id, true),
        }
        true
    }
}
