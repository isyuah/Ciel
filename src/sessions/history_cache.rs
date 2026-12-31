use crate::ChatId;
use crate::{State, chat::Subscription, git, timeline};
use rune::Tx;
use std::collections::{HashSet, VecDeque};

const ACTIVE_BYTES: usize = 16 * 1024 * 1024;
const COLD_BYTES: usize = 16 * 1024 * 1024;
const COLD_CHATS: usize = 64;
const IDLE_SUBSCRIPTIONS: usize = 8;

#[derive(Default)]
pub struct HistoryCache {
    order: VecDeque<(ChatId, usize)>,
    bytes: usize,
    // A chat can be deselected during an edit, page request or approval.
    pinned: HashSet<ChatId>,
}

impl HistoryCache {
    fn remove(&mut self, id: ChatId) -> Option<usize> {
        self.pinned.remove(&id);
        let i = self.order.iter().position(|&(key, _)| key == id)?;
        self.bytes -= self.order.remove(i).unwrap().1;
        Some(i)
    }
}

impl State {
    pub fn activate_history(&mut self, id: ChatId, tx: &mut Tx) {
        if self.sessions.active == id {
            return;
        }
        self.sessions.history_cache.remove(id);
        let old = std::mem::replace(&mut self.sessions.active, id);
        if self.park_history(old) {
            tx.request_cold_trim();
        }
    }

    // Charge retained capacity on deselection or completion, never on a text delta.
    pub fn park_history(&mut self, id: ChatId) -> bool {
        if id == self.sessions.active {
            return false;
        }
        let previous = self.sessions.history_cache.remove(id);
        let chat = &self.sessions[id];
        if chat.meta.deleted
            || (!chat.session.subscribed()
                && chat.history.items.is_empty()
                && chat.history.turns.is_empty())
        {
            return false;
        }
        if !self.can_evict(id) {
            self.sessions.history_cache.pinned.insert(id);
            return false;
        }
        let chat = &mut self.sessions[id];
        chat.history.release_views();
        // A delayed status or close from an unsubscribe is not a new visit.
        let position = previous.filter(|_| {
            matches!(
                chat.session.subscription,
                Subscription::Releasing | Subscription::Released
            )
        });
        let cost = chat.history.heap_bytes() + git::history_bytes(self, id);
        let cache = &mut self.sessions.history_cache;
        cache.bytes += cost;
        cache
            .order
            .insert(position.unwrap_or(cache.order.len()), (id, cost));
        self.trim_cold(COLD_BYTES)
    }

    fn can_evict(&self, id: ChatId) -> bool {
        let chat = &self.sessions[id];
        chat.can_release_history()
            && !chat.turn_state.plan.creating()
            && !self.auto_title.in_progress(id)
            && !self.nav.deleting(id)
            && !self.hub.using_thread(chat.meta.thread.as_deref().unwrap())
    }

    fn trim_cold(&mut self, budget: usize) -> bool {
        let mut released = false;
        while (budget == 0 && !self.sessions.history_cache.order.is_empty())
            || self.sessions.history_cache.bytes > budget
            || self.sessions.history_cache.order.len() > COLD_CHATS
        {
            let (id, cost) = self.sessions.history_cache.order.pop_front().unwrap();
            self.sessions.history_cache.bytes -= cost;
            if !self.can_evict(id) {
                self.sessions.history_cache.pinned.insert(id);
                continue;
            }
            self.discard_history(id);
            git::trim_history(self, id);
            self.release_subscription(id);
            tracing::debug!(
                chat = id.0,
                bytes = cost,
                remaining_bytes = self.sessions.history_cache.bytes,
                "已回收后台会话历史"
            );
            released = true;
        }
        self.trim_idle_subscriptions();
        released
    }

    fn trim_idle_subscriptions(&mut self) {
        let order = &self.sessions.history_cache.order;
        if order.len() <= IDLE_SUBSCRIPTIONS {
            return;
        }
        // Keep local pages warm even after Codex can unload the thread.
        let excess: Vec<_> = order
            .iter()
            .rev()
            .map(|&(id, _)| id)
            .filter(|&id| self.can_release_subscription(id) && self.can_evict(id))
            .skip(IDLE_SUBSCRIPTIONS)
            .collect();
        for id in excess {
            self.release_subscription(id);
        }
    }

    pub fn discard_history(&mut self, id: ChatId) {
        self.sessions.history_cache.remove(id);
        let chat = &mut self.sessions[id];
        chat.history.discard();
        self.copies.discard_chat(id);
        timeline::history_changed(self, id);
    }

    // A thread/started notification can register a second slot before the
    // start response arrives. Invalidate page and image requests in both slots.
    pub(super) fn adopt_history(&mut self, old: ChatId, id: ChatId) {
        self.sessions.history_cache.remove(old);
        self.sessions.history_cache.remove(id);
        let mut previous = std::mem::take(&mut self.sessions[old]);
        self.sessions[old].meta.deleted = true;
        let replacement = previous.history.take_for(&self.sessions[id].history);
        self.sessions[old].history = previous.history;
        let chat = &mut self.sessions[id];
        chat.history = replacement;
        chat.turn_state.has_diff = previous.turn_state.has_diff;
        chat.turn_state
            .approvals
            .append(&mut previous.turn_state.approvals);
        git::move_history(self, old, id);
        self.workbench.adopt(old, id);
        timeline::history_changed(self, old);
        if self.sessions.active == old {
            crate::search::switch(self, id);
            self.sessions.active = id;
        }
        timeline::history_changed(self, id);
        self.park_history(id);
    }

    pub fn trim_memory(&mut self, tx: &mut Tx) -> bool {
        let ready: Vec<_> = self
            .sessions
            .history_cache
            .pinned
            .iter()
            .copied()
            .filter(|&id| self.can_evict(id))
            .collect();
        for id in ready {
            self.park_history(id);
        }
        let visible = tx.window_visible();
        self.wallpaper.trim_memory(self.settings && visible);
        self.copies.trim_memory(self.sessions.active, visible);
        self.link_preview.trim_memory(tx.clock(), visible);
        self.audio.trim_memory(visible);
        self.trim_drafts();
        self.trim_cold(if visible { COLD_BYTES } else { 0 });
        let id = self.sessions.active;
        if !visible {
            self.sessions[id].history.release_views();
        } else {
            self.sessions[id].history.release_collapsed_views();
        }
        let chat = &self.sessions[id];
        if !self.stress
            && !self.settings
            && !self.search.local.finding
            && self.menu.is_none()
            && chat.can_release_history()
            && chat.history.can_trim()
        {
            let budget = ACTIVE_BYTES.saturating_sub(git::history_bytes(self, id));
            let Some(cursor) = self.sessions[id].history.trim_older(budget) else {
                return false;
            };
            self.sessions[id].history.cursor = Some(cursor);
            tracing::debug!(chat = id.0, budget, "已裁剪当前会话的历史分页");
            timeline::history_changed(self, id);
            git::trim_history(self, id);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{chat::Chat, items::Item};
    use serde_json::json;

    fn loaded(id: usize) -> Chat {
        let mut chat = Chat::new(Default::default(), crate::chat::WorkspaceKind::Project);
        chat.meta.thread = Some(id.to_string());
        chat.history.loaded = true;
        chat.history.cursor = Some("older".into());
        chat.history.snapshot(
            Item::parse(
                "t",
                &json!({"id":"a","type":"agentMessage","text":"hello"}),
                false,
            )
            .unwrap(),
        );
        chat
    }

    fn subscribed(id: usize) -> Chat {
        let mut chat = loaded(id);
        chat.resumed_from(&json!({"approvalPolicy":"on-request"}));
        chat
    }

    #[test]
    fn idle_limit_releases_the_least_recent_subscription_but_keeps_its_pages() {
        let (mut s, requests) = crate::test_support::connected();
        for i in 1..=8 {
            let id = s.sessions.push(subscribed(i));
            s.park_history(id);
        }
        let mut tx = Tx::default();
        s.select(ChatId(1), &mut tx);
        s.select(ChatId(0), &mut tx);
        assert!(requests.try_recv().is_err());

        let ninth = s.sessions.push(subscribed(9));
        assert!(!s.park_history(ninth));
        let release = requests.try_recv().unwrap();
        assert_eq!(release["method"], "thread/unsubscribe");
        assert_eq!(release["params"]["threadId"], "2");
        s.select(ChatId(2), &mut tx);
        assert_eq!(s.current().history.items[0].body, "hello");
        assert!(requests.try_recv().is_err());
        s.receive(json!({"id":release["id"],"result":{"status":"unsubscribed"}}))
            .unwrap();
        let resume = requests.try_recv().unwrap();
        assert_eq!(resume["method"], "thread/resume");
        assert_eq!(
            resume["params"],
            json!({"threadId":"2","excludeTurns":true})
        );
        s.receive(json!({"id":resume["id"],"result":{"thread":{"id":"2"}}}))
            .unwrap();
        assert!(s.current().session.subscribed());
        assert_eq!(s.current().history.cursor.as_deref(), Some("older"));
        assert!(requests.try_recv().is_err());
        s.select(ChatId(0), &mut tx);
        assert_eq!(requests.try_recv().unwrap()["params"]["threadId"], "3");
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn closing_and_releasing_threads_stay_within_the_history_budget() {
        let (mut s, requests) = crate::test_support::connected();
        for i in 1..=10 {
            let id = s.sessions.push(subscribed(i));
            s.park_history(id);
        }
        let first = requests.try_recv().unwrap();
        let second = requests.try_recv().unwrap();
        assert_eq!(first["params"]["threadId"], "1");
        assert_eq!(second["params"]["threadId"], "2");
        s.receive(json!({"id":first["id"],"result":{"status":"unsubscribed"}}))
            .unwrap();
        s.receive(json!({"method":"thread/closed","params":{"threadId":"1"}}))
            .unwrap();
        s.receive(json!({"method":"thread/status/changed","params":{"threadId":"2","status":{"type":"notLoaded"}}})).unwrap();
        assert!(s.sessions[ChatId(1)].history.loaded);
        let cost = s.sessions[ChatId(1)].history.heap_bytes();
        s.trim_cold(8 * cost);
        assert!(!s.sessions[ChatId(1)].history.loaded);
        assert!(!s.sessions[ChatId(2)].history.loaded);
        for i in 3..=10 {
            assert!(s.sessions[ChatId(i)].history.loaded);
        }
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn only_idle_ordinary_subscriptions_count_towards_the_limit() {
        let (mut s, requests) = crate::test_support::connected();
        for i in 1..=8 {
            let id = s.sessions.push(subscribed(i));
            s.park_history(id);
        }
        let active = s.sessions.push(subscribed(9));
        let read_only = s.sessions.push(loaded(10));
        s.park_history(read_only);
        assert!(requests.try_recv().is_err());
        // Activity can start after a chat was added to the cold cache.
        s.sessions[ChatId(2)].turn_state.id = Some("turn".into());
        s.sessions[ChatId(3)].meta.status = "waitingOnApproval".into();
        s.sessions[ChatId(4)].turn_state.compacting = true;
        s.sessions[ChatId(5)].history.loading = true;
        s.sessions[ChatId(6)].turn_state.id = Some("turn".into());
        s.send_generated(ChatId(6), "queued".into());
        s.sessions[ChatId(6)].turn_state.id = None;
        s.sessions[ChatId(7)].meta.subagent = true;
        s.sessions[ChatId(8)].meta.archived = true;
        s.select(active, &mut Tx::default());
        for i in 11..=17 {
            let id = s.sessions.push(subscribed(i));
            s.park_history(id);
        }
        assert!(requests.try_recv().is_err());
        let ninth = s.sessions.push(subscribed(18));
        s.park_history(ninth);
        let release = requests.try_recv().unwrap();
        assert_eq!(release["method"], "thread/unsubscribe");
        assert_eq!(release["params"]["threadId"], "1");
        assert!(requests.try_recv().is_err());
        assert!(s.trim_cold(0));
        assert_eq!(requests.try_iter().count(), 8);
        assert!(!s.sessions[ChatId(1)].history.loaded);
        assert!(!s.sessions[read_only].history.loaded);
        for i in [2, 3, 4, 5, 6, 9] {
            assert!(s.sessions[ChatId(i)].history.loaded);
        }
        s.trim_cold(0);
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn quick_return_waits_for_unsubscribe_and_retries_after_close_in_either_order() {
        for close_first in [true, false] {
            let (mut s, requests) = crate::test_support::connected();
            let id = s.sessions.push(subscribed(1));
            s.sessions[id].session.generative = Some(s.prefs.generative);
            s.sessions[id]
                .input
                .draft
                .text
                .insert("queued while returning");
            s.park_history(id);
            s.trim_cold(0);
            let release = requests.try_recv().unwrap();
            let mut tx = Tx::default();
            s.select(id, &mut tx);
            let page = requests.try_recv().unwrap();
            assert_eq!(page["method"], "thread/turns/list");
            s.receive(json!({"id":page["id"],"result":{"data":[]}}))
                .unwrap();
            s.submit(crate::chat::SendMode::Queue, &mut tx);
            assert!(requests.try_recv().is_err());
            s.receive(json!({"id":release["id"],"result":{"status":"unsubscribed"}}))
                .unwrap();
            let resume = requests.try_recv().unwrap();
            assert_eq!(resume["method"], "thread/resume");
            assert_eq!(
                resume["params"],
                json!({"threadId":"1","excludeTurns":true})
            );
            let closed = json!({"method":"thread/closed","params":{"threadId":"1"}});
            let error = json!({"id":resume["id"],"error":{"message":"thread 1 is closing; retry thread/resume after the thread is closed"}});
            let events = if close_first {
                [closed, error]
            } else {
                [error, closed]
            };
            for event in events {
                s.receive(event).unwrap();
            }
            let retry = requests.try_recv().unwrap();
            assert_eq!(retry["method"], "thread/resume");
            assert!(requests.try_recv().is_err());
            s.receive(json!({"id":retry["id"],"result":{"thread":{"id":"1"}}}))
                .unwrap();
            let send = requests.try_recv().unwrap();
            assert_eq!(send["method"], "turn/start");
            assert_eq!(send["params"]["input"][0]["text"], "queued while returning");
            assert!(requests.try_recv().is_err());
        }
    }

    #[test]
    fn failed_release_and_restore_keep_history_readable_and_allow_retry() {
        let (mut s, requests) = crate::test_support::connected();
        let id = s.sessions.push(subscribed(1));
        s.sessions[id].session.config = json!({"web_search":"cached"});
        s.park_history(id);
        s.trim_cold(0);
        let release = requests.try_recv().unwrap();
        s.receive(json!({"id":release["id"],"error":{"code":-32601}}))
            .unwrap();
        assert!(requests.try_recv().is_err());
        let mut tx = Tx::default();
        s.select(id, &mut tx);
        let resume = requests.try_recv().unwrap();
        assert_eq!(resume["params"]["config"]["web_search"], "cached");
        let page = requests.try_recv().unwrap();
        s.receive(json!({"id":resume["id"],"result":{"thread":{"id":"other"}}}))
            .unwrap();
        s.receive(json!({"id":page["id"],"result":{"data":[]}}))
            .unwrap();
        assert!(s.current().history.loaded);
        assert!(!s.current().session.subscribed());
        s.select(id, &mut tx);
        let retry = requests.try_recv().unwrap();
        assert_eq!(retry["method"], "thread/resume");
        s.receive(json!({"id":retry["id"],"result":{"thread":{"id":"1"}}}))
            .unwrap();
        assert!(s.current().session.subscribed());
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn evicts_by_bytes_and_recency_preserving_drafts_and_active_requests() {
        let mut s = State::new();
        s.sessions.slots = (0..5).map(loaded).collect();
        s.sessions.active = ChatId(4);
        s.sessions[ChatId(1)].input.draft.text.insert("draft");
        for i in [0, 1, 2, 3, 0] {
            s.park_history(ChatId(i));
        }
        s.sessions[ChatId(2)].turn_state.id = Some("running".into());
        s.sessions[ChatId(3)].meta.status = "waitingOnApproval".into();
        let budget = s.sessions[ChatId(0)].history.heap_bytes();
        assert!(s.trim_cold(budget));
        let chats = &s.sessions.slots;
        assert!(!chats[1].history.loaded && chats[1].history.cursor.is_none());
        assert_eq!(chats[1].input.draft.text.text, "draft");
        for i in [0, 2, 3, 4] {
            assert_eq!(chats[i].history.items.len(), 1);
        }
    }

    #[test]
    fn hundred_large_chats_stay_bounded() {
        let mut state = State::new();
        state.sessions.slots = (0..100).map(loaded).collect();
        for i in state.sessions.ids() {
            state.activate_history(i, &mut Tx::default());
            state.sessions[i].history.items[0].body = "x".repeat(512 * 1024);
        }
        let retained: usize = state.sessions.slots[..99]
            .iter()
            .map(|c| c.history.heap_bytes())
            .sum();
        assert!(retained <= COLD_BYTES);
        assert!(state.sessions[ChatId(0)].history.items.is_empty());
        assert_eq!(state.current().history.items[0].body.len(), 512 * 1024);
    }
}
