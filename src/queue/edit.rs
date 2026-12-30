use super::*;

// The original stays in its slot until the edit is committed. The dispatcher stops at that slot.
pub struct Edit {
    pub id: u64,
    pub(super) draft: Draft,
    pub(crate) options: Options,
}

pub enum EditAction {
    Cancel,
    Save,
    Steer,
}
impl Chat {
    pub fn saved_draft(&self) -> &Draft {
        if let Some(edit) = &self.input.history_edit {
            return &edit.original;
        }
        self.outbox
            .editing
            .as_ref()
            .map_or(&self.input.draft, |edit| &edit.draft)
    }
}
impl State {
    pub fn edit_pending(&mut self, id: u64, tx: &mut Tx) {
        self.flush_draft();
        let chat = self.sessions.current_mut();
        let Some(message) = chat.outbox.queue.iter().find(|message| message.id == id) else {
            return;
        };
        if chat.outbox.editing.is_some() {
            return;
        }
        chat.outbox.editing = Some(Edit {
            id,
            draft: std::mem::replace(&mut chat.input.draft, message.draft.clone()),
            options: std::mem::replace(&mut chat.input.options, message.options.clone()),
        });
        self.menu = None;
        tx.focus("prompt", false);
    }
    pub fn finish_edit(&mut self, action: EditAction, tx: &mut Tx) {
        let chat = self.sessions.current_mut();
        let edit = chat.outbox.editing.take().unwrap();
        let draft = std::mem::replace(&mut chat.input.draft, edit.draft);
        let options = std::mem::replace(&mut chat.input.options, edit.options);
        if !matches!(action, EditAction::Cancel) {
            let index = chat
                .outbox
                .queue
                .iter()
                .position(|m| m.id == edit.id)
                .unwrap();
            chat.outbox.queue[index].draft = draft;
            chat.outbox.queue[index].options = options;
            if matches!(action, EditAction::Steer)
                && chat.busy()
                && !chat.outbox.state.paused()
                && !chat.outbox.state.stopping()
            {
                chat.promote(index);
            }
        }
        self.menu = None;
        tx.focus("prompt", false);
        self.queue_changed();
    }
}
