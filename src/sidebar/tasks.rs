mod details;
mod groups;
mod list;
mod order;
mod reminders;
mod rows;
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

pub(super) use details::{CLOCK, PIN};
pub(super) use groups::{assign, combine, create, dissolve, new_member};
pub(crate) use groups::{bind, move_draft};
pub(super) use list::{Lane, layout, reveal};
pub(crate) use reminders::poll;
pub(super) use reminders::{custom_time, due_label, presets};
pub(crate) use store::{load, save};
pub(super) use view::content;

// Unnamed tasks use the same stable thread/draft scope as draft storage. Named
// tasks own their lifecycle independently of which member is loaded first.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct TaskPreferences {
    pub enabled: bool,
    pub(super) groups: BTreeMap<u64, String>,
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

struct CompletedItem {
    key: String,
    before: Option<Item>,
    after: Item,
}

struct Completion {
    items: Vec<CompletedItem>,
    expires: f64,
}

impl Completion {
    fn retain_unchanged(&mut self, prefs: &TaskPreferences) {
        // Undo must not override a new turn or later edits to any item in the batch.
        self.items
            .retain(|item| prefs.items.get(&item.key) == Some(&item.after));
    }
}

#[derive(Default)]
pub(super) struct Board {
    completion: Option<Completion>,
    cached: OnceCell<Rc<list::Layout>>,
    version: u64,
    dirty: bool,
    previous: HashMap<String, Status>,
    load_failed: bool,
    deadline: Option<i64>,
    pub project: Option<String>,
    pub selection: HashSet<String>,
    pub choosing: bool,
    pub agents: HashSet<ChatId>,
    pub drag: Option<(String, String)>,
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
    fn new_group(&mut self, name: String) -> u64 {
        self.sequence += 1;
        self.groups.insert(self.sequence, name);
        self.sequence
    }

    pub(super) fn group(&self, scope: &str) -> Option<u64> {
        self.members.get(scope).copied()
    }

    pub(super) fn key(&self, scope: String) -> String {
        self.group(&scope).map(group_key).unwrap_or(scope)
    }

    pub(super) fn item(&self, key: &str) -> Item {
        self.items.get(key).copied().unwrap_or_default()
    }

    fn prune(&mut self, id: u64) {
        if !self.members.values().any(|&member| member == id) {
            self.remove_group(id);
        }
    }

    pub(crate) fn forget(&mut self, scope: &str) -> bool {
        if let Some(id) = self.members.remove(scope) {
            self.prune(id);
            true
        } else {
            self.items.remove(scope).is_some()
        }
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

    pub(super) fn restore_drafts(&self, sessions: &mut crate::sessions::Sessions) {
        for scope in self.members.keys() {
            if let Some(path) = scope.strip_prefix("project:") {
                sessions.workspace(path.into(), crate::chat::WorkspaceKind::Project);
            } else if scope == "loose" {
                sessions.workspace(
                    std::env::home_dir()
                        .unwrap_or_else(|| sessions[sessions.active].workspace.project.clone()),
                    crate::chat::WorkspaceKind::Loose,
                );
            }
        }
    }

    pub(crate) fn forget_drafts(&mut self) -> bool {
        let mut affected = HashSet::new();
        self.members.retain(|scope, id| {
            if scope.starts_with("thread:") {
                return true;
            }
            affected.insert(*id);
            false
        });
        if affected.is_empty() {
            return false;
        }
        for id in self.members.values() {
            affected.remove(id);
        }
        for id in affected {
            self.remove_group(id);
        }
        true
    }

    fn remove_group(&mut self, id: u64) {
        self.groups.remove(&id);
        self.collapsed.remove(&id);
        self.items.remove(&group_key(id));
    }

    pub(super) fn rename(&mut self, id: u64, name: String) {
        *self.groups.get_mut(&id).unwrap() = name;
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
    if s.nav.tasks.load_failed {
        s.notices
            .report("事项文件读取失败，请检查 task-sidebar.json 后重启 Ciel");
        return;
    }
    let nav = &mut s.nav;
    nav.browser = None;
    nav.archived = false;
    nav.rename = None;
    nav.folds.clear();
    nav.held_visits.clear();
    nav.filter_collapsed.clear();
    nav.tasks.selection.clear();
    nav.tasks.choosing = false;
    nav.tasks.drag = None;
    nav.tasks.completion = None;
    std::mem::swap(&mut nav.query, &mut nav.tasks.other_query);
    nav.invalidate();
    s.prefs.tasks.enabled = enabled;
    s.tip = None;
    s.menu = None;
    save(s);
    if enabled && s.rpc.ready {
        super::browser::pages::restore_tasks(s);
    }
    tx.request_poll();
}

pub(super) fn changed(s: &mut State) {
    if let Some(completion) = &mut s.nav.tasks.completion {
        completion.retain_unchanged(&s.prefs.tasks);
        if completion.items.is_empty() {
            s.nav.tasks.completion = None;
        }
    }
    s.nav.tasks.invalidate();
    save(s);
}

pub(super) fn key_for(s: &State, id: ChatId) -> String {
    let parent = super::activity::root(s, id, &mut HashMap::new());
    s.prefs.tasks.key(s.sessions[parent].scope())
}

pub(super) fn draft_edited(s: &mut State) {
    if s.prefs.tasks.enabled
        && s.current().meta.thread.is_none()
        && let Some(layout) = s.nav.tasks.cached.get()
        && (layout.drafts.contains(&s.sessions.active) != s.has_draft(s.current())
            || !s.nav.query.text.trim().is_empty())
    {
        s.nav.tasks.invalidate();
    }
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

pub(super) fn apply(s: &mut State, keys: &[String], disposition: Disposition, tx: &mut Tx) {
    let entries = layout(s);
    if keys.iter().any(|key| {
        entries
            .tasks
            .get(key)
            .is_none_or(|task| !task.allows(disposition))
    }) {
        s.toast(match disposition {
            Disposition::Later(_) => "请先处理草稿、错误或待确认的请求",
            Disposition::Settled(_) => "请先处理草稿、运行中的任务或待确认的请求",
            Disposition::Open => "该事项已移除",
        });
        return;
    }
    let prefs = &mut s.prefs.tasks;
    let order = chrono::Utc::now().timestamp_micros();
    let mut completed = Vec::new();
    for key in keys {
        let before = prefs.items.get(key).copied();
        let after = Item {
            disposition,
            order: Some(order),
            pinned: before.is_some_and(|item| item.pinned),
            reminded: false,
        };
        if matches!(disposition, Disposition::Settled(_)) {
            if matches!(entries.tasks[key].lane, Lane::Settled) {
                continue;
            }
            completed.push(CompletedItem {
                key: key.clone(),
                before,
                after,
            });
        }
        prefs.items.insert(key.clone(), after);
    }
    if !completed.is_empty() {
        prefs.expanded.remove(&Lane::Settled);
        s.nav.tasks.completion = Some(Completion {
            items: completed,
            expires: tx.clock() + 6.,
        });
    }
    finish_selection(s);
    changed(s);
    tx.request_poll();
}

fn undo_completion(s: &mut State, tx: &mut Tx) {
    let Some(mut completion) = s.nav.tasks.completion.take() else {
        return;
    };
    let prefs = &mut s.prefs.tasks;
    completion.retain_unchanged(prefs);
    for item in completion.items {
        if let Some(before) = item.before {
            prefs.items.insert(item.key, before);
        } else {
            prefs.items.remove(&item.key);
        }
    }
    changed(s);
    tx.request_poll();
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
    if !s.prefs.tasks.items.is_empty()
        && matches!(
            s.prefs.tasks.item(&key_for(s, id)).disposition,
            Disposition::Settled(_)
        )
    {
        resume(s, id);
    }
}

pub(crate) fn resume(s: &mut State, id: ChatId) {
    if s.prefs.tasks.items.is_empty() {
        return;
    }
    let key = key_for(s, id);
    let item = s.prefs.tasks.item(&key);
    if item.disposition != Disposition::Open || item.reminded {
        s.prefs.tasks.promote(key, false);
        changed(s);
    }
}

pub(super) fn selected(s: &mut State, id: ChatId) {
    if s.prefs.tasks.enabled {
        s.nav.tasks.invalidate();
        let key = key_for(s, id);
        if !s.sessions.restoring_select && s.prefs.tasks.item(&key).reminded {
            s.prefs.tasks.items.get_mut(&key).unwrap().reminded = false;
            save(s);
        }
    }
}
