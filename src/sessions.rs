mod history_cache;
mod visits;
use crate::{
    State,
    chat::{Chat, WorkspaceKind},
};
use std::{
    collections::HashMap,
    ops::{Index, IndexMut},
    path::PathBuf,
};
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChatId(pub usize);
impl std::fmt::Display for ChatId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

pub(crate) struct UsageProbe {
    pub(crate) chat: ChatId,
    pub(crate) thread: String,
    pub(crate) job: rune::Latest<Option<crate::chat::TokenUsage>>,
}
pub struct Sessions {
    // Slots are append-only: pending RPCs and UI callbacks retain their original ChatId.
    slots: Vec<Chat>,
    pub active: ChatId,
    // Alt+Up/Down keeps its traversal order while each selection updates MRU.
    pub recent: Vec<ChatId>,
    pub(crate) switcher: Option<crate::app::shortcuts::Switcher>,
    last_visit: Option<i64>,
    pending_visits: HashMap<ChatId, i64>,
    history_cache: history_cache::HistoryCache,
    pub open: Option<(ChatId, String)>,
    pub open_restoring: bool,
    pub restoring_select: bool,
    pub(crate) reading: HashMap<String, usize>,
    pub threads: HashMap<String, ChatId>,
    pub cursor: Option<String>,
    pub loading: bool,
    pub select_branch: Option<(ChatId, ChatId)>,
    pub(crate) usage_probe: Option<UsageProbe>,
}
impl Sessions {
    pub fn new(project: PathBuf) -> Self {
        Self {
            slots: vec![Chat::new(project, WorkspaceKind::Project)],
            active: ChatId(0),
            recent: vec![],
            switcher: None,
            last_visit: None,
            pending_visits: HashMap::new(),
            history_cache: Default::default(),
            threads: HashMap::new(),
            open: None,
            open_restoring: false,
            restoring_select: false,
            reading: HashMap::new(),
            cursor: None,
            loading: false,
            select_branch: None,
            usage_probe: None,
        }
    }
    pub fn len(&self) -> usize {
        self.slots.len()
    }
    pub fn ids(&self) -> impl Iterator<Item = ChatId> + use<> {
        (0..self.len()).map(ChatId)
    }
    pub fn iter(&self) -> std::slice::Iter<'_, Chat> {
        self.slots.iter()
    }
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, Chat> {
        self.slots.iter_mut()
    }
    pub fn indexed(&self) -> impl Iterator<Item = (ChatId, &Chat)> {
        self.ids().zip(self.iter())
    }
    pub fn push(&mut self, chat: Chat) -> ChatId {
        let id = ChatId(self.len());
        if let Some(thread) = &chat.meta.thread {
            self.threads.insert(thread.clone(), id);
        }
        self.slots.push(chat);
        id
    }
    pub fn register(&mut self, thread: &str) -> ChatId {
        if let Some(&id) = self.threads.get(thread) {
            return id;
        }
        let id = self.push(Chat::default());
        self.threads.insert(thread.to_owned(), id);
        id
    }
    pub fn workspace(&mut self, project: PathBuf, kind: WorkspaceKind) -> ChatId {
        let loose = kind == WorkspaceKind::Loose;
        let found = self
            .indexed()
            .find(|(_, c)| {
                !c.meta.deleted
                    && c.meta.thread.is_none()
                    && c.workspace.loose == loose
                    && (loose || c.workspace.project == project)
            })
            .map(|(id, _)| id);
        found.unwrap_or_else(|| self.push(Chat::new(project, kind)))
    }
}
impl Index<ChatId> for Sessions {
    type Output = Chat;
    fn index(&self, id: ChatId) -> &Chat {
        &self.slots[id.0]
    }
}
impl IndexMut<ChatId> for Sessions {
    fn index_mut(&mut self, id: ChatId) -> &mut Chat {
        &mut self.slots[id.0]
    }
}
impl Sessions {
    pub fn current_mut(&mut self) -> &mut Chat {
        let id = self.active;
        &mut self[id]
    }
}
impl State {
    pub fn bind_thread(&mut self, id: ChatId, thread: String) {
        let active = self.sessions.active == id;
        let fresh = self.sessions[id].meta.thread.is_none();
        if let Some(old) = self.sessions.threads.insert(thread.clone(), id)
            && old != id
        {
            self.adopt_history(old, id);
            self.sessions.recent.retain(|&other| other != old);
        }
        self.migrate_thread_draft(id, thread.clone());
        if fresh {
            crate::workbench::browser::bind(self, id, &thread);
            self.bind_visit(id, &thread, active);
        }
        if self.sessions.active == id {
            self.prefs.last_thread = Some(thread);
        }
    }
}
