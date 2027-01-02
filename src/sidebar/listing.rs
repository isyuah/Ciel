use super::{
    Group, ROW, Sort,
    browser::{Browser, Scope},
    catalog,
};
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
    Group(Group, String, usize),
    Chat(ChatId, usize, usize, bool, f32),
    Browse(Scope),
    ProjectPage,
    More,
}
impl Entry {
    pub(super) fn height(&self) -> f32 {
        match self {
            Self::Heading(_) => 31.,
            Self::Group(..) => 41.,
            Self::Chat(_, _, _, _, h) => *h,
            Self::Browse(_) | Self::More | Self::ProjectPage => 34.,
        }
    }
    pub(super) fn key(&self) -> String {
        match self {
            Self::Chat(id, ..) => format!("nav-{id}"),
            Self::Heading(name) => format!("nav-heading-{name}"),
            Self::Group(group, ..) => format!("nav-{group:?}"),
            Self::Browse(scope) => scope.key(),
            Self::More => "nav-more".into(),
            Self::ProjectPage => "browser-more".into(),
        }
    }
}
struct Bucket<'a> {
    group: Group,
    name: &'a str,
    recent: i64,
    total: usize,
    chats: Vec<ChatId>,
}
fn contains_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        return n.len() <= h.len() && h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    haystack.to_lowercase().contains(needle_lower)
}

pub(super) fn matches(c: &Chat, query: &str, group: &str) -> bool {
    query.is_empty()
        || crate::palette::matches_query(&c.title(), group, &c.meta.preview, query)
        || contains_ignore_case(&c.meta.nickname, query)
        || contains_ignore_case(&c.meta.agent_role, query)
        || contains_ignore_case(&c.workspace.project.to_string_lossy(), query)
}
pub(super) fn expanded(s: &State, id: ChatId) -> bool {
    if s.nav.filtering() {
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
            if super::detailed(s, depth > base) {
                super::DETAILED_ROW
            } else {
                ROW
            },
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
    query: &str,
) {
    let filtered = !query.is_empty();
    if filtered && bucket.total == 0 && !contains_ignore_case(bucket.name, query) {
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
    let scope = Scope::Group(group.clone());
    rows.push(Entry::Group(group, bucket.name.to_owned(), bucket.total));
    if s.prefs.project_flyout || progress == 0. {
        return;
    }
    if section {
        bucket.chats.sort_by_key(|&id| section_position(s, id));
    } else {
        let key = |&id: &ChatId| {
            (
                s.sessions[id].meta.thread.is_some(),
                Reverse(s.sessions[id].meta.updated),
                id,
            )
        };
        if bucket.chats.len() > 5 {
            bucket.chats.select_nth_unstable_by_key(5, key);
            bucket.chats.truncate(5);
        }
        bucket.chats.sort_by_key(key);
        super::drag::sort(s, &mut bucket.chats);
    }
    let start = rows.len();
    append(rows, s, children, &bucket.chats, 1);
    if !section
        && progress == 1.
        && (bucket.total > bucket.chats.len() || s.sessions.cursor.is_some())
    {
        rows.push(Entry::Browse(scope));
    }
    let visible = (rows.len() - start) as f32 * progress;
    rows.truncate(start + visible.ceil() as usize);
    if visible.fract() > 0.
        && let Some(Entry::Chat(_, _, _, _, height)) = rows.last_mut()
    {
        *height *= visible.fract();
    }
}

pub(super) struct Listing {
    pub(super) entries: Rc<Vec<Entry>>,
    pub drafts: HashSet<ChatId>,
    pub(super) groups: std::cell::OnceCell<HashMap<ChatId, usize>>,
}
pub(super) fn listing(s: &State) -> &Listing {
    if let Some(browser) = s.nav.docked() {
        return browser.listing(s);
    }
    s.nav.rows.get_or_init(|| build(s, None))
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
                total: 0,
                chats: vec![],
            })
            .collect();
        let projects: Vec<_> = catalog
            .projects
            .iter()
            .map(|project| Bucket {
                group: Group::Project(project.id.clone()),
                name: &project.name,
                recent: project.recency_at.unwrap_or_default(),
                total: 0,
                chats: vec![],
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
            if c.meta.deleted || nav.archived != c.meta.archived {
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
                && !(c.meta.thread.is_none() && contains_ignore_case(&s.local_title(id), query))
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
        query: &str,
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
            add_bucket(s, rows, children, bucket, query);
        }
    }
}

pub(super) fn build(s: &State, browser: Option<&Browser>) -> Listing {
    let scope = browser.map(|b| &b.scope);
    let nav = &s.nav;
    let query = browser
        .map_or(&nav.query, |b| &b.query)
        .text
        .trim()
        .to_lowercase();
    let filtered = !query.is_empty();
    let directory = scope.is_none() && s.prefs.project_view && !nav.archived;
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
    let server_pins = by_section.contains_key(catalog::PINNED);
    let mut drafts = HashSet::new();
    for (id, c) in s.sessions.indexed() {
        if c.meta.thread.is_none() && s.has_draft(c) {
            drafts.insert(id);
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
        if c.meta.thread.is_none() && !c.busy() && !s.has_local_session(id) {
            continue;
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
        let is_pinned = catalog::pinned_with_source(s, id, server_pins);
        if let Some(scope) = scope
            && !scope.contains(c, section.is_some(), is_pinned)
        {
            continue;
        }
        if !directory {
            if is_pinned && !matches!(scope, Some(Scope::Group(Group::Section(_)) | Scope::Pinned))
            {
                pinned.push(id);
            } else {
                loose.push(id);
            }
            continue;
        }
        if let Some(index) = project {
            projects[index].total += 1;
            projects[index].recent = projects[index].recent.max(c.meta.updated);
        }
        if !server_pins && is_pinned {
            pinned.push(id);
        } else if let Some(index) = section {
            sections[index].total += 1;
            sections[index].recent = sections[index].recent.max(c.meta.updated);
            if !s.prefs.project_flyout {
                sections[index].chats.push(id);
            }
        } else if let Some(index) = project {
            if !s.prefs.project_flyout {
                projects[index].chats.push(id);
            }
        } else {
            loose.push(id);
        }
    }
    for ids in children.values_mut() {
        ids.sort_by_key(|&id| Reverse(s.sessions[id].meta.updated));
    }
    let mut rows = vec![];
    if !pinned.is_empty() {
        if directory && s.prefs.project_flyout {
            rows.push(Entry::Browse(Scope::Pinned));
        } else {
            pinned.sort_by_key(|&id| section_position(s, id));
            if !server_pins {
                super::drag::sort(s, &mut pinned);
            }
            rows.push(Entry::Heading("置顶"));
            append(&mut rows, s, &children, &pinned, 0);
        }
    }
    if directory {
        groups.append(s, &mut rows, &children, &query);
        if !loose.is_empty() {
            if s.prefs.project_flyout {
                rows.push(Entry::Browse(Scope::Loose));
            } else {
                loose.sort_by_key(|&id| Reverse(s.sessions[id].meta.updated));
                super::drag::sort(s, &mut loose);
                rows.push(Entry::Heading("未归属对话"));
                append(&mut rows, s, &children, &loose, 0);
            }
        }
    } else if matches!(scope, Some(Scope::Group(Group::Section(_)) | Scope::Pinned)) {
        loose.sort_by_key(|&id| section_position(s, id));
        append(&mut rows, s, &children, &loose, 0);
    } else {
        let by_visit = scope.is_none() && !nav.archived && s.prefs.recent_by_visit;
        timeline(s, &mut rows, &children, &mut loose, by_visit);
    }
    append_footer(s, &mut rows, filtered, browser);
    Listing {
        entries: Rc::new(rows),
        groups: Default::default(),
        drafts,
    }
}
fn section_position(s: &State, id: ChatId) -> (usize, Reverse<i64>) {
    let c = &s.sessions[id];
    let position = c
        .meta
        .thread
        .as_ref()
        .and_then(|t| s.nav.catalog.positions.get(t))
        .copied();
    (position.unwrap_or(usize::MAX), Reverse(c.meta.updated))
}

fn timeline(
    s: &State,
    rows: &mut Vec<Entry>,
    children: &HashMap<ChatId, Vec<ChatId>>,
    ids: &mut [ChatId],
    by_visit: bool,
) {
    let visit = |id| {
        if by_visit {
            s.nav
                .held_visits
                .get(&id)
                .copied()
                .unwrap_or_else(|| s.visit_order(id))
        } else {
            None
        }
    };
    if by_visit {
        // Explicit visits outrank background updates within each date group.
        ids.sort_by_cached_key(|&id| Reverse((visit(id), s.sessions[id].meta.updated)));
    } else {
        ids.sort_by_key(|&id| Reverse(s.sessions[id].meta.updated));
    }
    let today = crate::ui::today();
    let mut drafts = Vec::new();
    let mut buckets = ["今天", "昨天", "过去七天", "更早"].map(|name| (name, Vec::new()));
    for &id in ids.iter() {
        if s.sessions[id].meta.thread.is_none() {
            drafts.push(id);
            continue;
        }
        let time = visit(id).map_or(s.sessions[id].meta.updated, |stamp| {
            stamp.div_euclid(1_000_000)
        });
        let days = chrono::DateTime::from_timestamp(time, 0).map(|dt| {
            let date = dt.with_timezone(&chrono::Local).date_naive();
            today.signed_duration_since(date).num_days()
        });
        let index = match days {
            Some(..=0) => 0,
            Some(1) => 1,
            Some(2..=6) => 2,
            _ => 3,
        };
        buckets[index].1.push(id);
    }
    if !drafts.is_empty() {
        rows.push(Entry::Heading("未发送"));
        append(rows, s, children, &drafts, 0);
    }
    for (name, mut group) in buckets {
        if !s.nav.archived {
            super::drag::sort(s, &mut group);
        }
        if !group.is_empty() {
            rows.push(Entry::Heading(name));
            append(rows, s, children, &group, 0);
        }
    }
}

fn append_footer(s: &State, rows: &mut Vec<Entry>, filtered: bool, browser: Option<&Browser>) {
    let nav = &s.nav;
    let more = if nav.archived {
        nav.sessions.loading || nav.sessions.retry || nav.sessions.cursor.is_some()
    } else {
        s.sessions.more_threads()
    };
    if browser.is_some_and(|b| b.pages.more()) {
        rows.push(Entry::ProjectPage);
    } else if more && browser.is_none() {
        rows.push(Entry::More);
    } else if rows.is_empty() {
        rows.push(Entry::Heading(if filtered {
            "没有匹配的对话"
        } else if nav.archived {
            "暂无已归档对话"
        } else {
            "暂无对话"
        }));
    }
}
pub(super) fn neighbor(s: &State, id: ChatId) -> Option<ChatId> {
    let nearby = if s.prefs.tasks.enabled && !s.nav.archived {
        adjacent(super::tasks::layout(s).visible_chats(), id)
    } else {
        adjacent(
            entries(s).iter().filter_map(|entry| match entry {
                Entry::Chat(other, ..) => Some(*other),
                _ => None,
            }),
            id,
        )
    };
    nearby.or_else(|| {
        s.sessions
            .indexed()
            .filter(|(i, c)| {
                *i != id && !c.meta.deleted && !c.meta.archived && c.meta.thread.is_some()
            })
            .max_by_key(|(_, c)| c.meta.updated)
            .map(|(i, _)| i)
    })
}

fn adjacent(mut ids: impl Iterator<Item = ChatId>, id: ChatId) -> Option<ChatId> {
    let mut previous = None;
    while let Some(other) = ids.next() {
        if id == other {
            return ids.next().or(previous);
        }
        previous = Some(other);
    }
    previous
}
