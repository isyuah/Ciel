use super::{Chat, Request, SessionPolicy};
use crate::audio_tool::SERVER;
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

impl Chat {
    pub(crate) fn resume_identity(&self) -> Value {
        let mut params = json!({"threadId":self.meta.thread, "excludeTurns":true});
        if let Some(cwd) = self.resume_directory() {
            params["cwd"] = json!(cwd);
        }
        params
    }
    pub(super) fn resume_params(&mut self, config: Value) -> Value {
        let mut params = self.resume_identity();
        // An explicit empty object clears cached overrides. Keep the applied
        // config until Codex confirms the resume, including across close retries.
        let clearing = self
            .session
            .config
            .as_object()
            .is_some_and(|previous| !previous.is_empty());
        if config.is_object() && (config != json!({}) || clearing) {
            params["config"] = config.clone();
        }
        self.session.pending_config = config;
        params
    }
}

impl State {
    pub(super) fn next_thread_config(&self, id: ChatId) -> Value {
        let chat = &self.sessions[id];
        let model = chat.runtime.resolved_model.as_deref();
        if let Some(next) = chat.outbox.queue.front() {
            return next.options.thread_config(model, &self.config, &self.prefs);
        }
        let mut config = chat.session.config.clone();
        crate::audio_tool::configure(
            &mut config,
            &chat.input.options,
            model,
            &self.config,
            &self.prefs,
        );
        config
    }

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
        let chat = &self.sessions[id];
        if chat.session.subscription != Subscription::Releasing {
            return;
        }
        if chat.switching_directory() {
            if !matches!(status, Some("unsubscribed" | "notLoaded" | "notSubscribed")) {
                self.sessions[id].session.subscription = Subscription::Inactive;
                return self.rollback_directory(id);
            }
            return self.resubscribe(id, false);
        }
        match status {
            Some(status @ ("unsubscribed" | "notLoaded" | "notSubscribed")) => {
                if status == "notLoaded" {
                    self.sessions[id].session.access = None;
                }
                tracing::debug!(chat = id.0, status, "后台会话订阅已释放");
            }
            _ if !chat.outbox.queue.is_empty()
                && self.next_thread_config(id)[SERVER] != chat.session.config[SERVER] =>
            {
                tracing::warn!(chat = id.0, "无法释放会话以更新音频工具");
                let chat = &mut self.sessions[id];
                chat.session.subscription = Subscription::Subscribed;
                chat.outbox.state.pause();
                self.notices.report("更新音频读取工具失败，请重试发送");
                return;
            }
            _ => tracing::warn!(chat = id.0, "取消订阅结果未知，下次使用时重新恢复"),
        }
        // A re-selection can fetch history immediately, but must not race the
        // unsubscribe with another resume or a turn/start on the same connection.
        self.sessions[id].session.subscription = Subscription::Released;
        self.restore_subscription(id);
    }

    pub(super) fn restore_subscription(&mut self, id: ChatId) {
        if !self.sessions[id].switching_directory()
            && self.sessions[id].session.subscription == Subscription::Released
        {
            self.resubscribe(id, false);
        }
    }

    pub(crate) fn subscribe_for_memory(&mut self, id: ChatId) {
        if !self.sessions[id].switching_directory()
            && matches!(
                self.sessions[id].session.subscription,
                Subscription::Inactive | Subscription::Released
            )
        {
            self.resubscribe(id, false);
        }
    }

    fn resubscribe(&mut self, id: ChatId, retry: bool) {
        let active = self.sessions.active == id;
        let chat = &mut self.sessions[id];
        if (!active && chat.outbox.queue.is_empty() && !chat.switching_directory())
            || chat.meta.archived
            || chat.meta.deleted
            || self.nav.deleting(id)
        {
            chat.session.subscription = Subscription::Released;
            if chat.switching_directory() {
                self.cancel_directory(id);
            }
            return;
        }
        chat.session.subscription = Subscription::Restoring { closed: false };
        let config = self.next_thread_config(id);
        let params = self.sessions[id].resume_params(config);
        self.chat_request(Request::Resubscribe(id, retry), params);
    }

    pub(super) fn subscription_restored(&mut self, id: ChatId, response: &Value) {
        let chat = &mut self.sessions[id];
        if !matches!(chat.session.subscription, Subscription::Restoring { .. }) {
            return;
        }
        if chat.switching_directory() {
            return self.directory_resumed(id, response);
        }
        if !chat.matches_resume(response)
            || response["thread"]["id"].as_str() != chat.meta.thread.as_deref()
        {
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
        if self.sessions[id].switching_directory() {
            return self.rollback_directory(id);
        }
        tracing::warn!(chat = id.0, "恢复会话订阅失败");
        let chat = &mut self.sessions[id];
        chat.session.pending_config = Value::Null;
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
