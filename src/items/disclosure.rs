use super::*;

impl History {
    pub fn set_follow(&mut self, enabled: bool) {
        let target = if enabled {
            self.items
                .iter()
                .rposition(|m| m.live() && matches!(m.kind, Kind::Work(_)))
        } else {
            None
        };
        self.follow(target);
    }
    pub(super) fn follow(&mut self, target: Option<usize>) {
        let previous = self
            .followed
            .take()
            .and_then(|key| self.index.get(&key).copied());
        let mut start = self.items.len();
        for (index, open) in [(previous, false), (target, true)] {
            let Some(i) = index else {
                continue;
            };
            if !matches!(self.items[i].kind, Kind::Work(_)) {
                continue;
            }
            let first = self.group_start(i);
            if !self.items[first].manual_group {
                self.items[first].group_open = open;
            }
            if !self.items[i].manual_step {
                self.items[i].expanded = open;
            }
            if !open && (!self.items[first].group_open || !self.items[i].expanded) {
                self.items[i].release_view();
            }
            start = start.min(first);
        }
        self.followed = target.map(|i| self.items[i].key.clone());
        if start < self.items.len() {
            self.rebuild_from(start);
        }
    }
    pub fn toggle_work(&mut self, i: usize, group: bool) {
        let start = self.group_start(i);
        if group {
            let item = &mut self.items[i];
            item.manual_group = true;
            item.group_open = !item.group_open;
            if !item.group_open {
                let mut cursor = start;
                while cursor < self.items.len()
                    && matches!(self.items[cursor].kind, Kind::Work(_))
                    && self.items[cursor].turn() == self.items[start].turn()
                {
                    self.items[cursor].release_view();
                    cursor += 1;
                }
            }
        } else {
            let item = &mut self.items[i];
            item.manual_step = true;
            item.expanded = !item.expanded;
            if !item.expanded {
                item.release_view();
            }
        }
        self.rebuild_from(start);
    }
    pub fn expand(&mut self, i: usize) {
        let first = self.group_start(i);
        self.items[first].manual_group = true;
        self.items[first].group_open = true;
        self.items[i].manual_step = true;
        self.items[i].expanded = true;
        self.rebuild_from(first);
    }
    pub fn set_message_expanded(&mut self, i: usize, expanded: bool) {
        self.items[i].expanded = expanded;
        if self.items[i].kind == Kind::Plan {
            self.rebuild_from(i);
        } else {
            self.invalidate(i);
            self.layout_version += 1;
        }
    }
    pub fn reveal(&mut self, i: usize) -> Row {
        let row = match self.items[i].kind {
            Kind::Work(Activity::Agent) => {
                self.expand(i);
                Row::Agents(self.group_start(i), i + 1)
            }
            Kind::Work(_) => {
                self.expand(i);
                Row::Output(i)
            }
            Kind::Gallery => {
                let group = self
                    .rows
                    .iter()
                    .copied()
                    .find(|r| matches!(*r,Row::Gallery(start,end) if (start..end).contains(&i)))
                    .unwrap();
                if let Row::Gallery(start, _) = group {
                    self.items[start].group_open = true;
                }
                group
            }
            Kind::User => {
                self.items[i].expanded = true;
                Row::Message(i)
            }
            Kind::Plan => {
                if !self.items[i].expanded {
                    self.set_message_expanded(i, true);
                }
                Row::PlanHeader(i)
            }
            _ => Row::Message(i),
        };
        self.items[i].revision += 1;

        row
    }
}
