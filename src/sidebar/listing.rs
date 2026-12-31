use super::{Group, ROW, Sort, catalog};
use crate::ChatId;
use crate::{State, chat::Chat};

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    rc::Rc,
};

#[derive(Debug)]
pub(super) enum Entry {
    Heading(&'static str),
    Group(Group, String, usize, Option<ChatId>),
    Chat(ChatId, usize, usize, bool, f32),
    More,
}
impl Entry {
    pub(super) fn height(&self) -> f32 {
        match self {
            Self::Heading(_) => 31.,
            Self::Group(..) => 41.,
            Self::Chat(_, _, _, _, h) => *h,
            Self::More => 34.,
        }
    }
    pub(super) fn key(&self) -> String {
        match self {
            Self::Chat(id, ..) => format!("nav-{id}"),
            Self::Heading(name) => format!("nav-heading-{name}"),
            Self::Group(group, ..) => format!("nav-{group:?}"),
            Self::More => "nav-more".into(),
        }
    }
}
struct Bucket<'a> {
    group: Group,
    name: &'a str,
    recent: i64,
    chats: Vec<ChatId>,
    draft: Option<ChatId>,
}
pub(super) fn is_active(c: &Chat) -> bool {
    c.busy()
        || c.waiting()
        || c.turn_state.compacting
        || c.meta.unread
        || c.turn_state.failed
        || matches!(c.meta.status.as_str(), "active" | "systemError")
}
fn contains_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        return n.len() <= h.len()
            && h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    haystack.to_lowercase().contains(needle_lower)
}

fn matches(c: &Chat, query: &str, group: &str) -> bool {
    query.is_empty()
        || contains_ignore_case(&c.meta.name, query)
        || contains_ignore_case(&c.meta.nickname, query)
        || contains_ignore_case(&c.meta.agent_role, query)
        || contains_ignore_case(&c.meta.preview, query)
        || contains_ignore_case(group, query)
        || contains_ignore_case(&c.workspace.project.to_string_lossy(), query)
}
pub(super) fn expanded(s: &State, id: ChatId) -> bool {
    if s.nav.activity || !s.nav.query.text.trim().is_empty() {
        !s.nav.filter_collapsed.contains(&id)
    } else {
        s.nav.expanded.contains(&id)
    }
}
fn append(
    rows: &mut Vec<Entry>,
    s: &State,
    children: &HashMap<ChatId, Vec<ChatId>>,
    ids: &[ChatId],
    depth: usize,
) {
    let base = depth;
    let mut stack: Vec<_> = ids.iter().rev().map(|id| (*id, depth)).collect();
    while let Some((id, depth)) = stack.pop() {
        rows.push(Entry::Chat(
            id,
            depth,
            base,
            children.contains_key(&id),
            ROW,
        ));
        if expanded(s, id)
            && let Some(sub) = children.get(&id)
        {
            stack.extend(sub.iter().rev().map(|id| (*id, depth + 1)));
        }
    }
}
fn add_bucket(
    s: &State,
    rows: &mut Vec<Entry>,
    children: &HashMap<ChatId, Vec<ChatId>>,
    mut bucket: Bucket,
    filtered: bool,
) {
    if filtered && bucket.chats.is_empty() {
        return;
    }
    let group = bucket.group;
    let progress = if filtered {
        1.
    } else if let Some(fold) = s.nav.folds.get(&group) {
        fold.progress
    } else if s.nav.closed.contains(&group) {
        0.
    } else {
        1.
    };
    let section = matches!(group, Group::Section(_));
    rows.push(Entry::Group(
        group,
        bucket.name.to_owned(),
        bucket.chats.len(),
        bucket.draft,
    ));
    if progress == 0. {
        return;
    }
    if section {
        let positions = &s.nav.catalog.positions;
        bucket.chats.sort_by_key(|&id| {
            s.sessions[id]
                .meta
                .thread
                .as_ref()
                .and_then(|key| positions.get(key))
                .copied()
                .unwrap_or(usize::MAX)
        });
    }
    let start = rows.len();
    append(rows, s, children, &bucket.chats, 1);
    let visible = (rows.len() - start) as f32 * progress;
    rows.truncate(start + visible.ceil() as usize);
    if visible.fract() > 0.
        && let Some(Entry::Chat(_, _, _, _, height)) = rows.last_mut()
    {
        *height = visible.fract() * ROW;
    }
}

pub(super) struct Listing {
    entries: Rc<Vec<Entry>>,
    pub drafts: HashSet<ChatId>,
    pub loose_draft: bool,
}
pub(super) fn listing(s: &State) -> &Listing {
    s.nav.rows.get_or_init(|| build(s))
}
pub(super) fn entries(s: &State) -> &Rc<Vec<Entry>> {
    &listing(s).entries
}
struct Groups<'a> {
    sections: Vec<Bucket<'a>>,
    projects: Vec<Bucket<'a>>,
    by_project: HashMap<&'a str, usize>,
    by_section: HashMap<&'a str, usize>,
}
impl<'a> Groups<'a> {
    fn new(s: &'a State) -> Self {
        let catalog = &s.nav.catalog;
        let sections: Vec<_> = catalog
            .sections
            .iter()
            .map(|sec| Bucket {
                group: Group::Section(sec.id.clone()),
                name: if sec.id == catalog::PINNED {
                    "置顶"
                } else {
                    &sec.name
                },
                recent: 0,
                chats: vec![],
                draft: None,
            })
            .collect();
        let projects: Vec<_> = catalog
            .projects
            .iter()
            .map(|project| Bucket {
                group: Group::Project(project.id.clone()),
                name: &project.name,
                recent: project.recency_at.unwrap_or_default(),
                chats: vec![],
                draft: None,
            })
            .collect();
        let by_section: HashMap<_, _> = catalog
            .sections
            .iter()
            .enumerate()
            .map(|(i, sec)| (sec.id.as_str(), i))
            .collect();
        let by_project: HashMap<_, _> = catalog
            .projects
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.as_str(), i))
            .collect();

        Self {
            sections,
            projects,
            by_project,
            by_section,
        }
    }
    fn visible(&self, s: &State, query: &str) -> Vec<bool> {
        let nav = &s.nav;
        let Self {
            sections,
            projects,
            by_section,
            by_project,
        } = self;
        // Include each matching path once, even if only a grandchild matched.
        let mut visible = vec![false; s.sessions.len()];
        for (id, c) in s.sessions.indexed() {
            if c.meta.deleted
                || nav.archived != c.meta.archived
                || (nav.activity && !is_active(c) && nav.activity_keep != Some(id))
            {
                continue;
            }
            let group = c
                .workspace
                .project_id
                .as_deref()
                .and_then(|k| by_project.get(k))
                .map_or("", |&i| projects[i].name);
            let section = c.workspace.section["id"]
                .as_str()
                .and_then(|k| by_section.get(k));
            if !matches(c, query, group)
                && !section.is_some_and(|&i| contains_ignore_case(sections[i].name, query))
            {
                continue;
            }
            let mut node = id;
            while !visible[node.0] {
                visible[node.0] = true;
                let Some(&parent) = s.sessions[node]
                    .meta
                    .parent
                    .as_ref()
                    .and_then(|t| s.sessions.threads.get(t))
                else {
                    break;
                };
                node = parent;
            }
        }

        visible
    }
    fn append(
        mut self,
        s: &State,
        rows: &mut Vec<Entry>,
        children: &HashMap<ChatId, Vec<ChatId>>,
        filtered: bool,
    ) {
        let nav = &s.nav;
        let Self {
            ref mut sections,
            ref mut projects,
            ..
        } = self;
        for buckets in [&mut *sections, &mut *projects] {
            match nav.sort {
                Sort::Position => (),
                Sort::Name => buckets.sort_by_cached_key(|b| b.name.to_lowercase()),
                Sort::Recent => buckets.sort_by_key(|b| Reverse(b.recent)),
            }
        }
        if let Some(index) = sections
            .iter()
            .position(|bucket| matches!(&bucket.group, Group::Section(id) if id == catalog::PINNED))
        {
            sections[..=index].rotate_right(1);
        }

        for bucket in self.sections.into_iter().chain(self.projects) {
            add_bucket(s, rows, children, bucket, filtered);
        }
    }
}

fn build(s: &State) -> Listing {
    let nav = &s.nav;
    let query = nav.query.text.trim().to_lowercase();
    let filtered = nav.activity || !query.is_empty();
    let mut groups = Groups::new(s);
    let visible = filtered.then(|| groups.visible(s, &query));
    let Groups {
        sections,
        projects,
        by_section,
        by_project,
    } = &mut groups;
    let mut children: HashMap<ChatId, Vec<ChatId>> = HashMap::new();
    let mut loose = vec![];
    let mut pinned = vec![];
    let local_pins = !catalog::server_pins(s);
    let mut drafts = HashSet::new();
    let mut loose_draft = false;
    for (id, c) in s.sessions.indexed() {
        if c.meta.thread.is_none() && s.has_draft(c) {
            drafts.insert(id);
            loose_draft |= c.workspace.loose;
        }
        if c.meta.deleted
            || nav.archived != c.meta.archived
            || visible.as_ref().is_some_and(|visible| !visible[id.0])
        {
            continue;
        }
        let project = c
            .workspace
            .project_id
            .as_deref()
            .and_then(|p| by_project.get(p))
            .copied();
        let section = c.workspace.section["id"]
            .as_str()
            .and_then(|p| by_section.get(p))
            .copied();
        if c.meta.thread.is_none() && !c.busy() {
            if !drafts.contains(&id) || c.workspace.loose {
                continue;
            }
            if let Some(index) = project
                && !filtered
                && projects[index].draft.is_none()
            {
                projects[index].draft = Some(id);
                continue;
            }
        }
        if c.meta.subagent || c.meta.parent.is_some() {
            if let Some(&parent) = c
                .meta
                .parent
                .as_ref()
                .and_then(|thread| s.sessions.threads.get(thread))
                && parent != id
            {
                children.entry(parent).or_default().push(id);
            }
            continue;
        }
        if nav.archived {
            loose.push(id);
            continue;
        }
        if let Some(index) = project {
            projects[index].recent = projects[index].recent.max(c.meta.updated);
        }
        if let Some(index) = section {
            sections[index].recent = sections[index].recent.max(c.meta.updated);
        }
        if local_pins
            && c.meta
                .thread
                .as_ref()
                .is_some_and(|thread| s.prefs.pinned.contains(thread))
        {
            pinned.push(id);
        } else if let Some(index) = section {
            sections[index].chats.push(id);
        } else if let Some(index) = project {
            projects[index].chats.push(id);
        } else {
            loose.push(id);
        }
    }
    for ids in children
        .values_mut()
        .chain([&mut loose, &mut pinned])
        .chain(projects.iter_mut().map(|bucket| &mut bucket.chats))
    {
        ids.sort_by_key(|&id| Reverse(s.sessions[id].meta.updated));
    }
    let mut rows = vec![];
    if !pinned.is_empty() {
        rows.push(Entry::Heading("置顶"));
        append(&mut rows, s, &children, &pinned, 0);
    }
    if !nav.archived {
        groups.append(s, &mut rows, &children, filtered);
    }
    if !loose.is_empty() {
        if !nav.archived {
            rows.push(Entry::Heading("未归属对话"));
        }
        append(&mut rows, s, &children, &loose, 0);
    }
    append_footer(s, &mut rows, filtered);
    Listing {
        entries: Rc::new(rows),
        drafts,
        loose_draft,
    }
}
fn append_footer(s: &State, rows: &mut Vec<Entry>, filtered: bool) {
    let nav = &s.nav;
    let more = if nav.archived {
        nav.sessions.loading || nav.sessions.retry || nav.sessions.cursor.is_some()
    } else {
        s.sessions.cursor.is_some()
    };
    if more {
        rows.push(Entry::More);
    } else if rows.is_empty() {
        rows.push(Entry::Heading(if nav.activity {
            "暂无活动或未读对话"
        } else if filtered {
            "没有匹配的对话"
        } else if nav.archived {
            "暂无已归档对话"
        } else {
            "暂无对话"
        }));
    }
}
pub(super) fn neighbor(s: &State, id: ChatId) -> Option<ChatId> {
    let mut previous = None;
    let mut found = false;
    for entry in entries(s).iter() {
        if let Entry::Chat(other, ..) = *entry {
            if found {
                return Some(other);
            }
            if other == id {
                found = true;
            } else {
                previous = Some(other);
            }
        }
    }
    previous.or_else(|| {
        s.sessions
            .indexed()
            .filter(|(i, c)| {
                *i != id && !c.meta.deleted && !c.meta.archived && c.meta.thread.is_some()
            })
            .max_by_key(|(_, c)| c.meta.updated)
            .map(|(i, _)| i)
    })
}
