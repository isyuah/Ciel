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

// The original stays in its slot until the edit is committed. The dispatcher stops at that slot.
pub struct Edit {
    pub id: u64,
    draft: Draft,
    pub(crate) options: Options,
}

pub struct Removed {
    chat: ChatId,
    before: Option<u64>,
    position: usize,
    message: crate::chat::Outgoing,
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
    let boundary = queue.partition_point(|m| m.mode == SendMode::Steer);
    let position = removed
        .before
        .and_then(|next| queue.iter().position(|m| m.id == next))
        .unwrap_or(removed.position.min(queue.len()));
    let at = if removed.message.mode == SendMode::Steer {
        position.min(boundary)
    } else {
        position.max(boundary)
    };
    queue.insert(at, removed.message);
    s.save_draft(id);
    if s.rpc.ready && !s.sessions[id].meta.archived {
        s.advance(id);
    }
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
#[derive(Clone, Copy)]
struct Drag {
    chat: ChatId,
    message: u64,
}

impl State {
    fn queue_changed(&mut self) {
        self.save_draft(self.sessions.active);
        self.advance(self.sessions.active);
    }
    fn resume_queue(&mut self) {
        self.sessions.current_mut().outbox.state.resume();
        self.queue_changed();
    }
    fn clear_queue(&mut self, tx: &mut Tx) {
        let chat = self.sessions.current_mut();
        // Cancelling via finish_edit here could dispatch the edited message before clearing.
        if let Some(edit) = chat.outbox.editing.take() {
            chat.input.draft = edit.draft;
            chat.input.options = edit.options;
            tx.focus("prompt", false);
        }
        chat.outbox.queue.clear();
        self.notices
            .removed
            .retain(|v| v.chat != self.sessions.active);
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
            message,
            until,
        });
        tx.wake_at(until);
        self.queue_changed();
    }
}

fn thumbnail(s: &State, file: &Attachment) -> El {
    let tile = el()
        .size(25., 25.)
        .radius(6.)
        .clip_rounded(6.)
        .center()
        .fill(Color::WHITE.alpha(0.09))
        .help(file.name());
    if let Some(image) = file.preview(s.cache.as_ref().unwrap(), 64.) {
        let source = file.clone();
        tile.pixels_fit(image.pixels(), SurfaceFit::Fill)
            .on_press(move |s: &mut State| {
                s.viewer = Some(Viewer::new(&source, None));
            })
    } else {
        let symbol = if matches!(file, Attachment::Audio(_)) {
            &ic::OUTLINE_WAVE_AUDIO
        } else {
            &ic::FILE_DOCUMENT
        };
        tile.child(icon(symbol, 15.).color(muted()))
    }
}

fn pending(s: &State, index: usize) -> El {
    let chat = s.current();
    let message = &chat.outbox.queue[index];
    let id = message.id;
    let editing = chat
        .outbox
        .editing
        .as_ref()
        .is_some_and(|edit| edit.id == id);
    let draft = if editing {
        &chat.input.draft
    } else {
        &message.draft
    };
    let drag = Drag {
        chat: s.sessions.active,
        message: id,
    };
    let caption = draft.summary().replace(['\r', '\n'], " ");
    let mut line = row()
        .w_full()
        .h(36.)
        .px(5.)
        .gap(4.)
        .center_y()
        .radius(10.)
        .accepts_payload(move |s: &State, payload| {
            payload
                .downcast_ref::<Drag>()
                .is_some_and(|source| source.chat == s.sessions.active && source.message != id)
        })
        .on_payload_hover(move |s: &mut State, hover, _| {
            if hover.over() {
                s.suggest.queue_target = Some(id);
            } else if s.suggest.queue_target == Some(id) {
                s.suggest.queue_target = None;
            }
        })
        .on_payload_drop_as(move |s: &mut State, source: &Drag, _, tx| {
            s.move_pending(source.message, id, tx);
        })
        .fill(Color::WHITE.alpha(if s.suggest.queue_target == Some(id) {
            0.16
        } else {
            0.
        }))
        .hover_fill(Color::WHITE.alpha(0.075))
        .motion(motion::SNAPPY)
        .child(
            icon(
                if message.mode == SendMode::Steer {
                    &ic::OUTLINE_STEER
                } else {
                    &ic::OUTLINE_LIST_CHANGELOG
                },
                15.,
            )
            .color(muted())
            .key(format!("drag-queue-{id}"))
            .drag_payload(drag)
            .drag_preview_label(caption.clone())
            .mr(4.)
            .help(if message.mode == SendMode::Steer {
                "等待插队，拖动调整顺序"
            } else {
                "待发送，拖动调整顺序"
            }),
        );
    for file in draft.files.iter().take(3) {
        line = line.child(thumbnail(s, file));
    }
    if draft.files.len() > 3 {
        line = line.child(label(format!("+{}", draft.files.len() - 3), 12., 550.).color(muted()));
    }
    line = line.child(
        label(caption, 13.5, 510.)
            .ml(4.)
            .grow(1.)
            .shrink()
            .min_w(0.)
            .truncate(),
    );
    if editing {
        return line
            .fill(Color::WHITE.alpha(0.08))
            .child(label("编辑中", 12., 510.).color(muted()).pr(6.));
    }
    for (target, symbol, name, key) in [
        (index.checked_sub(1), &ic::ARROW_UP, "上移", "up"),
        (Some(index + 1), &ic::ARROW_DOWN_TO_LINE, "下移", "down"),
    ] {
        if let Some(other) = target
            .and_then(|i| chat.outbox.queue.get(i))
            .filter(|other| other.mode == message.mode)
        {
            let target = other.id;
            line = line.child(
                icon_button(symbol, name)
                    .size(25., 25.)
                    .key(format!("queue-{key}-{id}"))
                    .on_press(move |s: &mut State, tx: &mut Tx| s.move_pending(id, target, tx)),
            );
        }
    }
    if message.mode == SendMode::Steer {
        line = line.child(
            button("取消插队")
                .focusable(true)
                .key(format!("unsteer-{id}"))
                .on_press(move |s: &mut State| s.cancel_steer(id)),
        );
    } else if chat.busy() && !chat.outbox.state.stopping() && !chat.outbox.state.paused() {
        line = line.child(
            row()
                .h(27.)
                .center_y()
                .px(7.)
                .gap(5.)
                .radius(8.)
                .key(format!("promote-{id}"))
                .role("button")
                .label("立即插队")
                .focusable(true)
                .hover_fill(Color::WHITE.alpha(0.12))
                .press_scale(0.95)
                .motion(motion::SNAPPY)
                .child(icon(&ic::OUTLINE_STEER, 14.).color(muted()))
                .child(label("插队", 12.5, 540.).color(muted()))
                .on_press(move |s: &mut State| s.steer_pending(id)),
        );
    }
    if chat.outbox.editing.is_none() {
        line = line.child(
            icon_button(&ic::PENCIL_LINE, "编辑消息")
                .key(format!("edit-{id}"))
                .size(27., 27.)
                .on_press(move |s: &mut State, tx: &mut Tx| s.edit_pending(id, tx)),
        );
    }
    line.child(
        icon_button(&ic::CLOSE_SMALL, "移出队列")
            .key(format!("remove-{id}"))
            .size(27., 27.)
            .on_press(move |s: &mut State, tx: &mut Tx| s.remove_pending(id, tx)),
    )
}

pub fn view(s: &State) -> El {
    const ROW: f32 = 36.;
    let count = s.current().outbox.queue.len();
    let mut header = row()
        .w_full()
        .center_y()
        .h(31.)
        .px(6.)
        .gap(6.)
        .child(label("待发送", 12.5, 560.).color(muted()))
        .child(badge(count.to_string(), Tone::Neutral).h(19.).px(6.))
        .child(rune::el().grow(1.));
    if s.current().outbox.state.paused() && !s.current().outbox.state.stopping() {
        header = header.child(
            primary("继续发送队列")
                .key("queue-resume")
                .focusable(true)
                .on_press(State::resume_queue),
        );
    }
    header = header.child(
        ghost("清空队列")
            .key("queue-clear")
            .focusable(true)
            .on_press(State::clear_queue),
    );
    let rows = col().w_full().virtual_rows(
        count,
        ROW,
        |s: &State, i| {
            format!(
                "pending-{}-{}",
                s.sessions.active,
                s.current().outbox.queue[i].id
            )
            .into()
        },
        pending,
    );
    let list = col()
        .key("queued-messages")
        .role("list")
        .label("待发消息")
        .w_full()
        .h((count as f32 * ROW).min(ROW * 4.25))
        .scroll(ScrollSpec::default())
        .child(rows);
    reveal(
        col()
            .key("queue-tray")
            .on_press_within(crate::composer::focus_prompt)
            .w_full()
            .px(14.),
        rune::Side::Top,
    )
    .child(
        inline_panel()
            .padding(8.)
            .gap(5.)
            .child(header)
            .child(divider())
            .child(list),
    )
}

#[test]
fn undo_restores_original_chat_order_options_and_attachments() {
    let mut s = State::new();
    let mut tx = Tx::default();
    s.sessions[ChatId(0)].turn_state.id = Some("busy".into());
    for n in 1..=3 {
        let c = &mut s.sessions[ChatId(0)];
        c.input.draft.text.insert(&n.to_string());
        c.input.options.model = Some(format!("model-{n}"));
        c.input
            .draft
            .files
            .push(Attachment::Audio(format!("{n}.wav").into()));
        s.submit(crate::chat::SendMode::Queue, &mut tx);
    }
    s.remove_pending(2, &mut tx);
    s.sessions.push(Chat::default());
    s.sessions.active = ChatId(1);
    undo(&mut s);
    let q = &s.sessions[ChatId(0)].outbox.queue;
    assert_eq!(q.iter().map(|m| m.id).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(q[1].options.model.as_deref(), Some("model-2"));
    assert_eq!(q[1].draft.files[0].name(), "2.wav");
    s.sessions.active = ChatId(0);
    s.remove_pending(2, &mut tx);
    assert!(expire(&mut s, 6., &mut tx));
    undo(&mut s);
    assert_eq!(s.sessions[ChatId(0)].outbox.queue.len(), 2);
}
