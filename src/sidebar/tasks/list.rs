use super::{Disposition, Item, Status};
use crate::sidebar::{activity, listing, project_name};
use crate::{ChatId, State, drafts::Pending};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, rc::Rc};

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
}

pub(in crate::sidebar) struct Task {
    pub group: Option<u64>,
    pub members: Vec<ChatId>,
    pub status: Status,
    pub target: Option<ChatId>,
    pub busy: bool,
    pub current: bool,
    pub updated: i64,
    pub lane: Lane,
    pub rank: i64,
    pub item: Item,
    pub has_local: bool,
    pub pending: Pending,
}

impl Task {
    fn new(group: Option<u64>, updated: i64) -> Self {
        Self {
            group,
            item: Item::default(),
            members: Vec::new(),
            status: Status::Idle,
            target: None,
            busy: false,
            current: false,
            updated,
            lane: Lane::Inbox,
            rank: 0,
            has_local: false,
            pending: Pending::default(),
        }
    }

    pub fn project<'a>(&self, s: &'a State) -> Option<&'a str> {
        let id = s.prefs.tasks.task_project(self.group?)?;
        Some(&s.nav.catalog.project(id)?.name)
    }

    fn idle_thread(&self) -> bool {
        self.group.is_none()
            && !self.has_local
            && !self.busy
            && self.status < Status::Error
            && self.pending.empty()
    }

    pub fn allows(&self, next: Disposition) -> bool {
        match next {
            Disposition::Open => true,
            Disposition::Later(_) => self.status < Status::Error,
            Disposition::Settled(_) => !self.busy && self.status < Status::Input,
        }
    }

    fn summarize(
        &mut self,
        s: &State,
        key: &str,
        agents: &HashMap<ChatId, Vec<ChatId>>,
        pending: &HashMap<ChatId, Pending>,
        query: &str,
    ) -> bool {
        let filter = s.nav.tasks.project.as_deref();
        let title_match = self.group.is_some_and(|group| {
            query.is_empty()
                || crate::palette::matches_query(
                    &s.prefs.tasks.groups[&group],
                    self.project(s).unwrap_or_default(),
                    &s.prefs.tasks.task_text(group),
                    query,
                )
        });
        let owner_matches = filter
            .is_none_or(|p| self.group.and_then(|id| s.prefs.tasks.task_project(id)) == Some(p));
        let mut matched = owner_matches && title_match;
        for &member in &self.members {
            let children = agents.get(&member).into_iter().flatten().copied();
            for id in std::iter::once(member).chain(children) {
                let chat = &s.sessions[id];
                if let Some(value) = pending.get(&id) {
                    self.pending += *value;
                }
                let status = Status::of(chat);
                self.busy |= chat.busy() || matches!(status, Status::Running | Status::Compacting);
                self.current |= !s.stress && s.sessions.active == id;
                self.updated = self.updated.max(chat.meta.updated);
                let priority = (aggregate_status(status), chat.meta.updated);
                if self.target.is_none_or(|target| {
                    priority
                        > (
                            aggregate_status(self.status),
                            s.sessions[target].meta.updated,
                        )
                }) {
                    self.status = status;
                    self.target = Some(id);
                }
                if !matched && (owner_matches || chat.workspace.project_id.as_deref() == filter) {
                    matched = query.is_empty()
                        || title_match
                        || listing::matches(chat, query, &project_name(s, id))
                        || chat.workspace.branch.to_lowercase().contains(query)
                        || chat.meta.thread.is_none()
                            && s.local_title(id).to_lowercase().contains(query);
                }
            }
        }
        // A child agent's activity and pending messages belong to the same task.
        self.item = if self.idle_thread() {
            s.prefs.tasks.item_at(key, self.updated)
        } else {
            s.prefs.tasks.item(key)
        };
        self.lane = self.classify();
        self.rank = if self.has_local && self.item.disposition == Disposition::Open {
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
                    && !self.item.reminded =>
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
    Heading(Lane, usize, Pending),
    Group(String, Pending),
    Chat(ChatRow),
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
            Self::Heading(..) => 35.,
            Self::Group(_, pending) => {
                if pending.empty() {
                    58.
                } else {
                    78.
                }
            }
            Self::Chat(row) => row.height,
            Self::Empty => 54.,
        }
    }

    pub fn key(&self) -> String {
        match self {
            Self::Heading(lane, ..) => format!("task-heading-{lane:?}"),
            Self::Group(key, _) => format!("task-{key}"),
            Self::Chat(row) => format!("nav-{}", row.id),
            Self::Empty => "task-empty".into(),
        }
    }
}

#[derive(Default)]
pub(in crate::sidebar) struct Layout {
    pub tasks: HashMap<String, Task>,
    pub pending: HashMap<ChatId, Pending>,
    pub agents: HashMap<ChatId, Vec<ChatId>>,
    pub(super) rows: Vec<Row>,
    pub(super) group_starts: Vec<usize>,
    pub(super) split: usize,
    pub filtered: bool,
}

pub(in crate::sidebar) fn layout(s: &State) -> Rc<Layout> {
    s.nav
        .tasks
        .cached
        .get_or_init(|| Rc::new(Layout::build(s)))
        .clone()
}

// Search includes folded groups and is independent of the sidebar's project filter.
pub(crate) fn visit_tasks<'a>(
    s: &'a State,
    mut visit: impl FnMut(u64, &'a str, Option<&str>, &[ChatId]),
) {
    if !s.prefs.tasks.enabled {
        return;
    }
    let entries = layout(s);
    let mut groups: Vec<_> = entries
        .tasks
        .values()
        .filter_map(|task| task.group.map(|group| (group, task)))
        .collect();
    groups.sort_unstable_by_key(|(id, task)| (std::cmp::Reverse(task.updated), *id));
    for (group, task) in groups {
        visit(
            group,
            &s.prefs.tasks.groups[&group],
            task.project(s),
            &task.members,
        );
    }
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
            if task.summarize(s, key, &layout.agents, &layout.pending, &query) {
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
            if !keys.is_empty() || lane == Lane::Settled && query.is_empty() {
                layout.append_lane(s, lane, keys, !query.is_empty());
            }
        }
        if !query.is_empty() {
            layout.end_inbox(s);
        }
        s.nav.tasks.cursor.relocate(&layout);
        layout
    }

    fn end_inbox(&mut self, s: &State) {
        // Keep the inbox height stable while paging through an expanded section.
        if self.rows.is_empty() && (!s.sessions.loading || s.sessions.cursor.is_some()) {
            self.rows.push(Row::Empty);
        }
        self.split = self.rows.len();
    }

    pub(in crate::sidebar) fn visible_chats(&self) -> impl Iterator<Item = ChatId> + '_ {
        self.rows.iter().filter_map(|row| match row {
            Row::Chat(chat) => Some(chat.id),
            _ => None,
        })
    }

    pub(super) fn idle_threads(&self) -> impl Iterator<Item = &String> {
        // Rows already reflect the current project and search query.
        self.rows.iter().filter_map(|row| {
            let Row::Chat(chat) = row else { return None };
            let task = &self.tasks[&chat.key];
            (chat.depth == 0
                && task.lane == Lane::Inbox
                && !task.item.reminded
                && task.idle_thread())
            .then_some(&chat.key)
        })
    }

    fn collect_members(&mut self, s: &State) {
        for &group in s.prefs.tasks.groups.keys() {
            self.tasks.insert(
                super::group_key(group),
                Task::new(Some(group), s.prefs.tasks.briefs[&group].updated),
            );
        }
        let mut roots = HashMap::new();
        for (id, chat) in s.sessions.indexed() {
            if chat.meta.archived || chat.meta.deleted || s.nav.deleting(id) {
                continue;
            }
            let parent = activity::root(s, id, &mut roots);
            let pending = s.pending_content(chat);
            if !pending.empty() {
                self.pending.insert(id, pending);
            }
            if parent != id {
                self.agents.entry(parent).or_default().push(id);
                continue;
            }
            if chat.meta.subagent && !chat.waiting() && id != s.sessions.active && pending.empty() {
                continue;
            }
            let scope = chat.scope();
            let prefs = &s.prefs.tasks;
            let group = prefs.group(&scope);
            if chat.meta.thread.is_none()
                && pending.empty()
                && group.is_none()
                && !s.local_workspace(id)
                && !chat.busy()
                && !chat.has_optimistic_message()
            {
                continue;
            }
            let key = prefs.key(scope);
            let task = self.tasks.entry(key).or_insert_with(|| Task::new(group, 0));
            task.members.push(id);
            task.has_local |= chat.meta.thread.is_none();
        }
        // A group can be visible while a different page of its members is still loading.
        if let Some(store) = &s.drafts {
            for (thread, pending) in store.pending_threads() {
                if !s.sessions.threads.contains_key(thread)
                    && let Some(group) = s.prefs.tasks.group(&format!("thread:{thread}"))
                    && let Some(task) = self.tasks.get_mut(&super::group_key(group))
                {
                    task.pending += pending;
                }
            }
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
        if searching || lane.foldable() {
            let mut pending = Pending::default();
            for key in &keys {
                pending += self.tasks[key].pending;
            }
            self.rows.push(Row::Heading(lane, keys.len(), pending));
        }
        if searching {
            self.group_starts.push(self.rows.len());
        }
        let closed = !searching && lane.foldable() && !s.prefs.tasks.expanded.contains(&lane);
        if closed && lane == Lane::Settled {
            return;
        }
        keys.sort_unstable_by(|a, b| (order(a), a).cmp(&(order(b), b)));
        for key in keys {
            let task = &self.tasks[&key];
            if closed && !task.current {
                continue;
            }
            let mut collapsed = closed;
            if let Some(group) = task.group {
                collapsed |= s.prefs.tasks.collapsed.contains(&group) && !searching;
                let summary = if collapsed {
                    task.pending
                } else {
                    Pending::default()
                };
                self.rows.push(Row::Group(key.clone(), summary));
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
    let y: f32 = entries.rows[..index].iter().map(Row::height).sum();
    tx.scroll_to_instant("history", 0., (y - 60.).max(0.));
    tx.focus("nav-rename", false);
}
