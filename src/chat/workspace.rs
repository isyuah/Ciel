use super::*;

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
    pub fn select(&mut self, id: usize, tx: &mut Tx) {
        if self.settings {
            self.toggle_settings();
        }
        self.flush_draft();
        if let Err(e) = self.load_draft(id) {
            self.notices.report(format!("无法打开草稿，{e}"));
            return;
        }
        self.tip = None;
        self.rail = Default::default();
        crate::timeline::select(self, id, tx);
        crate::search::switch(self, id);
        self.recent.retain(|&v| v != id);
        self.recent.insert(0, id);
        self.activate_history(id, tx);
        self.prefs.last_thread = self.current().meta.thread.clone();
        self.link_menu = None;
        self.stress = false;
        self.menu = None;
        self.notices.clear_error();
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
        let id = self
            .chats
            .iter()
            .position(|c| {
                c.meta.thread.is_none()
                    && c.workspace.loose == loose
                    && (loose || c.workspace.project == project)
            })
            .unwrap_or_else(|| {
                self.chats.push(Chat::new(project, kind));
                self.chats.len() - 1
            });
        if !loose {
            self.chats[id].workspace.project_id =
                crate::sidebar::project_id(self, &self.chats[id].workspace.project);
        }
        self.select(id, tx);
    }
    pub fn switch_workspace(&mut self, project: PathBuf, kind: WorkspaceKind, tx: &mut Tx) {
        let loose = kind == WorkspaceKind::Loose;
        let from = self.active;
        let can_carry = {
            let c = &self.chats[from];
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
        let dest = self.active;
        if can_carry && dest != from {
            let target_empty = self.chats[dest].input.draft.empty()
                && self.chats[dest].outbox.queue.is_empty()
                && !self.chats[dest].busy();
            if target_empty {
                let draft = std::mem::take(&mut self.chats[from].input.draft);
                let height = self.chats[from].input.prompt_height.take();
                let options = self.chats[from].input.options.clone();
                self.chats[dest].input.draft = draft;
                self.chats[dest].input.prompt_height = height;
                self.chats[dest].input.options = options;
                self.save_draft(from);
                self.save_draft(dest);
            } else {
                self.toast("已切换项目，原草稿已保留");
            }
        }
    }
}
