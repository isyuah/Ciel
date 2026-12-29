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
    options: Options,
}

pub enum EditAction {
    Cancel,
    Save,
    Steer,
}
impl Chat {
    pub fn saved_draft(&self) -> &Draft {
        self.editing
            .as_ref()
            .map_or(&self.draft, |edit| &edit.draft)
    }
    fn promote(&mut self, index: usize) {
        let mut message = self.queue.remove(index).unwrap();
        message.steer = true;
        let first_waiting = self.queue.partition_point(|item| item.steer);
        self.queue.insert(first_waiting, message);
    }
}
impl State {
    pub fn edit_pending(&mut self, id: u64, tx: &mut Tx) {
        self.flush_draft();
        let chat = &mut self.chats[self.active];
        let Some(message) = chat.queue.iter().find(|message| message.id == id) else {
            return;
        };
        if chat.editing.is_some() {
            return;
        }
        chat.editing = Some(Edit {
            id,
            draft: std::mem::replace(&mut chat.draft, message.draft.clone()),
            options: std::mem::replace(&mut chat.options, message.options.clone()),
        });
        self.menu = None;
        tx.focus("prompt", false);
    }
    pub fn finish_edit(&mut self, action: EditAction, tx: &mut Tx) {
        let chat = &mut self.chats[self.active];
        let edit = chat.editing.take().unwrap();
        let draft = std::mem::replace(&mut chat.draft, edit.draft);
        let options = std::mem::replace(&mut chat.options, edit.options);
        if !matches!(action, EditAction::Cancel) {
            let index = chat.queue.iter().position(|m| m.id == edit.id).unwrap();
            chat.queue[index].draft = draft;
            chat.queue[index].options = options;
            if matches!(action, EditAction::Steer) && chat.busy() && !chat.paused && !chat.stopping
            {
                chat.promote(index);
            }
        }
        self.menu = None;
        tx.focus("prompt", false);
        self.advance(self.active);
    }
    pub fn steer_pending(&mut self, id: u64) {
        let chat = &mut self.chats[self.active];
        if !chat.busy() || chat.stopping || chat.paused {
            return;
        }
        if let Some(index) = chat.queue.iter().position(|m| m.id == id && !m.steer) {
            chat.promote(index);
            self.advance(self.active);
        }
    }
    fn remove_pending(&mut self, id: u64) {
        let chat = &mut self.chats[self.active];
        if chat.editing.as_ref().is_some_and(|edit| edit.id == id) {
            return;
        }
        chat.queue.retain(|message| message.id != id);
        self.advance(self.active);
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
                s.viewer = Some(Viewer::new(&source, None, s.cache.as_ref().unwrap()));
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
    let message = &chat.queue[index];
    let id = message.id;
    let editing = chat.editing.as_ref().is_some_and(|edit| edit.id == id);
    let draft = if editing { &chat.draft } else { &message.draft };
    let mut line = row()
        .w_full()
        .h(36.)
        .px(5.)
        .gap(4.)
        .center_y()
        .radius(10.)
        .hover_fill(Color::WHITE.alpha(0.075))
        .motion(motion::SNAPPY)
        .child(
            icon(
                if message.steer {
                    &ic::OUTLINE_STEER
                } else {
                    &ic::OUTLINE_LIST_CHANGELOG
                },
                15.,
            )
            .color(muted())
            .mr(4.)
            .help(if message.steer {
                "等待插队"
            } else {
                "待发送"
            }),
        );
    for file in draft.files.iter().take(3) {
        line = line.child(thumbnail(s, file));
    }
    if draft.files.len() > 3 {
        line = line.child(label(format!("+{}", draft.files.len() - 3), 12., 550.).color(muted()));
    }
    line = line.child(
        label(draft.summary().replace(['\r', '\n'], " "), 13.5, 510.)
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
    if chat.paused && !chat.stopping && index == 0 {
        line = line.child(
            button("继续")
                .key("queue-resume")
                .on_press(|s: &mut State| {
                    s.chats[s.active].paused = false;
                    s.advance(s.active);
                }),
        );
    } else if !message.steer && chat.busy() && !chat.stopping && !chat.paused {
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
                .hover_fill(Color::WHITE.alpha(0.12))
                .press_scale(0.95)
                .motion(motion::SNAPPY)
                .child(icon(&ic::OUTLINE_STEER, 14.).color(muted()))
                .child(label("插队", 12.5, 540.).color(muted()))
                .on_press(move |s: &mut State| s.steer_pending(id)),
        );
    }
    if chat.editing.is_none() {
        line = line.child(
            icon_button(&ic::PENCIL_LINE, "编辑消息")
                .key(format!("edit-{id}"))
                .size(27., 27.)
                .on_press(move |s: &mut State, tx: &mut Tx| s.edit_pending(id, tx)),
        );
    }
    line.child(
        icon_button(&ic::TRASH, "移出队列")
            .key(format!("remove-{id}"))
            .size(27., 27.)
            .on_press(move |s: &mut State| s.remove_pending(id)),
    )
}

pub fn view(s: &State) -> El {
    const ROW: f32 = 36.;
    const TUCK: f32 = 5.;
    let count = s.current().queue.len();
    let rows = col().w_full().virtual_rows(
        count,
        ROW,
        |s: &State, i| format!("pending-{}-{}", s.active, s.current().queue[i].id).into(),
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
        col().key("queue-tray").w_full().px(14.).mb(-TUCK),
        rune::Side::Top,
    )
    .child(
        col()
            .w_full()
            .px(6.)
            .pt(4.)
            .pb(4. + TUCK)
            .radius(16.)
            .continuous_corners()
            .backdrop_blur(frost(16.))
            .fill(Color::srgba(0x303030c9))
            .child(list),
    )
}
