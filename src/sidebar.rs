mod catalog;
mod export;
mod listing;
mod menu;
mod rename;
mod rows;
mod sync;
#[cfg(test)]
mod tests;
mod view;

pub use catalog::{
    open, pinned, project_id, project_name, resolve_project, reveal_project, same_path,
    server_pins, toggle_pin,
};
pub use export::export;
pub use menu::{clear_menu_filter, context, menu, menu_filter_composing, pick_workspace};
pub use sync::{
    Request, disconnect, failed, mark_read, notify, ready, receipt, receipts, response, selected,
};

use crate::{ChatId, State};
use rune::{TextEdit, Tx};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
pub use view::{frame, view, width};

#[derive(Default)]
pub struct Navigation {
    pub query: TextEdit,
    rows: std::cell::OnceCell<listing::Listing>,
    rows_version: u64,
    activity: bool,
    activity_keep: Option<ChatId>,
    archived: bool,
    sort: Sort,
    closed: HashSet<Group>,
    expanded: HashSet<ChatId>,
    filter_collapsed: HashSet<ChatId>,
    folds: HashMap<Group, Fold>,
    catalog: catalog::Catalog,
    sessions: sync::Sessions,
    exports: HashMap<ChatId, export::Export>,
    menu: menu::Panel,
    rename: Option<ChatId>,
    name: TextEdit,
    undo: Option<(ChatId, Option<f64>)>,
    open_dir: Option<PathBuf>,
    resizing: bool,
    minute: i64,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Group {
    Project(String),
    Section(String),
}
impl Group {
    fn storage_key(&self) -> String {
        match self {
            Self::Project(id) => format!("project:{id}"),
            Self::Section(id) => format!("section:{id}"),
        }
    }
    fn from_storage_key(raw: &str) -> Option<Self> {
        let (kind, id) = raw.split_once(':')?;
        if id.is_empty() {
            return None;
        }
        match kind {
            "project" => Some(Self::Project(id.to_owned())),
            "section" => Some(Self::Section(id.to_owned())),
            _ => None,
        }
    }
}

pub fn restore_closed(s: &mut State) {
    s.nav.closed = s
        .prefs
        .closed_groups
        .iter()
        .filter_map(|raw| Group::from_storage_key(raw))
        .collect();
    s.nav.folds.clear();
    s.nav.invalidate();
}

fn persist_closed(s: &mut State) {
    let next: HashSet<String> = s.nav.closed.iter().map(Group::storage_key).collect();
    if s.prefs.closed_groups != next {
        s.prefs.closed_groups = next;
        s.save_prefs();
    }
}

fn collapsible_groups(s: &State) -> impl Iterator<Item = Group> + '_ {
    let catalog = &s.nav.catalog;
    let sections = catalog
        .sections
        .iter()
        .filter(|section| section.id != catalog::PINNED)
        .map(|section| Group::Section(section.id.clone()));
    let projects = catalog
        .projects
        .iter()
        .map(|project| Group::Project(project.id.clone()));
    sections.chain(projects)
}

pub(super) fn group_fold_state(s: &State) -> (bool, bool) {
    let catalog = &s.nav.catalog;
    let has_groups = catalog
        .sections
        .iter()
        .any(|sec| sec.id != catalog::PINNED)
        || !catalog.projects.is_empty();
    if !has_groups {
        return (false, false);
    }
    let closed = &s.nav.closed;
    let all_closed = catalog
        .sections
        .iter()
        .filter(|sec| sec.id != catalog::PINNED)
        .all(|sec| {
            closed
                .iter()
                .any(|g| matches!(g, Group::Section(id) if id == &sec.id))
        })
        && catalog.projects.iter().all(|proj| {
            closed
                .iter()
                .any(|g| matches!(g, Group::Project(id) if id == &proj.id))
        });
    (true, all_closed)
}

pub fn has_collapsible_groups(s: &State) -> bool {
    group_fold_state(s).0
}

fn toggle_group(s: &mut State, path: &Group, tx: &mut Tx) {
    s.nav
        .set_closed(path.clone(), !s.nav.closed.contains(path), tx.clock());
    s.nav.invalidate();
    tx.request_poll();
    persist_closed(s);
}

fn set_all_groups(s: &mut State, collapse: bool, tx: &mut Tx) {
    let clock = tx.clock();
    let mut changed = false;
    let groups: Vec<_> = collapsible_groups(s).collect();
    for group in groups {
        changed |= s.nav.set_closed(group, collapse, clock);
    }
    if changed {
        s.nav.invalidate();
        tx.request_poll();
        persist_closed(s);
    }
}

pub fn collapse_all_groups(s: &mut State, tx: &mut Tx) {
    s.tip = None;
    set_all_groups(s, true, tx);
}

pub fn expand_all_groups(s: &mut State, tx: &mut Tx) {
    s.tip = None;
    set_all_groups(s, false, tx);
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Sort {
    #[default]
    Position,
    Recent,
    Name,
}

fn send(s: &mut State, req: Request, params: Value) {
    s.request(crate::rpc::Request::Sidebar(req), params);
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let clock = tx.clock();
    let mut changed = s.nav.tick(clock, tx);
    if s.sidebar && !s.settings && !s.sessions.threads.is_empty() {
        let seconds = now();
        let minute = seconds / 60;
        changed |= minute != s.nav.minute;
        s.nav.minute = minute;
        tx.wake_at(clock + (60 - seconds % 60) as f64);
    }
    if let Some((_, end)) = &mut s.nav.undo {
        let deadline = *end.get_or_insert(clock + 6.);
        if clock >= deadline {
            s.nav.undo = None;
            changed = true;
        } else {
            tx.wake_at(deadline);
        }
    }
    if let Some(dir) = s.nav.open_dir.take() {
        catalog::new_chat(s, dir, tx);
        changed = true;
    }
    sync::poll(s, tx) || changed
}

const ROW: f32 = 36.;
struct Fold {
    start: f64,
    from: f32,
    to: f32,
    progress: f32,
}
impl Navigation {
    pub fn invalidate(&mut self) {
        if self.rows.take().is_some() {
            self.rows_version += 1;
        }
    }
    pub fn activity_changed(&mut self) {
        if self.activity {
            self.invalidate();
        }
    }
    pub fn keep_active(&mut self, id: ChatId) {
        if self.activity && self.activity_keep != Some(id) {
            self.activity_keep = Some(id);
            self.invalidate();
        }
    }
    pub(super) fn clear_activity(&mut self) {
        self.activity = false;
        self.activity_keep = None;
        self.invalidate();
    }
    fn set_closed(&mut self, group: Group, closed: bool, start: f64) -> bool {
        let changed = if closed {
            self.closed.insert(group.clone())
        } else {
            self.closed.remove(&group)
        };
        if !changed {
            return false;
        }
        let to = if closed { 0. } else { 1. };
        let from = self.folds.get(&group).map_or(1. - to, |fold| fold.progress);
        self.folds.insert(
            group,
            Fold {
                start,
                from,
                to,
                progress: from,
            },
        );
        true
    }
    fn tick(&mut self, now: f64, tx: &mut Tx) -> bool {
        if self.folds.is_empty() {
            return false;
        }
        self.invalidate();
        self.folds.retain(|_, fold| {
            let t = ((now - fold.start) as f32 / 0.24).clamp(0., 1.);
            fold.progress = fold.from + (fold.to - fold.from) * t * t * (3. - 2. * t);
            t < 1.
        });
        if !self.folds.is_empty() {
            tx.request_poll();
        }
        true
    }
}

pub fn draft_edited(s: &mut State) {
    if s.current().meta.thread.is_none()
        && let Some(list) = s.nav.rows.get()
        && list.drafts.contains(&s.sessions.active) != s.has_draft(s.current())
    {
        s.nav.invalidate();
    }
}
