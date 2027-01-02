use super::{Lane, changed, finish_selection, group_key, layout};
use crate::{ChatId, State};
use rune::Tx;

pub(in crate::sidebar) fn assign(s: &mut State, id: ChatId, group: Option<u64>) {
    let scope = s.sessions[id].scope();
    let prefs = &mut s.prefs.tasks;
    if prefs.group(&scope) == group {
        return;
    }
    prefs.forget(&scope);
    if let Some(target) = group {
        prefs.members.insert(scope, target);
        prefs.collapsed.remove(&target);
        prefs.promote(group_key(target), false);
    } else if s.sessions[id].meta.thread.is_some() {
        prefs.promote(scope, false);
    }
    changed(s);
}

pub(in crate::sidebar) fn create_empty(s: &mut State, name: String, tx: &mut Tx) {
    let project = s
        .nav
        .tasks
        .project
        .clone()
        .or_else(|| s.current().workspace.project_id.clone());
    let group = s.prefs.tasks.new_group(name, project);
    s.prefs.tasks.promote(group_key(group), false);
    changed(s);
    super::open_task(s, group, tx);
}

pub(in crate::sidebar) fn create(s: &mut State, id: ChatId, name: String) {
    let prefs = &mut s.prefs.tasks;
    let group = prefs.new_group(name, s.sessions[id].workspace.project_id.clone());
    let scope = s.sessions[id].scope();
    let item = prefs.items.remove(&scope);
    prefs.members.insert(scope, group);
    if let Some(item) = item {
        prefs.items.insert(group_key(group), item);
    } else {
        prefs.promote(group_key(group), false);
    }
    changed(s);
}

pub(in crate::sidebar) fn combine(s: &mut State, name: String) {
    let tasks = layout(s);
    let selected = &s.nav.tasks.selection;
    if selected.len() < 2
        || !selected.iter().all(|key| {
            tasks.tasks.get(key).is_some_and(|task| {
                task.group.is_none()
                    && matches!(task.lane, Lane::Inbox | Lane::Pinned | Lane::Working)
            })
        })
    {
        s.toast("请选择至少两个独立的待处理、置顶或进行中的会话");
        return;
    }
    let prefs = &mut s.prefs.tasks;
    let mut projects = selected.iter().map(|key| {
        s.sessions[tasks.tasks[key].members[0]]
            .workspace
            .project_id
            .as_ref()
    });
    let first = projects.next().unwrap();
    let project = first
        .filter(|id| projects.all(|other| other == Some(*id)))
        .cloned();
    let id = prefs.new_group(name, project);
    let key = group_key(id);
    prefs.promote(key.clone(), false);
    for scope in selected {
        if prefs.items.remove(scope).is_some_and(|item| item.pinned) {
            prefs.items.get_mut(&key).unwrap().pinned = true;
        }
        prefs.members.insert(scope.clone(), id);
    }
    finish_selection(s);
    changed(s);
}

pub(in crate::sidebar) fn delete_group(s: &mut State, group: u64) {
    if s.active_task() == Some(group) {
        s.close_task();
    }
    let prefs = &mut s.prefs.tasks;
    prefs.members.retain(|_, target| *target != group);
    prefs.remove_group(group);
    changed(s);
}

pub(in crate::sidebar) fn new_member(s: &mut State, group: u64, tx: &mut Tx) {
    if let Some(path) = s
        .prefs
        .tasks
        .task_project(group)
        .and_then(|id| s.nav.catalog.project(id))
        .and_then(|p| p.roots.first())
        .map(|root| root.path.clone())
    {
        s.new_in(path, crate::chat::WorkspaceKind::Project, tx);
    } else {
        s.new_chat(tx);
    }
    assign(s, s.sessions.active, Some(group));
}
