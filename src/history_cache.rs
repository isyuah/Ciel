use crate::{State, git, timeline};
use rune::Tx;
use std::collections::{HashSet, VecDeque};

const ACTIVE_BYTES: usize = 16 * 1024 * 1024;
const COLD_BYTES: usize = 16 * 1024 * 1024;
const COLD_CHATS: usize = 64;

#[derive(Default)]
pub struct HistoryCache {
    order: VecDeque<(usize, usize)>,
    bytes: usize,
    // A chat can be deselected during an edit, page request or approval.
    pinned: HashSet<usize>,
}

impl HistoryCache {
    fn remove(&mut self, id: usize) {
        self.pinned.remove(&id);
        if let Some(i) = self.order.iter().position(|&(key, _)| key == id) {
            self.bytes -= self.order.remove(i).unwrap().1;
        }
    }
}

impl State {
    pub fn activate_history(&mut self, id: usize, tx: &mut Tx) {
        if self.active == id {
            return;
        }
        self.history_cache.remove(id);
        let old = std::mem::replace(&mut self.active, id);
        if self.park_history(old) {
            tx.request_cold_trim();
        }
    }

    // Charge retained capacity on deselection or completion, never on a text delta.
    pub fn park_history(&mut self, id: usize) -> bool {
        if id == self.active {
            return false;
        }
        self.history_cache.remove(id);
        let chat = &mut self.chats[id];
        if chat.deleted || (chat.history.items.is_empty() && chat.history.turns.is_empty()) {
            return false;
        }
        if !chat.can_release_history() {
            self.history_cache.pinned.insert(id);
            return false;
        }
        chat.history.release_views();
        let cost = chat.history.heap_bytes() + git::history_bytes(self, id);
        self.history_cache.bytes += cost;
        self.history_cache.order.push_back((id, cost));
        self.trim_cold(COLD_BYTES)
    }

    fn trim_cold(&mut self, budget: usize) -> bool {
        let mut released = false;
        while self.history_cache.bytes > budget || self.history_cache.order.len() > COLD_CHATS {
            let (id, cost) = self.history_cache.order.pop_front().unwrap();
            self.history_cache.bytes -= cost;
            if !self.chats[id].can_release_history() {
                self.history_cache.pinned.insert(id);
                continue;
            }
            self.discard_history(id);
            git::trim_history(self, id);
            released = true;
        }
        released
    }

    pub fn discard_history(&mut self, id: usize) {
        self.history_cache.remove(id);
        let chat = &mut self.chats[id];
        chat.history.discard();
        chat.cursor = None;
        chat.read = false;
        chat.loading = false;
        timeline::history_changed(self, id);
    }

    // A thread/started notification can register a second slot before the
    // start response arrives. Invalidate page and image requests in both slots.
    pub fn adopt_history(&mut self, old: usize, id: usize) {
        self.history_cache.remove(old);
        self.history_cache.remove(id);
        let mut previous = std::mem::take(&mut self.chats[old]);
        self.chats[old].deleted = true;
        self.chats[old].history.generation = previous.history.generation + 1;
        let chat = &mut self.chats[id];
        previous.history.generation = chat.history.generation + 1;
        previous.history.layout_version = chat.history.layout_version + 1;
        chat.history = previous.history;
        chat.cursor = previous.cursor;
        chat.has_diff = previous.has_diff;
        chat.approvals.append(&mut previous.approvals);
        git::move_history(self, old, id);
        timeline::history_changed(self, old);
        if self.active == old {
            crate::search::switch(self, id);
            self.active = id;
        }
        timeline::history_changed(self, id);
        self.park_history(id);
    }

    pub fn trim_memory(&mut self, tx: &mut Tx) -> bool {
        let ready: Vec<_> = self
            .history_cache
            .pinned
            .iter()
            .copied()
            .filter(|&id| self.chats[id].can_release_history())
            .collect();
        for id in ready {
            self.park_history(id);
        }
        self.trim_cold(if tx.window_visible() { COLD_BYTES } else { 0 });
        let id = self.active;
        let chat = &self.chats[id];
        if !self.stress
            && !self.settings
            && !self.search.finding
            && self.menu.is_none()
            && chat.can_release_history()
            && chat.history.can_trim()
        {
            let budget = ACTIVE_BYTES.saturating_sub(git::history_bytes(self, id));
            let Some(cursor) = self.chats[id].history.trim_older(budget) else {
                return false;
            };
            self.chats[id].cursor = Some(cursor);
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
        let mut chat = Chat::new(Default::default(), false);
        chat.thread = Some(id.to_string());
        chat.read = true;
        chat.cursor = Some("older".into());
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
        s.chats = (0..5).map(loaded).collect();
        s.active = 4;
        s.chats[1].draft.text.insert("draft");
        for i in [0, 1, 2, 3, 0] {
            s.park_history(i);
        }
        s.chats[2].turn = Some("running".into());
        s.chats[3].status = "waitingOnApproval".into();
        let budget = s.chats[0].history.heap_bytes();
        assert!(s.trim_cold(budget));
        let chats = &s.chats;
        assert!(!chats[1].read && chats[1].cursor.is_none());
        assert_eq!(chats[1].draft.text.text, "draft");
        for i in [0, 2, 3, 4] {
            assert_eq!(chats[i].history.items.len(), 1);
        }
    }

    #[test]
    fn hundred_large_chats_stay_bounded() {
        let mut state = State::new();
        state.chats = (0..100).map(loaded).collect();
        for i in 0..100 {
            state.activate_history(i, &mut Tx::default());
            state.chats[i].history.items[0].body = "x".repeat(512 * 1024);
        }
        let retained: usize = state.chats[..99]
            .iter()
            .map(|c| c.history.heap_bytes())
            .sum();
        assert!(retained <= COLD_BYTES);
        assert!(state.chats[0].history.items.is_empty());
        assert_eq!(state.current().history.items[0].body.len(), 512 * 1024);
    }
}
