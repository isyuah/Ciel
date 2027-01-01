use super::list::{Layout, Row};
use crate::State;

impl Layout {
    fn sortable(&self, index: usize) -> Option<&str> {
        match &self.rows[index] {
            Row::Group(key) => Some(key),
            Row::Chat(id, key)
                if self.tasks[key].group.is_none() && self.tasks[key].members[0] == *id =>
            {
                Some(key)
            }
            _ => None,
        }
    }

    pub(super) fn destination(&self, index: usize, source: &str, delta: f32) -> Option<&str> {
        if index >= self.rows.len() || self.sortable(index) != Some(source) {
            return None;
        }
        let lane = self.tasks[source].lane;
        let mut current = index;
        let mut remaining = delta.abs();
        let mut result = self.sortable(index).unwrap();
        while remaining > self.rows[current].height() * 0.5 {
            let next = if delta > 0. {
                current + 1
            } else if current > 0 {
                current - 1
            } else {
                break;
            };
            if next == self.rows.len() || matches!(self.rows[next], Row::Heading(..)) {
                break;
            }
            remaining -= self.rows[current].height();
            current = next;
            if let Some(key) = self.sortable(current)
                && self.tasks[key].lane == lane
                && !self.tasks[key].has_draft
            {
                result = key;
            }
        }
        Some(result)
    }

    pub(super) fn reorder(&self, s: &mut State, source: &str, destination: &str) {
        let lane = self.tasks[source].lane;
        let mut order: Vec<_> = (0..self.rows.len())
            .filter_map(|i| self.sortable(i))
            .filter(|key| self.tasks[*key].lane == lane && !self.tasks[*key].has_draft)
            .collect();
        let start = order.iter().position(|key| *key == source).unwrap();
        let end = order.iter().position(|key| *key == destination).unwrap();
        let moved = order.remove(start);
        order.insert(end, moved);
        let rank = chrono::Utc::now().timestamp_micros();
        for (index, key) in order.into_iter().enumerate() {
            s.prefs.tasks.items.entry(key.to_owned()).or_default().order =
                Some(rank - index as i64);
        }
        super::changed(s);
    }
}
