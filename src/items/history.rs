use super::*;

impl History {
    pub fn index_of(&self, key: &str) -> Option<usize> {
        self.index.get(key).copied()
    }
    pub fn prepend(&mut self, mut before: Vec<Item>) {
        before.retain(|item| !self.index.contains_key(&item.key));
        before.append(&mut self.items);
        self.items = before;
        self.reindex();
    }
    pub(super) fn reindex(&mut self) {
        self.index = self
            .items
            .iter()
            .enumerate()
            .map(|(i, m)| (m.key.clone(), i))
            .collect();
        self.generation += 1;
        self.layout();
    }
    pub fn snapshot(&mut self, mut item: Item) -> usize {
        if matches!(item.detail, Detail::Compaction)
            && let Some(index) = self.index.remove(&format!("{}/compacted", item.turn()))
        {
            self.rename_boundary(&format!("{}/compacted", item.turn()), &item.key);
            self.index.insert(item.key.clone(), index);
        }
        if let Some(&index) = self.index.get(&item.key) {
            let old = &mut self.items[index];
            item.merge_snapshot(old);
            let relayout = item.kind != old.kind;
            if let Detail::Agents { targets, .. } = &old.detail {
                for target in targets {
                    self.agent_events
                        .get_mut(&target.thread)
                        .unwrap()
                        .retain(|&(i, _)| i != index);
                }
            }
            *old = item;
            self.index_agents(index);
            if relayout {
                self.layout();
            }
            index
        } else {
            self.index.insert(item.key.clone(), self.items.len());
            let i = self.items.len();
            self.items.push(item);
            self.index_item(i);
            self.append_row(i);
            self.layout_version += 1;
            i
        }
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn layout_version(&self) -> u64 {
        self.layout_version
    }
    pub fn invalidate(&mut self, i: usize) {
        self.items[i].invalidate();
    }
    pub fn invalidate_all(&mut self) {
        for item in &mut self.items {
            item.invalidate();
        }
    }
    pub fn take_for(&mut self, destination: &Self) -> Self {
        let mut transferred = Self {
            generation: self.generation + 1,
            layout_version: self.layout_version + 1,
            ..Self::default()
        };
        std::mem::swap(self, &mut transferred);
        transferred.loading = false;
        transferred.generation = destination.generation + 1;
        transferred.layout_version = destination.layout_version + 1;
        transferred
    }

    pub(super) fn index_item(&mut self, i: usize) {
        if self.items[i].kind == Kind::User {
            self.prompts.push(i);
        }
        self.index_agents(i);
    }
    pub(super) fn index_agents(&mut self, i: usize) {
        if let Detail::Agents { targets, .. } = &self.items[i].detail {
            for (slot, target) in targets.iter().enumerate() {
                let events = self.agent_events.entry(target.thread.clone()).or_default();
                let at = events.partition_point(|&(event, _)| event < i);
                events.insert(at, (i, slot));
            }
        }
    }
}
