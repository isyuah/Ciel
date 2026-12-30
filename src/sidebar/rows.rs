use super::{Group, ROW, Sort, catalog, draft_tag, menu, now, scroll, sync};
use crate::{State, chat::Chat, tooltip::Tip, ui::*};
use rune::{Color, El, Key, ScrollSpec, TextEdit, Tx, col, el, icon, row, tok::motion};
use rune_theme_opencode::icons as ic;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    rc::Rc,
};

#[derive(Debug)]
pub(super) enum Entry {
    Heading(&'static str),
    Group(Group, String, usize, Option<usize>),
    Chat(usize, usize, usize, bool, f32),
    More,
}
impl Entry {
    fn height(&self) -> f32 {
        match self {
            Self::Heading(_) => 31.,
            Self::Group(..) => 41.,
            Self::Chat(_, _, _, _, h) => *h,
            Self::More => 34.,
        }
    }
    fn key(&self) -> String {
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
    chats: Vec<usize>,
    draft: Option<usize>,
}
pub(super) fn is_active(c: &Chat) -> bool {
    c.busy()
        || c.waiting()
        || c.compacting
        || c.unread
        || c.failed
        || matches!(c.status.as_str(), "active" | "systemError")
}
fn matches(c: &Chat, query: &str, group: &str) -> bool {
    query.is_empty()
        || [
            &c.name,
            &c.nickname,
            &c.agent_role,
            &c.preview,
            group,
            &c.project.to_string_lossy(),
        ]
        .iter()
        .any(|value| value.to_lowercase().contains(query))
}
fn expanded(s: &State, id: usize) -> bool {
    if s.nav.activity || !s.nav.query.text.trim().is_empty() {
        !s.nav.filter_collapsed.contains(&id)
    } else {
        s.nav.expanded.contains(&id)
    }
}
fn append(
    rows: &mut Vec<Entry>,
    s: &State,
    children: &HashMap<usize, Vec<usize>>,
    ids: &[usize],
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
    children: &HashMap<usize, Vec<usize>>,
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
            s.chats[id]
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
    pub drafts: HashSet<usize>,
    pub loose_draft: bool,
}
pub(super) fn listing(s: &State) -> &Listing {
    s.nav.rows.get_or_init(|| build(s))
}
pub(super) fn entries(s: &State) -> &Rc<Vec<Entry>> {
    &listing(s).entries
}
fn build(s: &State) -> Listing {
    let nav = &s.nav;
    let catalog = &nav.catalog;
    let query = nav.query.text.trim().to_lowercase();
    let filtered = nav.activity || !query.is_empty();
    let mut sections: Vec<_> = catalog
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
    let mut projects: Vec<_> = catalog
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
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    // Include each matching path once, even if only a grandchild matched.
    let mut visible = vec![false; s.chats.len()];
    if filtered {
        for (id, c) in s.chats.iter().enumerate() {
            if c.deleted
                || nav.archived != c.archived
                || (nav.activity && !is_active(c) && nav.activity_keep != Some(id))
            {
                continue;
            }
            let group = c
                .project_id
                .as_deref()
                .and_then(|k| by_project.get(k))
                .map_or("", |&i| projects[i].name);
            let section = c.section["id"].as_str().and_then(|k| by_section.get(k));
            if !matches(c, &query, group)
                && !section.is_some_and(|&i| sections[i].name.to_lowercase().contains(&query))
            {
                continue;
            }
            let mut node = id;
            while !visible[node] {
                visible[node] = true;
                let Some(&parent) = s.chats[node]
                    .parent
                    .as_ref()
                    .and_then(|t| s.rpc.threads.get(t))
                else {
                    break;
                };
                node = parent;
            }
        }
    }
    let mut loose = vec![];
    let mut pinned = vec![];
    let local_pins = !catalog::server_pins(s);
    let mut drafts = HashSet::new();
    let mut loose_draft = false;
    for (id, c) in s.chats.iter().enumerate() {
        if c.thread.is_none() && s.has_draft(c) {
            drafts.insert(id);
            loose_draft |= c.loose;
        }
        if c.deleted || nav.archived != c.archived || filtered && !visible[id] {
            continue;
        }
        let project = c
            .project_id
            .as_deref()
            .and_then(|p| by_project.get(p))
            .copied();
        let section = c.section["id"]
            .as_str()
            .and_then(|p| by_section.get(p))
            .copied();
        if c.thread.is_none() && !c.busy() {
            if !drafts.contains(&id) || c.loose {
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
        if c.subagent || c.parent.is_some() {
            if let Some(&parent) = c
                .parent
                .as_ref()
                .and_then(|thread| s.rpc.threads.get(thread))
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
            projects[index].recent = projects[index].recent.max(c.updated);
        }
        if let Some(index) = section {
            sections[index].recent = sections[index].recent.max(c.updated);
        }
        if local_pins
            && c.thread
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
        ids.sort_by_key(|&id| Reverse(s.chats[id].updated));
    }
    let mut rows = vec![];
    if !pinned.is_empty() {
        rows.push(Entry::Heading("置顶"));
        append(&mut rows, s, &children, &pinned, 0);
    }
    if !nav.archived {
        for buckets in [&mut sections, &mut projects] {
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
        for bucket in sections.into_iter().chain(projects) {
            add_bucket(s, &mut rows, &children, bucket, filtered);
        }
    }
    if !loose.is_empty() {
        if !nav.archived {
            rows.push(Entry::Heading("未归属对话"));
        }
        append(&mut rows, s, &children, &loose, 0);
    }
    let more = if nav.archived {
        nav.sessions.loading || nav.sessions.retry || nav.sessions.cursor.is_some()
    } else {
        s.rpc.cursor.is_some()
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
    Listing {
        entries: Rc::new(rows),
        drafts,
        loose_draft,
    }
}
pub(super) fn neighbor(s: &State, id: usize) -> Option<usize> {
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
        s.chats
            .iter()
            .enumerate()
            .filter(|(i, c)| *i != id && !c.deleted && !c.archived && c.thread.is_some())
            .max_by_key(|(_, c)| c.updated)
            .map(|(i, _)| i)
    })
}

pub(super) fn relative(updated: i64, now: i64) -> String {
    if updated <= 0 {
        return String::new();
    }
    let elapsed = now.saturating_sub(updated);
    if elapsed < 60 {
        return "刚刚".into();
    }
    if elapsed < 3600 {
        return format!("{}m", elapsed / 60);
    }
    let day = updated / 86400;
    match now / 86400 - day {
        0 => format!("{}h", elapsed / 3600),
        1 => "昨天".into(),
        _ => {
            let epoch = rune_kit::DateValue::new(1970, 1, 1).unwrap();
            epoch
                .add_days(day as i32)
                .map(|date| format!("{}/{}", date.month(), date.day()))
                .unwrap_or_default()
        }
    }
}
fn group(s: &State, key: &Group, name: &str, count: usize, draft: Option<usize>) -> El {
    let closed =
        s.nav.closed.contains(key) && s.nav.query.text.trim().is_empty() && !s.nav.activity;
    let target = key.clone();
    let mut label_area = row()
        .key(match key {
            Group::Project(id) => format!("folder-{id}"),
            Group::Section(id) => format!("section-{id}"),
        })
        .h_full()
        .center_y()
        .gap(6.)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .child(
            icon(
                if closed {
                    &ic::CHEVRON_RIGHT
                } else {
                    &ic::CHEVRON_DOWN
                },
                12.,
            )
            .color(muted()),
        )
        .child(
            icon(
                if matches!(key, Group::Project(_)) {
                    &ic::FOLDER
                } else {
                    &ic::BULLET_LIST
                },
                16.,
            )
            .color(muted()),
        )
        .child(label(name, 13.5, 580.).shrink().truncate())
        .children(match key {
            Group::Project(id) => s.nav.catalog.qualifiers.get(id).map(|suffix| {
                label(suffix, 11., 460.)
                    .shrink()
                    .truncate()
                    .color(muted().alpha(0.72))
            }),
            Group::Section(_) => None,
        })
        .child(label(count.to_string(), 11., 500.).color(muted().alpha(0.72)))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.tip = None;
            super::toggle_group(s, &target, tx);
        });
    let target = key.clone();
    let more = key.clone();
    let mut line = row()
        .w_full()
        .h(35.)
        .mt(5.)
        .center_y()
        .pl(4.)
        .gap(2.)
        .radius(9.)
        .hover_fill(Color::WHITE.alpha(0.10))
        .hover_group()
        .on_secondary_press(move |s: &mut State, _, _| menu::group(s, target.clone()));
    let dir = match key {
        Group::Project(id) => s
            .nav
            .catalog
            .project(id)
            .and_then(|p| p.roots.first())
            .map(|root| root.path.clone()),
        Group::Section(_) => None,
    };
    if let Some(dir) = &dir {
        label_area =
            Tip::Project(dir.clone()).bind(label_area.key(format!("nav-{}", dir.display())));
    }
    line = line.child(label_area);
    if let Some(id) = draft {
        line = line.child(draft_tag().on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx)));
    }
    if matches!(key, Group::Section(id) if id == catalog::PINNED) {
        return line;
    }
    line = line.child(
        icon_button(&ic::OUTLINE_DOTS, "分组操作")
            .size(25., 26.)
            .group_opacity(0., 1.)
            .on_press(move |s: &mut State| menu::group(s, more.clone())),
    );
    if let Some(dir) = dir {
        line = line.child(
            icon_button(&ic::PLUS_SMALL, "在项目中新建聊天")
                .size(25., 26.)
                .on_press(move |s: &mut State, tx: &mut Tx| catalog::new_chat(s, dir.clone(), tx)),
        );
    }
    line
}

pub(super) fn begin_rename(s: &mut State, id: usize, tx: &mut Tx) {
    s.menu = None;
    s.tip = None;
    s.sidebar = true;
    s.nav.rename = Some(id);
    s.nav.name = TextEdit::new(s.chats[id].title());
    s.nav.name.set_selection(0, s.nav.name.text.len());
    s.nav.archived = s.chats[id].archived;
    s.nav.clear_activity();
    s.nav.query = TextEdit::default();
    let mut current = id;
    loop {
        let chat = &s.chats[current];
        if let Some(project) = &chat.project_id {
            s.nav.closed.remove(&Group::Project(project.clone()));
        }
        if let Some(section) = chat.section["id"].as_str() {
            s.nav.closed.remove(&Group::Section(section.into()));
        }
        let Some(&parent) = chat.parent.as_ref().and_then(|p| s.rpc.threads.get(p)) else {
            break;
        };
        if !s.nav.expanded.insert(parent) {
            break;
        }
        current = parent;
    }
    s.nav.folds.clear();
    super::persist_closed(s);
    s.nav.invalidate();
    let y = entries(s)
        .iter()
        .take_while(|e| !matches!(e,Entry::Chat(i,..) if *i==id))
        .map(Entry::height)
        .sum::<f32>();
    tx.scroll_to_instant("history", 0., (y - 60.).max(0.));
    tx.focus("nav-rename", false);
}
fn finish_rename(s: &mut State, id: usize) {
    if s.nav.rename != Some(id) || s.nav.name.is_composing() {
        return;
    }
    s.nav.rename = None;
    let name = s.nav.name.text.trim();
    if !name.is_empty() && name != s.chats[id].title() {
        sync::rename(s, id, name.to_owned());
    }
}
fn rename(s: &State, id: usize) -> El {
    search(&s.nav.name, "nav-rename", "对话标题")
        .h(33.)
        .on_edit(|s: &mut State| &mut s.nav.name)
        .on_submit(move |s: &mut State, _: &mut Tx| finish_rename(s, id))
        .on_focus_change(move |s: &mut State, focused, _| {
            if !focused {
                finish_rename(s, id);
            }
        })
        .on_input_key(|s: &mut State, key, _| {
            if key.key == Key::Escape && !s.nav.name.is_composing() {
                s.nav.rename = None;
                return true;
            }
            false
        })
}
fn status(c: &Chat) -> Option<El> {
    let (title, symbol, ink) = if c.approvals.front().is_some_and(|a| a.is_question())
        || c.status == "waitingOnUserInput"
    {
        ("等待输入", &ic::HELP, Color::srgba(0x95d6ffff))
    } else if c.waiting() {
        ("等待审批", &ic::SHIELD, Color::srgba(0xffcc83ff))
    } else if c.failed || c.status == "systemError" {
        ("出错", &ic::WARNING, Color::srgba(0xff989fff))
    } else if c.busy() || c.loading || c.status == "active" {
        ("进行中", &ic::REFRESH, accent())
    } else if c.subagent && c.status == "idle" {
        ("已完成", &ic::CHECK, Color::srgba(0x86dfc2ff))
    } else if !matches!(c.branch.as_str(), "" | "main" | "master" | "HEAD" | "trunk") || c.has_diff
    {
        (
            if !c.has_diff {
                c.branch.as_str()
            } else {
                "存在工作区变更"
            },
            &ic::BRANCH,
            Color::srgba(0xc5a6ffff),
        )
    } else {
        return None;
    };
    let badge = icon(symbol, 14.).color(ink).help(title.to_owned());
    Some(if title == "进行中" {
        badge.looping(rune::LoopSpec::rotation(1.25))
    } else {
        badge
    })
}
fn chat(s: &State, id: usize, depth: usize, base: usize, has_children: bool, height: f32) -> El {
    let child = depth > base;
    let indent = |n: usize| 8. + base as f32 * 14. + (n - base) as f32 * 20.;
    let limit = base + ((super::width(s) - 164.) / 20.) as usize;
    let visible_depth = depth.min(limit);
    let c = &s.chats[id];
    if s.nav.rename == Some(id) {
        return el().w_full().h(height).child(rename(s, id));
    }
    let selected = id == s.active && !s.stress;
    let title = if c.thread.is_none() {
        c.draft.summary()
    } else if c.subagent && !c.nickname.is_empty() {
        if c.agent_role.is_empty() {
            c.nickname.clone()
        } else {
            format!("{} · {}", c.nickname, c.agent_role)
        }
    } else {
        c.title()
    };
    let mut line = row()
        .w_full()
        .h(33.)
        .center_y()
        .pl(indent(visible_depth))
        .pr(4.)
        .gap(4.)
        .radius(9.)
        .hover_fill(Color::WHITE.alpha(0.12))
        .hover_group()
        .motion(motion::SNAPPY)
        .press_scale(0.98)
        .on_secondary_press(move |s: &mut State, _, _| menu::chat(s, id));
    if selected {
        line = line.fill(Color::WHITE.alpha(0.15));
    }
    if has_children {
        line = line.child(
            icon_button(
                if expanded(s, id) {
                    &ic::CHEVRON_DOWN
                } else {
                    &ic::CHEVRON_RIGHT
                },
                "子智能体",
            )
            .key(format!("subagents-{id}"))
            .size(18., 24.)
            .on_press(move |s: &mut State| {
                s.nav.invalidate();
                let set = if s.nav.activity || !s.nav.query.text.trim().is_empty() {
                    &mut s.nav.filter_collapsed
                } else {
                    &mut s.nav.expanded
                };
                if !set.remove(&id) {
                    set.insert(id);
                }
            }),
        );
    }
    if c.unread {
        line = line.child(
            el().key("unread")
                .size(6., 6.)
                .radius(3.)
                .fill(Color::srgba(0x96d6ffff))
                .help("未读"),
        );
    }
    line = line.child(
        row()
            .h_full()
            .center_y()
            .grow(1.)
            .shrink()
            .min_w(0.)
            .child(
                label(
                    title,
                    if child { 12.5 } else { 13. },
                    if c.unread {
                        680.
                    } else if selected {
                        590.
                    } else {
                        470.
                    },
                )
                .color(if child && !selected && !c.unread {
                    Color::WHITE.alpha(0.76)
                } else {
                    Color::WHITE
                })
                .shrink()
                .truncate(),
            )
            .key(format!("chat-{id}"))
            .on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx)),
    );
    if c.thread.is_some() && s.has_draft(c) {
        line = line.child(
            draft_tag()
                .key("draft")
                .on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx)),
        );
    }
    if crate::git::is_worktree(s, id) {
        line = line.child(
            label("WT", 11., 600.)
                .key("worktree")
                .help("独立 Git 工作区"),
        );
    }
    if let Some(indicator) = status(c) {
        line = line.child(indicator.key("status"));
    }
    let time = relative(c.updated, now());
    line = line.child(
        el().key("recency")
            .size(34., 28.)
            .center()
            .child(
                label(time, 11., 460.)
                    .color(muted().alpha(0.80))
                    .group_opacity(1., 0.),
            )
            .child(
                icon_button(&ic::OUTLINE_DOTS, "对话操作")
                    .key(format!("chat-menu-{id}"))
                    .size(28., 26.)
                    .absolute(3., 1.)
                    .group_opacity(0., 1.)
                    .on_press(move |s: &mut State| menu::chat(s, id)),
            ),
    );
    let mut slot = el().w_full().h(height).clip_rounded(0.);
    let ink = Color::WHITE.alpha(0.17);
    for level in base..visible_depth {
        let x = indent(level) + 9.;
        slot = slot.child(el().absolute(x, 0.).size(1., height).fill(ink));
        if level + 1 == visible_depth {
            slot = slot.child(el().absolute(x, 17.).size(8., 1.).fill(ink));
        }
    }
    Tip::Thread(id).bind(slot.child(line.absolute(0., 1.)))
}
fn entry(s: &State, item: &Entry) -> El {
    match item {
        Entry::Heading(name) => row()
            .px(9.)
            .h(item.height())
            .center_y()
            .child(label(*name, 12., 540.).color(muted())),
        Entry::Group(key, name, count, draft) => group(s, key, name, *count, *draft),
        Entry::Chat(id, depth, base, children, height) => {
            chat(s, *id, *depth, *base, *children, *height)
        }
        Entry::More if s.nav.archived => button(if s.nav.sessions.loading {
            "加载中…"
        } else if s.nav.sessions.retry {
            "重试加载归档"
        } else {
            "加载更多归档"
        })
        .on_press(|s: &mut State| sync::archives(s, false)),
        Entry::More => button(if s.rpc.loading {
            "加载中…"
        } else {
            "加载更多对话"
        })
        .on_press(State::threads),
    }
}
pub(super) fn view(s: &State) -> El {
    let rows = entries(s).clone();
    let keys = rows.clone();
    let heights = rows.clone();
    scroll(
        col()
            .key("history")
            .grow(1.)
            .shrink()
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .clip_fade(0., 8., 0., 8.)
            .child(
                col()
                    .w_full()
                    .key("nav-rows")
                    .virtual_rows(
                        rows.len(),
                        ROW,
                        move |_: &State, i| keys[i].key().into(),
                        move |s: &State, i| entry(s, &rows[i]),
                    )
                    .virtual_rows_version(s.nav.rows_version)
                    .virtual_row_heights(move |_: &State, i| heights[i].height())
                    .virtual_row_heights_version(s.nav.rows_version),
            ),
    )
}
