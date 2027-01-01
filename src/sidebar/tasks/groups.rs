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

pub(in crate::sidebar) fn create(s: &mut State, id: ChatId, name: String) {
    let prefs = &mut s.prefs.tasks;
    let group = prefs.new_group(name);
    let scope = s.sessions[id].scope();
    let item = prefs.items.remove(&scope);
    if let Some(old) = prefs.members.insert(scope, group) {
        prefs.prune(old);
    }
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
    let id = prefs.new_group(name);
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

pub(in crate::sidebar) fn dissolve(s: &mut State, group: u64) {
    let prefs = &mut s.prefs.tasks;
    prefs.members.retain(|_, target| *target != group);
    prefs.remove_group(group);
    changed(s);
}

pub(in crate::sidebar) fn new_member(s: &mut State, group: u64, source: ChatId, tx: &mut Tx) {
    let workspace = &s.sessions[source].workspace;
    let kind = crate::chat::WorkspaceKind::from_loose(workspace.loose);
    let path = workspace.project.clone();
    let draft = s.sessions.workspace(path.clone(), kind);
    if s.prefs.tasks.group(&s.sessions[draft].scope()) == Some(group) {
        s.select(draft, tx);
        return;
    }
    if s.has_draft(&s.sessions[draft])
        || s.sessions[draft].busy()
        || s.prefs.tasks.group(&s.sessions[draft].scope()).is_some()
    {
        s.toast("当前工作区已有草稿，请先发送或清除草稿");
        return;
    }
    s.new_in(path, kind, tx);
    if s.sessions.active == draft {
        assign(s, draft, Some(group));
    }
}

pub(crate) fn bind(s: &mut State, id: ChatId, previous: &str) {
    let prefs = &mut s.prefs.tasks;
    if let Some(group) = prefs.members.remove(previous) {
        let scope = s.sessions[id].scope();
        prefs.items.remove(&scope);
        let old = prefs.members.insert(scope, group);
        if let Some(old) = old
            && old != group
        {
            prefs.prune(old);
        }
        changed(s);
    }
}

pub(crate) fn move_draft(s: &mut State, from: ChatId, to: ChatId) {
    let prefs = &mut s.prefs.tasks;
    if prefs.members.is_empty() {
        return;
    }
    let source = s.sessions[from].scope();
    let dest = s.sessions[to].scope();
    if !prefs.members.contains_key(&dest)
        && let Some(group) = prefs.members.remove(&source)
    {
        prefs.members.insert(dest, group);
        changed(s);
    }
}
