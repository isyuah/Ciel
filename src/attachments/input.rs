use super::*;

impl State {
    pub fn paste(&mut self, c: &ClipboardContent, tx: &mut Tx) -> bool {
        let files = &mut self.sessions.current_mut().input.draft.files;
        if !c.files().is_empty() {
            files.extend(c.files().iter().cloned().map(Attachment::from));
        } else if let Some(image) = c.image() {
            files.push(Attachment::screenshot(image.png().into()));
        } else {
            return false;
        }
        self.save_draft(self.sessions.active);
        tx.follow_edge();
        self.menu = None;
        true
    }
    pub fn attach(&mut self, tx: &mut Tx) {
        self.menu = None;
        let id = self.sessions.active;
        tx.open_files(
            FileDialogOptions::new(),
            move |s: &mut State, result, tx| {
                match result {
                    Ok(paths) => {
                        s.sessions[id]
                            .input
                            .draft
                            .files
                            .extend(paths.into_iter().flatten().map(Attachment::from));
                        s.save_draft(id);
                    }
                    Err(e) => s.notices.report(e.to_string()),
                }
                if s.sessions.active == id {
                    crate::composer::focus_prompt(s, tx);
                }
            },
        );
    }
}
