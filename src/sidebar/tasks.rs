mod completion;
mod details;
mod groups;
mod list;
mod order;
mod page;
mod reminders;
mod rows;
mod search;
mod store;
#[cfg(test)]
mod tests;
mod view;

use super::activity::Status;
use crate::{ChatId, State};
use rune::{TextEdit, Tx};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::{cell::OnceCell, rc::Rc};

use completion::{Completion, undo_completion};
pub(super) use completion::{apply, apply_checked};
pub(super) use details::CLOCK;
pub(super) use groups::{assign, combine, create, create_empty, delete_group, new_member};
pub(crate) use list::visit_tasks;
pub(super) use list::{Lane, layout, reveal};
pub(super) use page::cancel_inline_edit;
pub(crate) use page::{open_task, task_link, task_page};
pub(super) use reminders::{custom_time, due_label, presets};
pub(crate) use reminders::{open_draft_reminder, poll};
pub(super) use search::navigate;
pub(super) use view::content;

// Unnamed tasks use the same stable thread/draft scope as draft storage. Named
// tasks own their lifecycle independently of which member is loaded first.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct TaskPreferences {
    pub enabled: bool,
    first_enabled_at: Option<i64>,
    pub(super) intro_dismissed: bool,
    pub(super) groups: BTreeMap<u64, String>,
    briefs: BTreeMap<u64, page::Brief>,
    members: HashMap<String, u64>,
    items: HashMap<String, Item>,
    collapsed: HashSet<u64>,
    expanded: HashSet<Lane>,
    sequence: u64,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Disposition {
    #[default]
    Open,
    Later(Option<i64>),
    Settled(i64),
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Item {
    pub disposition: Disposition,
    pub pinned: bool,
    order: Option<i64>,
    reminded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DragTarget {
    pub to: String,
    pub after: bool,
}

#[derive(Default)]
pub(super) struct Board {
    page: Option<page::Page>,
    pub cursor: search::Cursor,
    completion: Option<Completion>,
    cached: OnceCell<Rc<list::Layout>>,
    version: u64,
    dirty: bool,
    previous: HashMap<String, Status>,
    deadline: Option<i64>,
    pub project: Option<String>,
    pub selection: HashSet<String>,
    pub choosing: bool,
    pub agents: HashSet<ChatId>,
    pub drag: Option<DragTarget>,
    other_query: TextEdit,
}

impl Board {
    pub fn invalidate(&mut self) {
        self.cached.take();
        self.version += 1;
        self.dirty = true;
    }
}

pub(super) fn group_key(id: u64) -> String {
    format!("group:{id}")
}

impl TaskPreferences {
    // One cutoff also covers older pages that haven't been loaded yet.
    pub(crate) fn initialize_history(&mut self) -> bool {
        if !self.enabled || self.first_enabled_at.is_some() {
            return false;
        }
        self.first_enabled_at = Some(super::now());
        true
    }

    fn new_group(&mut self, name: String, project: Option<String>) -> u64 {
        self.sequence += 1;
        self.groups.insert(self.sequence, name);
        self.briefs.insert(self.sequence, page::Brief::new(project));
        self.sequence
    }

    pub(crate) fn group(&self, scope: &str) -> Option<u64> {
        self.members.get(scope).copied()
    }

    pub(super) fn key(&self, scope: String) -> String {
        self.group(&scope).map(group_key).unwrap_or(scope)
    }

    pub(super) fn item(&self, key: &str) -> Item {
        self.items.get(key).copied().unwrap_or_default()
    }

    fn item_at(&self, key: &str, updated: i64) -> Item {
        if let Some(&item) = self.items.get(key) {
            return item;
        }
        let mut item = Item::default();
        if let Some(at) = self.first_enabled_at
            && updated <= at
            && key.starts_with("thread:")
        {
            item.disposition = Disposition::Settled(at);
        }
        item
    }

    pub(crate) fn forget(&mut self, scope: &str) {
        self.members.remove(scope);
        self.items.remove(scope);
    }

    pub(crate) fn task_text(&self, id: u64) -> String {
        self.briefs[&id].search_text()
    }

    pub(crate) fn task_project(&self, id: u64) -> Option<&str> {
        self.briefs[&id].project.as_deref()
    }

    pub(super) fn set_project(&mut self, id: u64, project: Option<String>) {
        let brief = self.briefs.get_mut(&id).unwrap();
        brief.project = project;
        brief.updated = super::now();
    }

    pub(super) fn has_reminders(&self) -> bool {
        self.items
            .values()
            .any(|item| matches!(item.disposition, Disposition::Later(_)))
    }

    pub(super) fn restore_threads(&self) -> impl Iterator<Item = &str> {
        self.members
            .keys()
            .chain(self.items.keys())
            .filter_map(|scope| {
                let thread = scope.strip_prefix("thread:")?;
                if self.enabled
                    || matches!(
                        self.item(&self.key(scope.clone())).disposition,
                        Disposition::Later(_)
                    )
                {
                    Some(thread)
                } else {
                    None
                }
            })
    }

    pub(crate) fn contains(&self, scope: &str) -> bool {
        self.members.contains_key(scope) || self.items.contains_key(scope)
    }

    pub(crate) fn remap(&mut self, previous: &str, scope: &str) {
        if previous == scope || !self.contains(previous) {
            return;
        }
        if let Some(group) = self.members.remove(previous) {
            self.items.remove(scope);
            self.members.insert(scope.to_owned(), group);
        } else if let Some(item) = self.items.remove(previous) {
            self.forget(scope);
            self.items.insert(scope.to_owned(), item);
        }
    }

    pub(crate) fn forget_drafts(&mut self) {
        self.items.retain(|key, _| !local_scope(key));
        self.members.retain(|scope, _| scope.starts_with("thread:"));
    }

    fn remove_group(&mut self, id: u64) {
        self.groups.remove(&id);
        self.briefs.remove(&id);
        self.collapsed.remove(&id);
        self.items.remove(&group_key(id));
    }

    pub(super) fn rename(&mut self, id: u64, name: String) {
        *self.groups.get_mut(&id).unwrap() = name;
        self.briefs.entry(id).or_default().updated = super::now();
    }

    fn promote(&mut self, key: String, reminded: bool) {
        let item = self.items.entry(key).or_default();
        item.disposition = Disposition::Open;
        item.order = Some(chrono::Utc::now().timestamp_micros());
        item.reminded = reminded;
    }
}

pub(crate) fn set_task_mode(s: &mut State, index: usize, tx: &mut Tx) {
    let enabled = index == 1;
    if s.prefs.tasks.enabled == enabled {
        return;
    }
    if s.drafts.is_none() && !cfg!(test) && !rune::is_headless() {
        s.notices
            .report("无法打开本地数据库，请检查运行日志后重启 Ciel");
        return;
    }
    let nav = &mut s.nav;
    nav.browser = None;
    nav.archived = false;
    nav.rename = None;
    nav.folds.clear();
    nav.held_visits.clear();
    nav.filter_collapsed.clear();
    nav.classic = Default::default();
    nav.tasks.selection.clear();
    nav.tasks.cursor.clear();
    nav.tasks.choosing = false;
    nav.tasks.drag = None;
    nav.tasks.completion = None;
    nav.tasks.page = None;
    std::mem::swap(&mut nav.query, &mut nav.tasks.other_query);
    nav.invalidate();
    s.prefs.tasks.enabled = enabled;
    s.prefs.tasks.initialize_history();
    s.tip = None;
    s.menu = None;
    s.save_tasks();
    if enabled && s.rpc.ready {
        super::browser::pages::restore_tasks(s);
    }
    tx.request_poll();
}

pub(super) fn changed(s: &mut State) {
    invalidate(s);
    s.save_tasks();
}

fn invalidate(s: &mut State) {
    if let Some(completion) = &mut s.nav.tasks.completion {
        completion.retain_unchanged(&s.prefs.tasks);
        if completion.items.is_empty() {
            s.nav.tasks.completion = None;
        }
    }
    s.nav.tasks.invalidate();
}

pub(super) fn key_for(s: &State, id: ChatId) -> String {
    let parent = super::activity::root(s, id, &mut HashMap::new());
    s.prefs.tasks.key(s.sessions[parent].scope())
}

fn local_scope(key: &str) -> bool {
    key.starts_with("draft:")
}

pub(crate) fn draft_changed(s: &mut State, id: ChatId) -> bool {
    let chat = &s.sessions[id];
    let local = chat.meta.thread.is_none();
    let pending = s.pending_content(chat);
    // Retire an empty standalone draft together with its disposition.
    if local
        && pending.empty()
        && !chat.busy()
        && !chat.has_optimistic_message()
        && s.prefs.tasks.items.remove(&chat.scope()).is_some()
    {
        s.nav.tasks.invalidate();
        return true;
    }
    if let Some(layout) = s.nav.tasks.cached.get()
        && (layout.pending.get(&id).copied().unwrap_or_default() != pending
            || local && !s.nav.query.text.trim().is_empty())
    {
        s.nav.tasks.invalidate();
    }
    false
}

pub(super) fn toggle_pin(s: &mut State, key: String) {
    let item = s.prefs.tasks.items.entry(key).or_default();
    item.pinned = !item.pinned;
    item.order = Some(chrono::Utc::now().timestamp_micros());
    changed(s);
}

pub(super) fn finish_selection(s: &mut State) {
    s.nav.tasks.selection.clear();
    s.nav.tasks.choosing = false;
}

pub(super) fn archived(s: &mut State, id: ChatId) {
    let key = key_for(s, id);
    if matches!(s.prefs.tasks.item(&key).disposition, Disposition::Later(_))
        && !layout(s).tasks.contains_key(&key)
    {
        s.prefs.tasks.promote(key, false);
        changed(s);
    }
}

pub(super) fn started(s: &mut State, id: ChatId) {
    // A background turn can start after snoozing. Only an explicit send cancels the reminder.
    if s.prefs.tasks.first_enabled_at.is_none() && s.prefs.tasks.items.is_empty() {
        return;
    }
    let key = key_for(s, id);
    if matches!(
        s.prefs
            .tasks
            .item_at(&key, s.sessions[id].meta.updated)
            .disposition,
        Disposition::Settled(_)
    ) {
        s.prefs.tasks.promote(key, false);
        changed(s);
    }
}

// The caller persists the promotion together with the message that reopened it.
pub(crate) fn resume(s: &mut State, id: ChatId) -> bool {
    if s.prefs.tasks.first_enabled_at.is_none() && s.prefs.tasks.items.is_empty() {
        return false;
    }
    let key = key_for(s, id);
    let item = s.prefs.tasks.item_at(&key, s.sessions[id].meta.updated);
    if item.disposition == Disposition::Open && !item.reminded {
        return false;
    }
    s.prefs.tasks.promote(key, false);
    invalidate(s);
    true
}

pub(super) fn selected(s: &mut State, id: ChatId) {
    s.nav.tasks.page = None;
    if s.prefs.tasks.enabled {
        s.nav.tasks.invalidate();
        let key = key_for(s, id);
        if !s.sessions.restoring_select && s.prefs.tasks.item(&key).reminded {
            s.prefs.tasks.items.get_mut(&key).unwrap().reminded = false;
            s.save_tasks();
        }
    }
}
