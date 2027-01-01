use super::*;
use crate::ChatId;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceKind {
    Project,
    Loose,
}
impl WorkspaceKind {
    pub fn from_loose(loose: bool) -> Self {
        if loose { Self::Loose } else { Self::Project }
    }
}
impl State {
    pub fn select(&mut self, id: ChatId, tx: &mut Tx) {
        // A queued selection can outlive a deleted thread or an adopted slot.
        if self.sessions[id].meta.deleted {
            return;
        }
        if self.settings {
            self.toggle_settings();
        }
        self.notices.clear_error();
        self.flush_draft();
        if let Err(e) = self.load_draft(id) {
            self.notices.report(format!("无法打开草稿，{e}"));
            return;
        }
        if id != self.sessions.active {
            self.viewer = None;
        }
        self.tip = None;
        self.rail = Default::default();
        self.sessions.switcher = None;
        crate::timeline::select(self, id, tx);
        crate::search::switch(self, id);
        self.sessions.recent.retain(|&v| v != id);
        self.sessions.recent.insert(0, id);
        self.link_menu = None;
        self.stress = false;
        self.menu = None;
        self.record_visit(id);
        self.activate_history(id, tx);
        self.prefs.last_thread = self.current().meta.thread.clone();
        self.restore_subscription(id);
        if self.current().meta.thread.is_some() && !self.current().history.loaded {
            self.earlier();
        }
        self.ensure_usage();
        crate::sidebar::selected(self, id);
        tx.focus("prompt", false);
    }
    pub fn new_chat(&mut self, tx: &mut Tx) {
        self.new_in(
            std::env::home_dir().unwrap_or_else(|| self.current().workspace.project.clone()),
            WorkspaceKind::Loose,
            tx,
        );
    }
    pub fn new_in(&mut self, project: PathBuf, kind: WorkspaceKind, tx: &mut Tx) {
        let loose = kind == WorkspaceKind::Loose;
        let id = self.sessions.workspace(project, kind);
        if !loose {
            self.sessions[id].workspace.project_id =
                crate::sidebar::project_id(self, &self.sessions[id].workspace.project);
        }
        self.select(id, tx);
    }
    pub fn switch_workspace(&mut self, project: PathBuf, kind: WorkspaceKind, tx: &mut Tx) {
        let loose = kind == WorkspaceKind::Loose;
        let from = self.sessions.active;
        let current = &self.sessions[from];
        if current.meta.thread.is_none()
            && current.workspace.loose == loose
            && (loose || crate::sidebar::same_path(&current.workspace.project, &project))
        {
            tx.focus("prompt", false);
            return;
        }
        if !loose {
            crate::sidebar::reveal_project(self, &project);
        }
        if !self.sessions[from].can_move_draft() {
            self.new_in(project, kind, tx);
            return;
        }
        self.move_local_session(from, project, kind);
        self.select(from, tx);
    }
    pub(crate) fn move_local_session(&mut self, id: ChatId, project: PathBuf, kind: WorkspaceKind) {
        let loose = kind == WorkspaceKind::Loose;
        let project_id = if loose {
            None
        } else {
            crate::sidebar::project_id(self, &project)
        };
        let workspace = &mut self.sessions[id].workspace;
        workspace.project = project;
        workspace.loose = loose;
        workspace.project_id = project_id;
        workspace.branch.clear();
        workspace.server_project = None;
        self.nav.invalidate();
        self.save_local_session(id);
    }
}
