use super::*;

#[derive(Clone, Copy)]
struct Drag {
    chat: ChatId,
    message: u64,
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
