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
        let can_carry = {
            let c = &self.sessions[from];
            if c.meta.thread.is_none()
                && c.workspace.loose == loose
                && (loose || crate::sidebar::same_path(&c.workspace.project, &project))
            {
                tx.focus("prompt", false);
                return;
            }
            c.meta.thread.is_none()
                && !c.busy()
                && c.outbox.editing.is_none()
                && c.outbox.queue.is_empty()
                && !c.input.draft.empty()
        };
        if !loose {
            crate::sidebar::reveal_project(self, &project);
        }
        self.new_in(project, kind, tx);
        let dest = self.sessions.active;
        if can_carry && dest != from {
            let target_empty = self.sessions[dest].input.draft.empty()
                && self.sessions[dest].outbox.queue.is_empty()
                && !self.sessions[dest].busy();
            if target_empty {
                let draft = std::mem::take(&mut self.sessions[from].input.draft);
                let height = self.sessions[from].input.prompt_height.take();
                let options = self.sessions[from].input.options.clone();
                self.sessions[dest].input.draft = draft;
                self.sessions[dest].input.prompt_height = height;
                self.sessions[dest].input.options = options;
                crate::sidebar::move_task_draft(self, from, dest);
                self.save_draft(from);
                self.save_draft(dest);
            } else {
                self.toast("已切换项目，原草稿已保留");
            }
        }
    }
}
