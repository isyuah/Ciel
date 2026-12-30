use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Message(usize),
    PlanHeader(usize),
    PlanFooter(usize),
    Gallery(usize, usize),
    Group(usize, usize),
    Agents(usize, usize),
    Detail(usize),
    Output(usize),
    End(usize),
}
impl Row {
    pub fn first_item(self) -> usize {
        match self {
            Self::Message(i)
            | Self::PlanHeader(i)
            | Self::PlanFooter(i)
            | Self::Gallery(i, _)
            | Self::Group(i, _)
            | Self::Agents(i, _)
            | Self::Detail(i)
            | Self::Output(i)
            | Self::End(i) => i,
        }
    }
    pub fn key(self, history: &History) -> String {
        let (kind, i) = match self {
            Self::Message(i) => ("message", i),
            Self::PlanHeader(i) => ("plan", i),
            Self::PlanFooter(i) => ("plan-footer", i),
            Self::Gallery(i, _) => ("gallery", i),
            Self::Group(i, _) => ("group", i),
            Self::Agents(i, _) => ("agents", i),
            Self::Detail(i) => ("detail", i),
            Self::Output(i) => ("output", i),
            Self::End(i) => ("end", i),
        };
        format!("{kind}-{}", history.items[i].key)
    }
}
impl History {
    pub fn is_final(&self, i: usize, active: Option<&str>) -> bool {
        let item = &self.items[i];
        if item.kind != Kind::Reply
            || item.live()
            || matches!(item.phase, Some(Phase::Commentary | Phase::Partial))
        {
            return false;
        }
        if item.phase.is_none() && active == Some(item.turn()) {
            return false;
        }
        !self.items[i + 1..]
            .iter()
            .take_while(|m| m.turn() == item.turn())
            .any(|m| m.kind != Kind::Notice)
    }
    fn joins_group(&self, i: usize) -> bool {
        if i == 0 {
            return false;
        }
        let prev = &self.items[i - 1];
        let item = &self.items[i];
        prev.turn() == item.turn()
            && matches!((prev.kind,item.kind), (Kind::Work(a), Kind::Work(b)) if (a == Activity::Agent) == (b == Activity::Agent))
    }
    pub fn group_start(&self, i: usize) -> usize {
        let mut start = i;
        while self.joins_group(start) {
            start -= 1;
        }
        start
    }
    // Folding only changes presentation. Keep prompt and agent indexes intact.
    pub(super) fn rebuild_from(&mut self, first: usize) {
        self.first_visible = None;
        // The boundary is always a section start, so its entire predecessor
        // (including an End pointing back to its own header) precedes first.
        let row = self.rows.partition_point(|r| r.first_item() < first);
        self.rows.truncate(row);
        self.headers
            .truncate(self.headers.partition_point(|&(i, _)| i < row));
        for i in first..self.items.len() {
            self.append_row(i);
        }
        self.layout_version += 1;
    }
    pub fn layout(&mut self) {
        self.first_visible = None;
        self.layout_version += 1;
        self.rows.clear();
        self.headers.clear();
        self.prompts.clear();
        self.agent_events.clear();
        for i in 0..self.items.len() {
            self.index_item(i);
            self.append_row(i);
        }
    }
    pub(super) fn append_row(&mut self, i: usize) {
        let item = &self.items[i];
        let same_turn = i > 0 && self.items[i - 1].turn() == item.turn();
        if item.kind == Kind::Plan {
            let header = self.rows.len();
            self.rows.push(Row::PlanHeader(i));
            if item.expanded {
                self.headers.push((header, 0));
                self.rows.push(Row::Message(i));
            }
            self.rows.push(Row::PlanFooter(i));
            if item.expanded {
                self.headers.push((self.rows.len(), 0));
                self.rows.push(Row::End(i));
            }
            return;
        }
        if item.kind == Kind::Gallery {
            if let Some(Row::Gallery(_, end)) = self.rows.last_mut()
                && same_turn
            {
                *end = i + 1;
            } else {
                self.rows.push(Row::Gallery(i, i + 1));
            }
            return;
        }
        if !matches!(item.kind, Kind::Work(_)) {
            self.rows.push(Row::Message(i));
            return;
        }
        let joins = self.joins_group(i);
        if item.kind == Kind::Work(Activity::Agent) {
            if !joins {
                self.last_group_row = self.rows.len();
                self.rows.push(Row::Group(i, i + 1));
                if item.group_open {
                    self.headers.push((self.last_group_row, 0));
                    self.headers.push((self.rows.len(), 1));
                    self.rows.push(Row::Agents(i, i + 1));
                    self.headers.push((self.rows.len(), 0));
                    self.rows.push(Row::End(i));
                }
            } else if let Row::Group(start, end) = &mut self.rows[self.last_group_row] {
                *end = i + 1;
                let start = *start;
                if self.items[start].group_open {
                    self.rows[self.last_group_row + 1] = Row::Agents(start, i + 1);
                }
            }
            return;
        }
        // Keep the header index so appending an expanded step only replaces the end marker.
        let start = match self.rows.last_mut() {
            Some(Row::Group(_, end)) if joins => {
                *end = i + 1;
                return;
            }
            Some(Row::End(start)) if joins => {
                let start = *start;
                self.rows.pop();
                self.headers.pop();
                self.rows[self.last_group_row] = Row::Group(start, i + 1);
                start
            }
            _ => {
                if item.group_open {
                    self.headers.push((self.rows.len(), 0));
                }
                self.last_group_row = self.rows.len();
                self.rows.push(Row::Group(i, i + 1));
                if !item.group_open {
                    return;
                }
                i
            }
        };
        self.headers.push((self.rows.len(), 1));
        self.rows.push(Row::Detail(i));
        if item.expanded {
            self.headers.push((self.rows.len(), 2));
            self.rows.push(Row::Output(i));
        }
        self.headers.push((self.rows.len(), 0));
        self.rows.push(Row::End(start));
    }
}
