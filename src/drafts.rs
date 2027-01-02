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
mod storage;
mod store;
#[cfg(test)]
mod tests;

use snapshot::{SaveScope, Update};
use storage::LocalSession;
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

impl Chat {
    pub(crate) fn can_move_draft(&self) -> bool {
        self.meta.thread.is_none()
            && !self.busy()
            && !self.has_optimistic_message()
            && self.outbox.editing.is_none()
            && self.outbox.queue.is_empty()
    }

    fn clear_pending(&mut self) {
        if self.meta.thread.is_none() {
            self.meta.preview.clear();
        }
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
        } else {
            self.local_id.get_or_init(storage::fresh_scope).clone()
        }
    }
}

impl State {
    pub fn open_drafts(&mut self, waker: Waker) -> anyhow::Result<()> {
        let file = Appearance::file()?.with_file_name("drafts.sqlite3");
        fs::create_dir_all(file.parent().unwrap())?;
        self.open_store(&file, waker)
    }

    pub(crate) fn open_store(&mut self, file: &Path, waker: Waker) -> anyhow::Result<()> {
        let (store, tasks, locals) = Store::open(file, waker)?;
        self.prefs.tasks = tasks;
        for mut chat in locals {
            if !chat.workspace.loose {
                chat.workspace.project_id =
                    crate::sidebar::project_id(self, &chat.workspace.project);
            }
            self.sessions.push(chat);
        }
        self.drafts = Some(store);
        self.nav.invalidate();
        Ok(())
    }

    pub fn load_draft(&mut self, id: ChatId) -> anyhow::Result<()> {
        let Some(store) = &mut self.drafts else {
            return Ok(());
        };
        let c = &mut self.sessions[id];
        let key = c.scope();
        store.wait_for_bind(&key)?;
        if let Some(thread) = &c.meta.thread
            && c.workspace.switched
            && c.workspace.origins.is_none()
        {
            c.workspace.origins = Some(store.turn_directories(thread)?);
        }
        if store.unloaded.contains_key(&key) {
            let (draft, queue) = store.read(&key)?;
            if c.meta.thread.is_none() {
                c.meta.preview.clear();
                self.nav.invalidate();
            }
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
        if crate::sidebar::draft_edited(self) {
            self.write_draft(self.sessions.active, SaveScope::Full, true);
            return;
        }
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
        let tasks_due = store.tasks_due;
        if let Some(due) = store.due {
            if due > now {
                tx.wake_after(Duration::from_secs_f64(due - now));
            } else {
                self.flush_draft();
            }
        }
        if let Some(due) = tasks_due {
            if due > now {
                tx.wake_at(due);
            } else {
                self.save_tasks();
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
            self.write_draft(self.sessions.active, SaveScope::Text, false);
        }
    }
    pub fn save_draft(&mut self, id: ChatId) {
        self.save_pending(id, false);
    }
    pub(crate) fn save_submission(&mut self, id: ChatId) {
        let resumed = crate::sidebar::resume_task(self, id);
        self.save_pending(id, resumed);
    }
    fn save_pending(&mut self, id: ChatId, resumed: bool) {
        if self.sessions[id].meta.thread.is_none() {
            self.nav.invalidate();
        }
        let tasks_changed = crate::sidebar::draft_changed(self, id);
        self.write_draft(id, SaveScope::Full, resumed || tasks_changed);
    }

    pub(crate) fn local_workspace(&self, id: ChatId) -> bool {
        self.workbench.has_workspace(id)
            || self.drafts.as_ref().is_some_and(|store| {
                !store.unloaded_workspaces.is_empty()
                    && store
                        .unloaded_workspaces
                        .contains(&self.sessions[id].scope())
            })
    }

    pub(crate) fn has_local_session(&self, id: ChatId) -> bool {
        let chat = &self.sessions[id];
        self.has_draft(chat)
            || self.local_workspace(id)
            || self.prefs.tasks.contains(&chat.scope())
            || chat.has_optimistic_message()
    }

    pub(crate) fn local_title(&self, id: ChatId) -> String {
        let chat = &self.sessions[id];
        let draft = chat.saved_draft();
        if !draft.empty() {
            return draft.summary();
        }
        if let Some(message) = chat.outbox.queue.front() {
            return message.draft.summary();
        }
        if let Some(message) = chat.outbox.delivery.unsaved() {
            return message.draft.summary();
        }
        if !chat.meta.preview.is_empty() {
            return chat.meta.preview.clone();
        }
        if self.has_draft(chat) {
            "未发送的草稿".into()
        } else if self.local_workspace(id) {
            "工作台".into()
        } else {
            "新对话".into()
        }
    }

    fn persist(&mut self, updates: Vec<Update>) {
        if let Some(store) = &mut self.drafts
            && let Err(error) = store.send(updates)
        {
            self.notices.report(error);
        }
    }

    pub(crate) fn task_edited(&mut self, tx: &mut Tx) {
        if let Some(store) = &mut self.drafts {
            let due = tx.clock() + 0.26;
            store.tasks_due = Some(due);
            tx.wake_at(due);
        }
    }

    pub(crate) fn save_tasks(&mut self) {
        let Some(store) = &mut self.drafts else {
            return;
        };
        store.tasks_due = None;
        let mut batch = Vec::new();
        // Empty named members must be recoverable before their first keystroke.
        for c in self.sessions.iter() {
            if c.meta.thread.is_none() && !c.meta.deleted && self.prefs.tasks.contains(&c.scope()) {
                batch.push(Update::Local(LocalSession::capture(c)));
            }
        }
        if store.due.take().is_some() {
            let chat = &self.sessions[self.sessions.active];
            if chat.meta.thread.is_none() && !self.prefs.tasks.contains(&chat.scope()) {
                batch.push(Update::Local(LocalSession::capture(chat)));
            }
            batch.push(Update::capture(chat, chat.scope(), SaveScope::Text));
        }
        batch.push(Update::Tasks(Box::new(self.prefs.tasks.clone())));
        self.persist(batch);
    }

    pub(crate) fn save_workspace(&mut self, id: ChatId) {
        if self.drafts.is_none() {
            return;
        }
        match self.workbench.snapshot(id) {
            Ok(body) => self.write_workspace(id, body),
            Err(error) => self.notices.report(format!("无法保存工作区，{error}")),
        }
    }
    pub(crate) fn delete_workspace(&mut self, id: ChatId) {
        self.write_workspace(id, None);
    }
    fn write_workspace(&mut self, id: ChatId, body: Option<String>) {
        let Some(store) = &mut self.drafts else {
            return;
        };
        let chat = &self.sessions[id];
        let key = chat.scope();
        store.unloaded_workspaces.remove(&key);
        let mut batch = vec![Update::Workspace(key, body)];
        if chat.meta.thread.is_none() {
            batch.push(Update::Local(LocalSession::capture(chat)));
        }
        self.persist(batch);
    }
    fn write_draft(&mut self, id: ChatId, scope: SaveScope, tasks_changed: bool) {
        let Some(store) = &mut self.drafts else {
            return;
        };
        if id == self.sessions.active {
            store.due = None;
        }
        let chat = &self.sessions[id];
        let key = chat.scope();
        if store.unloaded.contains_key(&key) {
            return;
        }
        let mut batch = vec![Update::capture(chat, key, scope)];
        if chat.meta.thread.is_none() {
            batch.push(Update::Local(LocalSession::capture(chat)));
        }
        if tasks_changed {
            batch.push(Update::Tasks(Box::new(self.prefs.tasks.clone())));
        }
        self.persist(batch);
    }
    pub fn remove_drafts(&mut self, id: ChatId) {
        self.nav.invalidate();
        let c = &mut self.sessions[id];
        c.clear_pending();
        let key = c.scope();
        if c.meta.thread.is_none() {
            self.prefs.tasks.forget(&key);
        }
        if let Some(store) = &mut self.drafts {
            if id == self.sessions.active {
                store.due = None;
            }
            store.unloaded.remove(&key);
            self.persist(vec![
                Update::Remove(key),
                Update::Tasks(Box::new(self.prefs.tasks.clone())),
            ]);
        }
    }
    pub(crate) fn delete_conversation(&mut self, id: ChatId) {
        let chat = &mut self.sessions[id];
        chat.clear_pending();
        chat.meta.deleted = true;
        let key = chat.scope();
        self.prefs.tasks.forget(&key);
        if let Some(store) = &mut self.drafts {
            if id == self.sessions.active {
                store.due = None;
            }
            store.unloaded.remove(&key);
            store.unloaded_workspaces.remove(&key);
            if let Some(thread) = key.strip_prefix("thread:") {
                store.directories.remove(thread);
            }
            self.persist(vec![
                Update::Forget(key),
                Update::Tasks(Box::new(self.prefs.tasks.clone())),
            ]);
        }
    }
    pub fn clear_drafts(&mut self) {
        self.nav.invalidate();
        self.prefs.tasks.forget_drafts();
        for c in self.sessions.iter_mut() {
            c.clear_pending();
        }
        if let Some(store) = &mut self.drafts {
            store.unloaded.clear();
            store.due = None;
            self.persist(vec![
                Update::Clear,
                Update::Tasks(Box::new(self.prefs.tasks.clone())),
            ]);
        }
    }

    pub(crate) fn save_local_session(&mut self, id: ChatId) {
        self.persist_session(id, None);
    }
    pub fn migrate_thread_draft(&mut self, id: ChatId, thread: String) {
        self.nav.invalidate();
        let previous = self.sessions[id].scope();
        self.sessions[id].meta.thread = Some(thread);
        let key = self.sessions[id].scope();
        if key != previous {
            self.prefs.tasks.remap(&previous, &key);
            self.persist_session(id, Some(previous));
        }
    }
    fn persist_session(&mut self, id: ChatId, previous: Option<String>) {
        let Some(store) = &mut self.drafts else {
            return;
        };
        let chat = &self.sessions[id];
        let key = chat.scope();
        let workspace = match self.workbench.snapshot(id) {
            Ok(body) => body,
            Err(error) => {
                tracing::error!(stage = "session_snapshot", "无法保存工作区");
                self.notices.report(format!("无法更新工作区快照，{error}"));
                // Keep the last committed workspace in the same rekey transaction.
                store.unloaded_workspaces.insert(key.clone());
                None
            }
        };
        if id == self.sessions.active {
            store.due = None;
        }
        let mut batch = Vec::new();
        if let Some(old) = previous {
            // An unopened local session may still have only an index entry in memory.
            // Move its stored content in place without decoding or rewriting its blobs.
            if let Some(pending) = store.unloaded.remove(&old) {
                store.unloaded.insert(key.clone(), pending);
            }
            if store.unloaded_workspaces.remove(&old) {
                store.unloaded_workspaces.insert(key.clone());
            }
            batch.push(Update::Bind(old, key.clone()));
        } else {
            batch.push(Update::Local(LocalSession::capture(chat)));
        }
        if !store.unloaded.contains_key(&key) {
            batch.push(Update::capture(chat, key.clone(), SaveScope::Full));
        }
        if !store.unloaded_workspaces.contains(&key) {
            batch.push(Update::Workspace(key, workspace));
        }
        batch.push(Update::Tasks(Box::new(self.prefs.tasks.clone())));
        self.persist(batch);
    }
    pub fn trim_drafts(&self) {
        if let Some(store) = &self.drafts {
            store.trim();
        }
    }
    pub fn close_drafts(&mut self) {
        crate::workbench::flush(self);
        if self
            .drafts
            .as_ref()
            .is_some_and(|store| store.tasks_due.is_some())
        {
            self.save_tasks();
        }
        self.flush_draft();
        if let Some(store) = self.drafts.take()
            && let Err(err) = store.finish()
        {
            self.notices.report(err);
        }
    }
}
