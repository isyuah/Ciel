use crate::ChatId;
use crate::chat::SendMode;
use crate::{
    State,
    attachments::{Attachment, Viewer},
    chat::{Chat, Draft, Options},
    ui::*,
};
use rune::{Color, El, ScrollSpec, SurfaceFit, Tx, col, el, icon, row, tok::motion};
use rune_theme_opencode::icons as ic;

mod edit;
#[cfg(test)]
mod tests;
mod view;

pub use edit::{Edit, EditAction};
pub use view::view;
pub struct Removed {
    chat: ChatId,
    before: Option<u64>,
    position: usize,
    messages: Vec<crate::chat::Outgoing>,
    until: f64,
}
pub fn expire(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let n = s.notices.removed.len();
    s.notices
        .removed
        .retain(|v| v.until > now && !s.sessions[v.chat].meta.deleted);
    if let Some(first) = s.notices.removed.first() {
        tx.wake_at(first.until);
    }
    n != s.notices.removed.len()
}
pub fn undo(s: &mut State) {
    let Some(removed) = s.notices.removed.pop() else {
        return;
    };
    let id = removed.chat;
    let queue = &mut s.sessions[id].outbox.queue;
    if removed.messages.len() == 1 {
        let message = removed.messages.into_iter().next().unwrap();
        let boundary = queue.partition_point(|m| m.mode == SendMode::Steer);
        let position = removed
            .before
            .and_then(|next| queue.iter().position(|m| m.id == next))
            .unwrap_or(removed.position.min(queue.len()));
        let at = if message.mode == SendMode::Steer {
            position.min(boundary)
        } else {
            position.max(boundary)
        };
        queue.insert(at, message);
    } else {
        let (steers, waits): (Vec<_>, Vec<_>) = removed
            .messages
            .into_iter()
            .partition(|m| m.mode == SendMode::Steer);
        let boundary = queue.partition_point(|m| m.mode == SendMode::Steer);
        let steer_at = removed.position.min(boundary);
        for (offset, message) in steers.into_iter().enumerate() {
            queue.insert(steer_at + offset, message);
        }
        let boundary = queue.partition_point(|m| m.mode == SendMode::Steer);
        let wait_at = removed.position.max(boundary).min(queue.len());
        for (offset, message) in waits.into_iter().enumerate() {
            queue.insert(wait_at + offset, message);
        }
    }
    s.save_draft(id);
    if s.rpc.ready && !s.sessions[id].meta.archived {
        s.advance(id);
    }
}
impl Chat {
    fn promote(&mut self, index: usize) {
        let mut message = self.outbox.queue.remove(index).unwrap();
        message.mode = SendMode::Steer;
        let first_waiting = self
            .outbox
            .queue
            .partition_point(|item| item.mode == SendMode::Steer);
        self.outbox.queue.insert(first_waiting, message);
    }
}
impl State {
    fn queue_changed(&mut self) {
        self.save_draft(self.sessions.active);
        self.advance(self.sessions.active);
    }
    fn resume_queue(&mut self) {
        self.sessions.current_mut().outbox.state.resume();
        self.save_submission(self.sessions.active);
        self.advance(self.sessions.active);
    }
    fn clear_queue(&mut self, tx: &mut Tx) {
        let chat = self.sessions.current_mut();
        // Cancelling via finish_edit here could dispatch the edited message before clearing.
        if let Some(edit) = chat.outbox.editing.take() {
            chat.input.draft = edit.draft;
            chat.input.options = edit.options;
            tx.focus("prompt", false);
        }
        let messages: Vec<_> = chat.outbox.queue.drain(..).collect();
        if !messages.is_empty() {
            let until = tx.clock() + 5.;
            self.notices.removed.push(Removed {
                chat: self.sessions.active,
                before: None,
                position: 0,
                messages,
                until,
            });
            tx.wake_at(until);
        }
        self.save_draft(self.sessions.active);
    }
    fn move_pending(&mut self, source: u64, target: u64, tx: &mut Tx) {
        let chat = self.sessions.current_mut();
        let locate = |id| chat.outbox.queue.iter().position(|m| m.id == id);
        // The dispatcher may have consumed either end while the pointer was held.
        let (Some(from), Some(to)) = (locate(source), locate(target)) else {
            return;
        };
        if from == to {
            return;
        }
        if chat.outbox.queue[from].mode != chat.outbox.queue[to].mode {
            self.toast("插队消息优先发送，可先取消插队再调整顺序");
            return;
        }
        let message = chat.outbox.queue.remove(from).unwrap();
        chat.outbox.queue.insert(to, message);
        self.queue_changed();
        tx.scroll_key_to(format!("pending-{}-{source}", self.sessions.active), 0.5);
    }
    fn cancel_steer(&mut self, id: u64) {
        let chat = self.sessions.current_mut();
        if let Some(index) = chat
            .outbox
            .queue
            .iter()
            .position(|m| m.id == id && m.mode == SendMode::Steer)
        {
            let mut message = chat.outbox.queue.remove(index).unwrap();
            message.mode = SendMode::Queue;
            let first_waiting = chat
                .outbox
                .queue
                .partition_point(|m| m.mode == SendMode::Steer);
            chat.outbox.queue.insert(first_waiting, message);
            self.queue_changed();
        }
    }
    pub fn steer_pending(&mut self, id: u64) {
        let chat = self.sessions.current_mut();
        if !chat.busy() || chat.outbox.state.stopping() || chat.outbox.state.paused() {
            return;
        }
        if let Some(index) = chat
            .outbox
            .queue
            .iter()
            .position(|m| m.id == id && m.mode != SendMode::Steer)
        {
            chat.promote(index);
            self.queue_changed();
        }
    }
    fn remove_pending(&mut self, id: u64, tx: &mut Tx) {
        let chat = self.sessions.current_mut();
        if chat
            .outbox
            .editing
            .as_ref()
            .is_some_and(|edit| edit.id == id)
        {
            return;
        }
        let Some(position) = chat.outbox.queue.iter().position(|m| m.id == id) else {
            return;
        };
        let message = chat.outbox.queue.remove(position).unwrap();
        let until = tx.clock() + 5.;
        let before = chat.outbox.queue.get(position).map(|m| m.id);
        self.notices.removed.push(Removed {
            chat: self.sessions.active,
            before,
            position,
            messages: vec![message],
            until,
        });
        tx.wake_at(until);
        self.queue_changed();
    }
}
