mod activity;
mod browser;
mod catalog;
mod classic;
mod drag;
mod export;
mod listing;
mod menu;
mod paging;
pub(crate) use paging::Scroll;
mod rename;
mod rows;
mod sync;
mod tasks;
#[cfg(test)]
mod tests;
mod view;

pub use browser::flyout;
pub fn activity_panel(s: &State) -> rune::El {
    activity::panel(s)
}

pub use catalog::{
    open, pinned, project_id, project_name, resolve_project, reveal_project, same_path,
    server_pins, toggle_pin,
};
pub use export::{export, options as export_options};
pub(crate) use menu::choosing_workspace;
pub use menu::{clear_menu_filter, context, menu, menu_filter_composing, pick_workspace};
pub use sync::{
    Request, disconnect, failed, mark_read, notify, ready, receipt, receipts, response, selected,
};
pub(crate) use tasks::{
    TaskPreferences, draft_changed, open_draft_reminder, open_task, poll as poll_tasks,
    resume as resume_task, set_task_mode, task_link, task_page, visit_tasks,
};

use crate::{ChatId, State};
use rune::{TextEdit, Tx};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    time::{SystemTime, UNIX_EPOCH},
};
pub(crate) use view::filter_changed;
pub use view::{frame, view, width};

#[derive(Default)]
pub struct Navigation {
    pub query: TextEdit,
    rows: std::cell::OnceCell<listing::Listing>,
    rows_version: u64,
    inbox: activity::Inbox,
    tasks: tasks::Board,
    classic: classic::Classic,
    browser: Option<browser::Browser>,
    directory_scroll: f32,
    recent_scroll: f32,
    paging: paging::Scroll,
    // Keep clicked rows in place until the pointer leaves the recent list.
    held_visits: HashMap<ChatId, Option<i64>>,
    project_scroll: HashMap<browser::Scope, f32>,
    local_day: Option<chrono::NaiveDate>,
    archived: bool,
    sort: Sort,
    insertion: Option<(drag::Item, bool)>,
    closed: HashSet<Group>,
    expanded: HashSet<ChatId>,
    filter_collapsed: HashSet<ChatId>,
    folds: HashMap<Group, Fold>,
    catalog: catalog::Catalog,
    sessions: sync::Sessions,
    exports: HashMap<ChatId, export::Export>,
    export_options: export::Options,
    copied: Vec<String>,
    menu: menu::Panel,
    rename: Option<ChatId>,
    name: TextEdit,
    undo: Option<(ChatId, Option<f64>)>,
    open_dir: Option<catalog::OpenProject>,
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

pub fn restore_sort(s: &mut State) {
    s.nav.sort = s.prefs.sidebar_sort;
    s.nav.invalidate();
}

pub fn set_sort(s: &mut State, sort: Sort) {
    s.nav.sort = sort;
    s.nav.invalidate();
    if s.prefs.sidebar_sort != sort {
        s.prefs.sidebar_sort = sort;
        s.save_prefs();
    }
}

pub fn toggle_project_flyout(s: &mut State) {
    s.prefs.project_flyout = !s.prefs.project_flyout;
    s.nav.browser = None;
    s.nav.folds.clear();
    s.nav.invalidate();
    s.save_prefs();
}

pub fn set_recent_by_visit(s: &mut State, enabled: bool) {
    s.prefs.recent_by_visit = enabled;
    s.nav.held_visits.clear();
    s.nav.invalidate();
    s.save_prefs();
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
    let has_groups = catalog.sections.iter().any(|sec| sec.id != catalog::PINNED)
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
    !s.prefs.tasks.enabled
        && s.prefs.project_view
        && !s.prefs.project_flyout
        && !s.nav.archived
        && s.nav.browser.is_none()
        && s.nav.query.text.trim().is_empty()
        && group_fold_state(s).0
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

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Sort {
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
    if let Some(text) = s.nav.copied.pop() {
        tx.copy(text);
        s.toast("已复制对话 Markdown");
        changed = true;
    }
    changed |= browser::poll(s, tx);
    if s.sidebar && !s.settings && !s.sessions.threads.is_empty() {
        let seconds = now();
        let minute = seconds / 60;
        if minute != s.nav.minute {
            let day = chrono::Local::now().date_naive();
            if s.nav
                .local_day
                .replace(day)
                .is_some_and(|previous| previous != day)
            {
                s.nav.invalidate();
            }
            changed = true;
        }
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
        dir.finish(s, tx);
        changed = true;
    }
    sync::poll(s, tx) || changed
}

const ROW: f32 = 36.;
const DETAILED_ROW: f32 = 54.;

fn detailed(s: &State, child: bool) -> bool {
    s.prefs.detailed_sessions && !child && !s.nav.flyout_open()
}

struct Fold {
    start: f64,
    from: f32,
    to: f32,
    progress: f32,
}
impl Navigation {
    pub fn invalidate(&mut self) {
        self.activity_changed();
        if let Some(browser) = &mut self.browser {
            browser.rows.take();
        }
        self.rows.take();
        self.rows_version += 1;
    }
    pub fn activity_changed(&mut self) {
        self.inbox.invalidate();
        self.tasks.invalidate();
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

pub fn draft_edited(s: &mut State) -> bool {
    let removed = tasks::draft_changed(s, s.sessions.active);
    if s.current().meta.thread.is_none()
        && let Some(list) = s
            .nav
            .docked()
            .and_then(|b| b.rows.get())
            .or_else(|| s.nav.rows.get())
        && (list.drafts.contains(&s.sessions.active) != s.has_draft(s.current())
            || s.nav.filtering())
    {
        s.nav.invalidate();
    }
    removed
}

impl State {
    pub(crate) fn chat_project(&self) -> Option<std::path::PathBuf> {
        if self.prefs.tasks.enabled
            && let Some(root) = self
                .nav
                .tasks
                .project
                .as_deref()
                .and_then(|id| self.nav.catalog.project(id))
                .and_then(|p| p.roots.first())
        {
            return Some(root.path.clone());
        }
        let workspace = &self.current().workspace;
        (!workspace.loose).then(|| workspace.project.clone())
    }
    pub(crate) fn new_here(&mut self, tx: &mut Tx) {
        if let Some(dir) = self.chat_project() {
            catalog::new_chat(self, dir, tx);
        } else {
            self.new_loose(tx);
        }
    }
    pub(crate) fn new_loose(&mut self, tx: &mut Tx) {
        if self.prefs.tasks.enabled && self.nav.tasks.project.take().is_some() {
            self.nav.tasks.invalidate();
        }
        self.new_chat(tx);
    }
}
