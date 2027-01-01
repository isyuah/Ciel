use super::{ChatId, State};

impl State {
    pub fn visited_at(&self, id: ChatId) -> Option<i64> {
        self.visit_order(id).map(|time| time.div_euclid(1_000_000))
    }

    pub fn visit_order(&self, id: ChatId) -> Option<i64> {
        let meta = &self.sessions[id].meta;
        if meta.deleted {
            return None;
        }
        match &meta.thread {
            Some(thread) => self.prefs.visits.get(thread).copied(),
            None => self.sessions.pending_visits.get(&id).copied(),
        }
    }

    fn next_visit(&mut self) -> i64 {
        // The wall clock can repeat a tick or move backwards, even across restarts.
        let last = self
            .sessions
            .last_visit
            .get_or_insert_with(|| self.prefs.visits.values().copied().max().unwrap_or(0));
        *last = chrono::Utc::now()
            .timestamp_micros()
            .max(last.saturating_add(1));
        *last
    }

    pub(crate) fn record_visit(&mut self, id: ChatId) {
        // Startup restore and automatic fallback after deletion both use select.
        if self.sessions.restoring_select || self.current().meta.deleted {
            return;
        }
        // The initial workspace can start a thread without a preceding select.
        let from = self.sessions.active;
        if self.current().meta.thread.is_none()
            && (self.current().busy() || self.current().history.loading)
            && !self.sessions.pending_visits.contains_key(&from)
        {
            let time = self.next_visit();
            self.sessions.pending_visits.insert(from, time);
        }
        let time = self.next_visit();
        let Some(thread) = &self.sessions[id].meta.thread else {
            self.sessions.pending_visits.insert(id, time);
            return;
        };
        self.prefs.visits.insert(thread.clone(), time);
        self.nav.invalidate();
        // Desktop debounces saves when last_thread changes. Reselecting the
        // current thread (e.g. after startup restore) doesn't trigger that path.
        if self.prefs.last_thread.as_ref() == Some(thread) {
            self.save_prefs();
        }
    }

    pub(super) fn bind_visit(&mut self, id: ChatId, thread: &str, active: bool) {
        // A start response can arrive after the user has moved on. Keep the
        // original selection time and never promote an unseen background slot.
        let time = match self.sessions.pending_visits.remove(&id) {
            Some(time) => time,
            None if active => self.next_visit(),
            None => return,
        };
        self.prefs
            .visits
            .entry(thread.to_owned())
            .and_modify(|previous| *previous = (*previous).max(time))
            .or_insert(time);
        if !active {
            self.save_prefs();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Tx;
    use serde_json::json;

    #[test]
    fn visits_follow_threads_across_restarts_and_ignore_automatic_selections() {
        let mut s = State::new();
        let mut tx = Tx::default();
        // Put both visits on the same wall-clock tick, including after clock rollback.
        let second = chrono::Utc::now().timestamp() + 60;
        s.prefs.visits.insert("previous".into(), second * 1_000_000);
        for thread in ["one", "two"] {
            s.register(&json!({"id": thread}));
            let id = s.sessions.threads[thread];
            s.sessions[id].history.loaded = true;
            s.select(id, &mut tx);
            assert_eq!(s.visited_at(id), Some(second));
        }
        let mut restarted = State::new();
        restarted.prefs = serde_json::from_slice(&serde_json::to_vec(&s.prefs).unwrap()).unwrap();
        for thread in ["two", "one", "preview"] {
            restarted.register(&json!({"id": thread, "updatedAt": second + 1}));
        }
        let one = restarted.sessions.threads["one"];
        let two = restarted.sessions.threads["two"];
        restarted.sessions[one].history.loaded = true;
        restarted.open_thread("one");
        restarted.sessions.open_restoring = true;
        restarted.poll_server(&mut tx);
        assert_eq!(restarted.sessions.active, one);
        assert_eq!(restarted.prefs.visits, s.prefs.visits);
        assert!(restarted.visit_order(one) < restarted.visit_order(two));
        restarted.select(one, &mut tx);
        assert!(restarted.visit_order(one) > restarted.visit_order(two));
    }

    #[test]
    fn binding_a_draft_preserves_its_visit_when_the_user_has_already_switched() {
        let mut s = State::new();
        let mut tx = Tx::default();
        s.new_chat(&mut tx);
        let first = s.sessions.active;
        assert!(s.prefs.visits.is_empty());
        s.new_in("other".into(), crate::chat::WorkspaceKind::Project, &mut tx);
        let second = s.sessions.active;
        s.bind_thread(second, "second".into());
        s.register(&json!({"id": "first"}));
        s.bind_thread(first, "first".into());
        assert_eq!(s.prefs.last_thread.as_deref(), Some("second"));
        assert_eq!(s.prefs.visits.len(), 2);
        assert!(s.visit_order(first).unwrap() < s.visit_order(second).unwrap());
        s.bind_thread(ChatId(0), "background".into());
        assert_eq!(s.visited_at(ChatId(0)), None);
    }

    #[test]
    fn leaving_the_initial_workspace_while_starting_a_thread_keeps_its_visit() {
        let (mut s, _requests) = crate::test_support::connected();
        let mut tx = Tx::default();
        let draft = s.sessions.active;
        s.sessions[draft].input.draft.text.insert("first message");
        s.submit(crate::chat::SendMode::Queue, &mut tx);
        s.register(&json!({"id": "other"}));
        let other = s.sessions.threads["other"];
        s.sessions[other].history.loaded = true;
        s.select(other, &mut tx);
        s.bind_thread(draft, "first".into());
        assert!(s.visit_order(draft).unwrap() < s.visit_order(other).unwrap());
    }

    #[test]
    fn deleting_the_active_thread_does_not_promote_the_automatic_fallback() {
        let mut s = State::new();
        let mut tx = Tx::default();
        for thread in ["keep", "delete"] {
            s.register(&json!({"id": thread}));
            let id = s.sessions.threads[thread];
            s.sessions[id].history.loaded = true;
            s.select(id, &mut tx);
        }
        let keep = s.sessions.threads["keep"];
        let before = s.visit_order(keep);
        crate::sidebar::notify(&mut s, "thread/deleted", &json!({"threadId":"delete"}));
        crate::sidebar::poll(&mut s, &mut tx);
        assert_eq!(s.sessions.active, keep);
        assert_eq!(s.visit_order(keep), before);
        assert!(!s.prefs.visits.contains_key("delete"));
    }
}
