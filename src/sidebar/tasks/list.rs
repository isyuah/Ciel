use super::{Disposition, Item, Status};
use crate::sidebar::{activity, listing, project_name};
use crate::{ChatId, State};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(in crate::sidebar) enum Lane {
    Pinned,
    Inbox,
    Working,
    Later,
    Settled,
}

impl Lane {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pinned => "置顶",
            Self::Inbox => "待处理",
            Self::Working => "工作中",
            Self::Later => "稍后处理",
            Self::Settled => "已完成",
        }
    }

    pub fn foldable(self) -> bool {
        matches!(self, Self::Working | Self::Later | Self::Settled)
    }

    pub(super) fn can_collapse(self, searching: bool) -> bool {
        self.foldable() && (!searching || self == Self::Settled)
    }
}

pub(in crate::sidebar) struct Task {
    pub group: Option<u64>,
    pub members: Vec<ChatId>,
    pub status: Status,
    pub target: ChatId,
    pub busy: bool,
    pub current: bool,
    pub updated: i64,
    pub lane: Lane,
    pub rank: i64,
    pub item: Item,
    pub has_draft: bool,
}

impl Task {
    pub fn allows(&self, next: Disposition) -> bool {
        match next {
            Disposition::Open => true,
            Disposition::Later(_) => !self.has_draft && self.status < Status::Error,
            Disposition::Settled(_) => !self.has_draft && !self.busy && self.status < Status::Input,
        }
    }

    fn summarize(&mut self, s: &State, agents: &HashMap<ChatId, Vec<ChatId>>, query: &str) -> bool {
        let filter = s.nav.tasks.project.as_deref();
        let title_match = !query.is_empty()
            && self
                .group
                .is_some_and(|group| s.prefs.tasks.groups[&group].to_lowercase().contains(query));
        let mut matched = false;
        for &member in &self.members {
            let children = agents.get(&member).into_iter().flatten().copied();
            for id in std::iter::once(member).chain(children) {
                let chat = &s.sessions[id];
                let status = Status::of(chat);
                self.busy |= chat.busy() || matches!(status, Status::Running | Status::Compacting);
                self.current |= !s.stress && s.sessions.active == id;
                self.updated = self.updated.max(chat.meta.updated);
                let priority = (aggregate_status(status), chat.meta.updated);
                if id == self.target
                    || priority
                        > (
                            aggregate_status(self.status),
                            s.sessions[self.target].meta.updated,
                        )
                {
                    self.status = status;
                    self.target = id;
                }
                if !matched
                    && filter.is_none_or(|p| chat.workspace.project_id.as_deref() == Some(p))
                {
                    matched = query.is_empty()
                        || title_match
                        || listing::matches(chat, query, &project_name(s, id))
                        || chat.workspace.branch.to_lowercase().contains(query)
                        || chat.meta.thread.is_none()
                            && chat.input.draft.summary().to_lowercase().contains(query);
                }
            }
        }
        self.lane = self.classify();
        self.rank = if self.has_draft {
            i64::MAX
        } else {
            self.item
                .order
                .unwrap_or_else(|| self.updated.saturating_mul(1_000_000))
        };
        matched
    }

    fn classify(&self) -> Lane {
        match self.item.disposition {
            Disposition::Later(_) => Lane::Later,
            Disposition::Settled(_) => Lane::Settled,
            Disposition::Open if self.item.pinned => Lane::Pinned,
            Disposition::Open
                if matches!(self.status, Status::Running | Status::Compacting)
                    && !self.item.reminded
                    && !self.has_draft =>
            {
                Lane::Working
            }
            Disposition::Open => Lane::Inbox,
        }
    }
}

pub(super) struct ChatRow {
    pub id: ChatId,
    pub key: String,
    pub depth: u8,
    pub height: f32,
}

pub(super) enum Row {
    Heading(Lane, usize),
    Group(String),
    Chat(ChatRow),
    More,
    Empty,
}

impl Row {
    fn chat(s: &State, id: ChatId, key: &str, depth: u8) -> Self {
        let height = if s.sessions[id].workspace.branch.is_empty() {
            60.
        } else {
            80.
        };
        Self::Chat(ChatRow {
            id,
            key: key.to_owned(),
            depth,
            height,
        })
    }

    pub fn height(&self) -> f32 {
        match self {
            Self::Heading(..) | Self::More => 35.,
            Self::Group(_) => 40.,
            Self::Chat(row) => row.height,
            Self::Empty => 54.,
        }
    }

    pub fn key(&self) -> String {
        match self {
            Self::Heading(lane, _) => format!("task-heading-{lane:?}"),
            Self::Group(key) => format!("task-{key}"),
            Self::Chat(row) => format!("nav-{}", row.id),
            Self::More => "task-more".into(),
            Self::Empty => "task-empty".into(),
        }
    }
}

#[derive(Default)]
pub(in crate::sidebar) struct Layout {
    pub tasks: HashMap<String, Task>,
    pub drafts: HashSet<ChatId>,
    pub agents: HashMap<ChatId, Vec<ChatId>>,
    pub(super) rows: Vec<Row>,
    pub(super) split: usize,
    pub filtered: bool,
    pub shelf_height: f32,
}

pub(in crate::sidebar) fn layout(s: &State) -> Rc<Layout> {
    s.nav
        .tasks
        .cached
        .get_or_init(|| Rc::new(Layout::build(s)))
        .clone()
}

fn aggregate_status(status: Status) -> u8 {
    // A result ready for review takes precedence over a sibling still working.
    match status {
        Status::Approval | Status::Input => 5,
        Status::Error => 4,
        Status::Unread => 3,
        Status::Running | Status::Compacting => 2,
        _ => 1,
    }
}

impl Layout {
    fn build(s: &State) -> Self {
        let mut layout = Self::default();
        layout.collect_members(s);
        let query = s.nav.query.text.trim().to_lowercase();
        layout.filtered = !query.is_empty() || s.nav.tasks.project.is_some();
        let mut lanes: HashMap<Lane, Vec<String>> = HashMap::new();
        for (key, task) in &mut layout.tasks {
            if task.summarize(s, &layout.agents, &query) {
                lanes.entry(task.lane).or_default().push(key.clone());
            }
        }
        for lane in [
            Lane::Pinned,
            Lane::Inbox,
            Lane::Working,
            Lane::Later,
            Lane::Settled,
        ] {
            if lane == Lane::Working && query.is_empty() {
                layout.end_inbox(s);
            }
            let keys = lanes.remove(&lane).unwrap_or_default();
            if !keys.is_empty() || lane.foldable() && query.is_empty() {
                layout.append_lane(s, lane, keys, !query.is_empty());
            }
        }
        if !query.is_empty() {
            layout.end_inbox(s);
        }
        layout.shelf_height = layout.rows[layout.split..].iter().map(Row::height).sum();
        layout
    }

    fn end_inbox(&mut self, s: &State) {
        if self.rows.is_empty() && !s.sessions.loading {
            self.rows.push(Row::Empty);
        }
        if s.sessions.cursor.is_some() || s.sessions.loading {
            self.rows.push(Row::More);
        }
        self.split = self.rows.len();
    }

    pub(in crate::sidebar) fn visible_chats(&self) -> impl Iterator<Item = ChatId> + '_ {
        self.rows.iter().filter_map(|row| match row {
            Row::Chat(chat) => Some(chat.id),
            _ => None,
        })
    }

    fn collect_members(&mut self, s: &State) {
        let mut roots = HashMap::new();
        for (id, chat) in s.sessions.indexed() {
            if chat.meta.archived || chat.meta.deleted || s.nav.deleting(id) {
                continue;
            }
            let parent = activity::root(s, id, &mut roots);
            if parent != id {
                self.agents.entry(parent).or_default().push(id);
                continue;
            }
            if chat.meta.subagent && !chat.waiting() && id != s.sessions.active {
                continue;
            }
            let scope = chat.scope();
            let prefs = &s.prefs.tasks;
            let group = prefs.group(&scope);
            if chat.meta.thread.is_none() {
                if s.has_draft(chat) {
                    self.drafts.insert(id);
                } else if group.is_none() && !chat.busy() {
                    continue;
                }
            }
            let key = prefs.key(scope);
            let item = prefs.item(&key);
            let task = self.tasks.entry(key).or_insert_with(|| Task {
                group,
                item,
                members: Vec::new(),
                status: Status::Idle,
                target: id,
                busy: false,
                current: false,
                updated: 0,
                lane: Lane::Inbox,
                rank: 0,
                has_draft: false,
            });
            task.members.push(id);
            task.has_draft |= chat.meta.thread.is_none();
        }
    }

    fn append_lane(&mut self, s: &State, lane: Lane, mut keys: Vec<String>, searching: bool) {
        let order = |key: &String| {
            let task = &self.tasks[key];
            match task.item.disposition {
                Disposition::Later(due) => due.unwrap_or(i64::MAX),
                _ => task.rank.saturating_neg(),
            }
        };
        keys.sort_unstable_by(|a, b| (order(a), a).cmp(&(order(b), b)));
        if lane.foldable() {
            self.rows.push(Row::Heading(lane, keys.len()));
        }
        let closed = lane.can_collapse(searching) && !s.prefs.tasks.expanded.contains(&lane);
        if closed && lane == Lane::Settled {
            return;
        }
        for key in keys {
            let task = &self.tasks[&key];
            if closed && !task.current {
                continue;
            }
            let mut collapsed = closed;
            if let Some(group) = task.group {
                self.rows.push(Row::Group(key.clone()));
                collapsed |= s.prefs.tasks.collapsed.contains(&group) && !searching;
            }
            let depth = u8::from(task.group.is_some());
            for &member in &task.members {
                let children = self.agents.get(&member);
                let active_child = children.is_some_and(|ids| ids.contains(&s.sessions.active));
                if collapsed && s.sessions.active != member && !active_child {
                    continue;
                }
                self.rows.push(Row::chat(s, member, &key, depth));
                if let Some(ids) = children {
                    let expanded = s.nav.tasks.agents.contains(&member) || searching;
                    for &id in ids {
                        if expanded || id == s.sessions.active || s.nav.rename == Some(id) {
                            self.rows.push(Row::chat(s, id, &key, depth + 1));
                        }
                    }
                }
            }
        }
    }
}

pub(in crate::sidebar) fn reveal(s: &mut State, id: ChatId, tx: &mut rune::Tx) {
    s.nav.tasks.project = None;
    let key = super::key_for(s, id);
    if let Some(task) = layout(s).tasks.get(&key) {
        if task.lane.foldable() {
            s.prefs.tasks.expanded.insert(task.lane);
        }
        if let Some(group) = task.group {
            s.prefs.tasks.collapsed.remove(&group);
        }
    }
    super::changed(s);
    let entries = layout(s);
    let Some(index) = entries
        .rows
        .iter()
        .position(|row| matches!(row, Row::Chat(chat) if chat.id == id))
    else {
        s.nav.rename = None;
        s.toast("该会话已移出列表");
        return;
    };
    let (pane, start) = if index < entries.split {
        ("history", 0)
    } else {
        ("task-shelves", entries.split)
    };
    let y: f32 = entries.rows[start..index].iter().map(Row::height).sum();
    tx.scroll_to_instant(pane, 0., (y - 60.).max(0.));
    tx.focus("nav-rename", false);
}
