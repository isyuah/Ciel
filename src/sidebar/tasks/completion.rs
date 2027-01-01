use super::{
    Disposition, Item, Lane, TaskPreferences, changed, finish_selection, layout, list::Layout,
};
use crate::{ChatId, State, sidebar::menu};
use rune::Tx;

pub(super) struct CompletedItem {
    key: String,
    before: Option<Item>,
    after: Item,
    detached: Vec<(ChatId, u64)>,
    removed_group: Option<RemovedGroup>,
}

struct RemovedGroup {
    id: u64,
    name: String,
    brief: Option<super::page::Brief>,
    collapsed: bool,
}

pub(super) struct Completion {
    pub(super) items: Vec<CompletedItem>,
    pub(super) expires: f64,
}

impl Completion {
    pub(super) fn retain_unchanged(&mut self, prefs: &TaskPreferences) {
        // Undo must not override a new turn or later edits to any item in the batch.
        self.items.retain(|item| match &item.removed_group {
            Some(group) => !prefs.groups.contains_key(&group.id),
            None => prefs.items.get(&item.key) == Some(&item.after),
        });
    }
}

pub(in crate::sidebar) fn apply(
    s: &mut State,
    keys: &[String],
    disposition: Disposition,
    tx: &mut Tx,
) {
    apply_checked(s, keys, disposition, None, tx);
}

pub(in crate::sidebar) fn apply_checked(
    s: &mut State,
    keys: &[String],
    disposition: Disposition,
    confirmed: Option<usize>,
    tx: &mut Tx,
) {
    let entries = layout(s);
    if keys.iter().any(|key| {
        entries
            .tasks
            .get(key)
            .is_none_or(|task| !task.allows(disposition))
    }) {
        s.toast(match disposition {
            Disposition::Later(_) => "请先处理错误或待确认的请求",
            Disposition::Settled(_) => "请先处理运行中的任务或待确认的请求",
            Disposition::Open => "该事项已移除",
        });
        return;
    }
    let settling = matches!(disposition, Disposition::Settled(_));
    if settling {
        let queued: usize = keys
            .iter()
            .map(|key| &entries.tasks[key])
            .filter(|task| task.lane != Lane::Settled)
            .map(|task| task.pending.queued)
            .sum();
        if queued > 0 && confirmed != Some(queued) {
            menu::tasks::confirm_queue(s, keys, queued);
            return;
        }
    }
    let order = chrono::Utc::now().timestamp_micros();
    let mut completed = Vec::new();
    for key in keys {
        let before = s.prefs.tasks.items.get(key).copied();
        let after = Item {
            disposition,
            order: Some(order),
            pinned: before.is_some_and(|item| item.pinned),
            reminded: false,
        };
        if settling {
            let task = &entries.tasks[key];
            if task.lane == Lane::Settled {
                continue;
            }
            let item = complete(s, &entries, key, before, after);
            let removed = item.removed_group.is_some();
            completed.push(item);
            if removed {
                continue;
            }
        }
        s.prefs.tasks.items.insert(key.clone(), after);
    }
    if !completed.is_empty() {
        s.prefs.tasks.expanded.remove(&Lane::Settled);
        s.nav.tasks.completion = Some(Completion {
            items: completed,
            expires: tx.clock() + 6.,
        });
    }
    finish_selection(s);
    changed(s);
    tx.request_poll();
}

fn complete(
    s: &mut State,
    entries: &Layout,
    key: &str,
    before: Option<Item>,
    after: Item,
) -> CompletedItem {
    let task = &entries.tasks[key];
    let mut detached = Vec::new();
    for &member in &task.members {
        for id in std::iter::once(member)
            .chain(entries.agents.get(&member).into_iter().flatten().copied())
        {
            let chat = &mut s.sessions[id];
            if !chat.outbox.queue.is_empty() {
                chat.outbox.state.pause();
            }
            if chat.meta.thread.is_none()
                && !entries.pending.contains_key(&id)
                && !chat.has_optimistic_message()
                && !s.local_workspace(id)
                && let Some(group) = s.prefs.tasks.members.remove(&s.sessions[id].scope())
            {
                detached.push((id, group));
            }
        }
    }
    let prefs = &mut s.prefs.tasks;
    let removed_group = task.group.filter(|_| !detached.is_empty()).and_then(|id| {
        if prefs.members.values().any(|&member| member == id) {
            return None;
        }
        // A written brief needs a member even if all its chats are still blank.
        if prefs
            .briefs
            .get(&id)
            .is_some_and(|brief| brief.has_content())
        {
            let (member, _) = detached.pop().unwrap();
            prefs.members.insert(s.sessions[member].scope(), id);
            return None;
        }
        prefs.items.remove(key);
        Some(RemovedGroup {
            id,
            name: prefs.groups.remove(&id).unwrap(),
            brief: prefs.briefs.remove(&id),
            collapsed: prefs.collapsed.remove(&id),
        })
    });
    CompletedItem {
        key: key.to_owned(),
        before,
        after,
        detached,
        removed_group,
    }
}

pub(super) fn undo_completion(s: &mut State, tx: &mut Tx) {
    let Some(mut completion) = s.nav.tasks.completion.take() else {
        return;
    };
    completion.retain_unchanged(&s.prefs.tasks);
    for item in completion.items {
        let mut restored = false;
        for (id, group) in item.detached {
            let chat = &s.sessions[id];
            let scope = chat.scope();
            if chat.meta.thread.is_none()
                && !chat.busy()
                && !chat.has_optimistic_message()
                && !s.has_draft(chat)
                && s.prefs.tasks.group(&scope).is_none()
            {
                s.prefs.tasks.members.insert(scope, group);
                restored = true;
            }
        }
        let prefs = &mut s.prefs.tasks;
        if let Some(group) = item.removed_group {
            if !restored {
                continue;
            }
            prefs.groups.insert(group.id, group.name);
            if let Some(brief) = group.brief {
                prefs.briefs.insert(group.id, brief);
            }
            if group.collapsed {
                prefs.collapsed.insert(group.id);
            }
        }
        if let Some(before) = item.before {
            prefs.items.insert(item.key, before);
        } else {
            prefs.items.remove(&item.key);
        }
    }
    changed(s);
    tx.request_poll();
}
