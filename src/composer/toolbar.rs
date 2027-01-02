use super::*;

fn meter(s: &State) -> El {
    let context = crate::tooltip::context(s);
    let bar = context.trigger();
    let (Some(percent), Some(ratio)) = (context.percent(), context.warning_ratio()) else {
        return bar;
    };
    let ink = if ratio >= 0.95 {
        Color::srgba(0xff968aff)
    } else if ratio >= 0.8 {
        Color::srgba(0xffcc7aff)
    } else {
        muted()
    };
    bar.child(
        label(format!("{percent:.0}%"), 11.5, 590.)
            .ml(3.)
            .color(ink),
    )
}

fn send_button(key: &'static str, title: &'static str, active: bool) -> El {
    let button = el()
        .key(key)
        .size(32., 32.)
        .radius(16.)
        .center()
        .role("button")
        .label(title)
        .help(title)
        .motion(rune::tok::motion::SNAPPY);
    if active {
        button
            .fill(Color::WHITE)
            .press_scale(0.92)
            .focusable(true)
            .child(icon(&ic::ARROW_UP, 18.).color(Color::BLACK))
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.submit_prompt(crate::chat::SendMode::Queue, tx)
            })
    } else {
        button
            .fill(Color::WHITE.alpha(0.12))
            .child(icon(&ic::ARROW_UP, 18.).color(Color::WHITE.alpha(0.48)))
    }
}

pub(super) fn controls(s: &State) -> El {
    let c = s.current();
    let active = !c.input.draft.empty()
        && !c.meta.archived
        && !c.meta.deleted
        && s.suggest.pending.is_none();
    let mut bar = row()
        .key("composer-controls")
        .on_press(focus_prompt)
        .on_press_within(focus_prompt)
        .w_full()
        .center_y()
        .gap(4.)
        .child(
            icon_button(&ic::PLUS, "添加附件或命令")
                .key("plus")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    if s.menu == Some(Menu::Commands) {
                        s.menu = None;
                    } else {
                        s.suggestions(Menu::Commands, None, String::new());
                    }
                    tx.focus("prompt", false);
                }),
        )
        .child(crate::controls::trigger(s))
        .child(crate::plan::toggle(s).focusable(true))
        .children(
            s.prefs
                .browser
                .enabled
                .then(|| crate::workbench::browser::trigger(s)),
        )
        .child(el().key("controls-space").h(32.).grow(1.))
        .child(meter(s))
        .child(crate::picker::trigger(s));
    let editing = c.outbox.editing.is_some();
    if editing {
        bar = bar.child(
            icon_button(&ic::CLOSE, "取消编辑")
                .key("cancel-edit")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.finish_edit(crate::queue::EditAction::Cancel, tx)
                }),
        );
    }
    if active && c.busy() && !c.outbox.state.stopping() && !c.outbox.state.paused() {
        bar = bar.child(
            icon_button(
                &ic::OUTLINE_STEER,
                if editing { "保存并插队" } else { "插队" },
            )
            .key(if editing { "steer-edit" } else { "steer" })
            .on_press(|s: &mut State, tx: &mut Tx| {
                s.submit_prompt(crate::chat::SendMode::Steer, tx)
            }),
        );
    }
    if editing {
        let mut save = el()
            .key("save-edit")
            .role("button")
            .label("保存消息")
            .help("保存消息")
            .size(32., 32.)
            .center()
            .radius(16.)
            .motion(rune::tok::motion::SNAPPY)
            .fill(Color::WHITE.alpha(if active { 0.94 } else { 0.12 }))
            .child(icon(&ic::CHECK, 17.).color(if active { Color::BLACK } else { muted() }));
        if active {
            save = save
                .hover_fill(Color::WHITE)
                .press_scale(0.92)
                .focusable(true)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.submit_prompt(crate::chat::SendMode::Queue, tx)
                });
        }
        bar = bar.child(save);
    } else if c.busy() || !c.outbox.queue.is_empty() {
        if !c.input.draft.empty() {
            bar = bar.child(send_button("queue", "排队", active));
        }
    } else {
        bar = bar.child(send_button("send", "发送", active));
    }
    if c.busy() {
        bar = bar.child(
            icon_button(&ic::STOP, "中断")
                .key("stop")
                .radius(16.)
                .fill(Color::WHITE.alpha(0.18))
                .on_press(State::stop),
        );
    }
    bar.cursor(rune::Cursor::Default)
}
