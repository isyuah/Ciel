use crate::ChatId;
use crate::{State, git, timeline};
use rune::Tx;
use std::collections::{HashSet, VecDeque};

const ACTIVE_BYTES: usize = 16 * 1024 * 1024;
const COLD_BYTES: usize = 16 * 1024 * 1024;
const COLD_CHATS: usize = 64;

#[derive(Default)]
pub struct HistoryCache {
    order: VecDeque<(ChatId, usize)>,
    bytes: usize,
    // A chat can be deselected during an edit, page request or approval.
    pinned: HashSet<ChatId>,
}

impl HistoryCache {
    pub(super) fn remove(&mut self, id: ChatId) {
        self.pinned.remove(&id);
        if let Some(i) = self.order.iter().position(|&(key, _)| key == id) {
            self.bytes -= self.order.remove(i).unwrap().1;
        }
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
        self.sessions.history_cache.remove(id);
        let chat = &mut self.sessions[id];
        if chat.meta.deleted || (chat.history.items.is_empty() && chat.history.turns.is_empty()) {
            return false;
        }
        if !chat.can_release_history() {
            self.sessions.history_cache.pinned.insert(id);
            return false;
        }
        chat.history.release_views();
        let cost = chat.history.heap_bytes() + git::history_bytes(self, id);
        self.sessions.history_cache.bytes += cost;
        self.sessions.history_cache.order.push_back((id, cost));
        self.trim_cold(COLD_BYTES)
    }

    fn trim_cold(&mut self, budget: usize) -> bool {
        let mut released = false;
        while self.sessions.history_cache.bytes > budget
            || self.sessions.history_cache.order.len() > COLD_CHATS
        {
            let (id, cost) = self.sessions.history_cache.order.pop_front().unwrap();
            self.sessions.history_cache.bytes -= cost;
            if !self.sessions[id].can_release_history() {
                self.sessions.history_cache.pinned.insert(id);
                continue;
            }
            self.discard_history(id);
            git::trim_history(self, id);
            tracing::debug!(
                chat = id.0,
                bytes = cost,
                remaining_bytes = self.sessions.history_cache.bytes,
                "已回收后台会话历史"
            );
            released = true;
        }
        released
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
            .filter(|&id| self.sessions[id].can_release_history())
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
