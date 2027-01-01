use crate::ChatId;
use crate::{
    State,
    attachments::Attachment,
    chat::{Chat, Draft, Options, Outgoing},
    wallpaper::Appearance,
};
use rune::{Mark, MarkRange, TextEdit, Tx, Waker};
use rusqlite::{Connection, params};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::Duration,
};

mod codec;
mod snapshot;
mod store;
#[cfg(test)]
mod tests;

use snapshot::{SaveScope, Update};
pub use store::Store;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pending {
    pub drafts: usize,
    pub queued: usize,
}

impl Pending {
    pub fn empty(self) -> bool {
        self.drafts == 0 && self.queued == 0
    }
}

impl std::ops::AddAssign for Pending {
    fn add_assign(&mut self, other: Self) {
        self.drafts += other.drafts;
        self.queued += other.queued;
    }
}

impl crate::sessions::Sessions {
    pub(crate) fn restore_workspace(&mut self, scope: &str) {
        if let Some(path) = scope.strip_prefix("project:") {
            self.workspace(path.into(), crate::chat::WorkspaceKind::Project);
        } else if scope == "loose" {
            self.workspace(
                std::env::home_dir().unwrap_or_else(|| self[self.active].workspace.project.clone()),
                crate::chat::WorkspaceKind::Loose,
            );
        }
    }
}

impl Chat {
    fn can_move_draft(&self) -> bool {
        self.meta.thread.is_none()
            && !self.busy()
            && !self.has_optimistic_message()
            && self.outbox.editing.is_none()
            && self.outbox.queue.is_empty()
    }

    fn clear_pending(&mut self) {
        if let Some(edit) = self.outbox.editing.take() {
            self.input.options = edit.options;
        }
        self.input.history_edit = None;
        self.outbox.delivery.clear_failed();
        self.outbox.delivery.clear_echo();
        self.input.draft = Draft::default();
        self.outbox.queue.clear();
    }
    pub(crate) fn scope(&self) -> String {
        if let Some(thread) = &self.meta.thread {
            format!("thread:{thread}")
        } else if self.workspace.loose {
            "loose".into()
        } else {
            format!("project:{}", self.workspace.project.display())
        }
    }
}

impl State {
    pub fn open_drafts(&mut self, waker: Waker) -> Result<(), Box<dyn std::error::Error>> {
        let file = Appearance::file()?.with_file_name("drafts.sqlite3");
        fs::create_dir_all(file.parent().unwrap())?;
        let store = Store::open(&file, waker)?;
        for scope in store.unloaded.keys().chain(&store.unloaded_workspaces) {
            self.sessions.restore_workspace(scope);
        }
        self.drafts = Some(store);
        self.load_draft(self.sessions.active)?;
        Ok(())
    }
    pub fn load_draft(&mut self, id: ChatId) -> rusqlite::Result<()> {
        let Some(store) = &mut self.drafts else {
            return Ok(());
        };
        let c = &mut self.sessions[id];
        let key = c.scope();
        if store.unloaded.contains_key(&key) {
            let (draft, queue) = store.read(&key)?;
            c.input.draft = draft;
            if !queue.is_empty() {
                c.outbox.next_message = queue.iter().map(|m| m.id).max().unwrap();
                c.outbox.queue = queue;
                c.outbox.state.pause();
            }
        }
        if store.unloaded_workspaces.contains(&key) {
            let result = store
                .read_workspace(&key)
                .map_err(|error| error.to_string())
                .and_then(|body| {
                    self.workbench
                        .restore(id, &body, self.prefs.browser.enabled)
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(()) => {
                    store.unloaded_workspaces.remove(&key);
                }
                Err(error) => self.notices.report(format!("无法恢复工作区，{error}")),
            }
        }
        Ok(())
    }
    pub(crate) fn pending_content(&self, c: &Chat) -> Pending {
        if let Some(store) = &self.drafts
            && !store.unloaded.is_empty()
            && let Some(&pending) = store.unloaded.get(&c.scope())
        {
            return pending;
        }
        Pending {
            drafts: usize::from(!c.saved_draft().empty()),
            queued: c.outbox.queue.len(),
        }
    }
    pub fn has_draft(&self, c: &Chat) -> bool {
        !self.pending_content(c).empty()
    }
    pub fn draft_edited(&mut self, tx: &mut Tx) {
        crate::sidebar::draft_edited(self);
        if self.current().input.history_edit.is_none()
            && self.current().outbox.editing.is_none()
            && let Some(store) = &mut self.drafts
        {
            store.due = Some(tx.clock() + 0.26);
            tx.wake_after(Duration::from_millis(260));
        }
    }
    pub fn poll_drafts(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(store) = &self.drafts else {
            return false;
        };
        if let Ok(err) = store.errors.try_recv() {
            self.notices.report(err);
            return true;
        }
        if let Some(due) = store.due {
            if due > now {
                tx.wake_after(Duration::from_secs_f64(due - now));
            } else {
                self.flush_draft();
            }
        }
        false
    }
    pub fn flush_draft(&mut self) {
        if self
            .drafts
            .as_ref()
            .is_some_and(|store| store.due.is_some())
        {
            self.write_draft(self.sessions.active, SaveScope::Text, None);
        }
    }
    pub fn save_draft(&mut self, id: ChatId) {
        if self.sessions[id].meta.thread.is_none() {
            self.nav.invalidate();
        }
        crate::sidebar::draft_changed(self, id);
        self.write_draft(id, SaveScope::Full, None);
    }
    pub(crate) fn save_workspace(&mut self, id: ChatId, previous: Option<String>) {
        if self.drafts.is_none() {
            return;
        }
        match self.workbench.snapshot(id) {
            Ok(body) => self.write_workspace(id, previous, body),
            Err(error) => self.notices.report(format!("无法保存工作区，{error}")),
        }
    }
    pub(crate) fn delete_workspace(&mut self, id: ChatId) {
        self.write_workspace(id, None, None);
    }
    fn write_workspace(&mut self, id: ChatId, previous: Option<String>, body: Option<String>) {
        let Some(store) = &mut self.drafts else {
            return;
        };
        let key = self.sessions[id].scope();
        store.unloaded_workspaces.remove(&key);
        if let Some(old) = &previous {
            store.unloaded_workspaces.remove(old);
        }
        if let Err(error) = store.send(Update::Workspace {
            key,
            previous,
            body,
        }) {
            self.notices.report(error);
        }
    }
    fn write_draft(&mut self, id: ChatId, scope: SaveScope, previous: Option<String>) {
        let Some(store) = &mut self.drafts else {
            return;
        };
        if id == self.sessions.active {
            store.due = None;
        }
        let c = &self.sessions[id];
        let key = c.scope();
        if store.unloaded.contains_key(&key) {
            return;
        }
        let update = Update::capture(c, key, previous, scope);
        if let Err(error) = store.send(update) {
            self.notices.report(error);
        }
    }
    pub fn remove_drafts(&mut self, id: ChatId) {
        self.nav.invalidate();
        let active = id == self.sessions.active;
        let c = &mut self.sessions[id];
        c.clear_pending();
        if c.meta.thread.is_none() && self.prefs.tasks.forget(&c.scope()) {
            crate::sidebar::save_tasks(self);
        }
        let c = &self.sessions[id];
        if let Some(store) = &mut self.drafts {
            if active {
                store.due = None;
            }
            let key = c.scope();
            store.unloaded.remove(&key);
            if let Err(error) = store.send(Update::Remove(key, None)) {
                self.notices.report(error);
            }
        }
    }
    pub fn clear_drafts(&mut self) {
        self.nav.invalidate();
        if self.prefs.tasks.forget_drafts() {
            crate::sidebar::save_tasks(self);
        }
        for c in self.sessions.iter_mut() {
            c.clear_pending();
        }
        if let Some(store) = &mut self.drafts {
            store.unloaded.clear();
            store.due = None;
            if let Err(error) = store.send(Update::Clear) {
                self.notices.report(error);
            }
        }
    }
    pub(crate) fn move_workspace_draft(&mut self, from: ChatId, dest: ChatId) {
        let source = &self.sessions[from];
        if !source.can_move_draft() {
            return;
        }
        // A new conversation belongs to its task even before the first keystroke.
        let previous = source.scope();
        let group = self.prefs.tasks.group(&previous);
        if source.input.draft.empty() && group.is_none() {
            return;
        }
        let target = &self.sessions[dest];
        let target_group = self.prefs.tasks.group(&target.scope());
        if !target.can_move_draft()
            || !target.input.draft.empty()
            || target_group.is_some() && target_group != group
        {
            self.toast("已切换项目，原草稿已保留");
            return;
        }

        self.sessions[dest].input.draft = std::mem::take(&mut self.sessions[from].input.draft);
        self.sessions[dest].input.prompt_height = self.sessions[from].input.prompt_height.take();
        self.sessions[dest].input.options = self.sessions[from].input.options.clone();
        self.nav.invalidate();
        crate::sidebar::bind_task(self, dest, &previous);
        self.write_draft(dest, SaveScope::Full, Some(previous));
    }

    pub fn migrate_thread_draft(&mut self, id: ChatId, thread: String) {
        self.nav.invalidate();
        let previous = self.sessions[id].scope();
        self.sessions[id].meta.thread = Some(thread);
        crate::sidebar::bind_task(self, id, &previous);
        if self.workbench.has_workspace(id) && self.sessions[id].scope() != previous {
            self.save_workspace(id, Some(previous.clone()));
        }
        self.write_draft(id, SaveScope::Full, Some(previous));
    }
    pub fn trim_drafts(&self) {
        if let Some(store) = &self.drafts {
            store.trim();
        }
    }
    pub fn close_drafts(&mut self) {
        crate::workbench::flush(self);
        self.flush_draft();
        if let Some(store) = self.drafts.take()
            && let Err(err) = store.finish()
        {
            self.notices.report(err);
        }
    }
}
