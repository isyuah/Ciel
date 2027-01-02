use super::*;
use crate::chat::Delivery;

pub(super) fn optimistic_version(c: &crate::chat::Chat) -> (u8, u64, usize) {
    match &c.outbox.delivery {
        Delivery::Sending { message, .. } => (1, message.id, 0),
        Delivery::AwaitingEcho(echo) => (2, echo.id, 0),
        Delivery::Failed(f) => (3, f.message.id, f.error.len()),
        Delivery::Idle => (0, 0, 0),
    }
}
pub(super) fn optimistic_bubble(s: &State) -> El {
    let c = s.current();
    let (id, draft, sending, failed_error) = match &c.outbox.delivery {
        Delivery::Sending { message, .. } => (message.id, &message.draft, true, None),
        Delivery::AwaitingEcho(echo) => (echo.id, &echo.draft, false, None),
        Delivery::Failed(f) => (
            f.message.id,
            &f.message.draft,
            false,
            Some(f.error.as_str()),
        ),
        Delivery::Idle => return el(),
    };
    let user_parts = draft.user_parts();
    let body = draft.display_text();
    let font = s.prefs.font_size;
    let code = s.prefs.code_size;
    let kit = kit(true);
    let style = MarkdownStyle::from_kit(kit)
        .body_font(TextStyle::new(font, 450.0).lh(font * 1.64))
        .code_block_font(TextStyle::new(code, 450.).mono().lh(code + 8.))
        .inline_code_font(code / font, 480.)
        .text(Color::WHITE)
        .muted(ui::muted())
        .inline_code_bg(Color::WHITE.alpha(0.12))
        .code_block(Color::TRANSPARENT, Color::TRANSPARENT);
    let mut stack = col()
        .key(format!("optimistic-send-{id}"))
        .w_full()
        .py(if s.prefs.compact { 6. } else { 12. })
        .gap(5.);
    if !user_parts.is_empty() {
        stack = stack.child(
            row()
                .key("optimistic-parts")
                .w_full()
                .justify_end()
                .child(col().w_full().max_w(550.).child(crate::media::parts(
                    s,
                    &user_parts,
                    &format!("pending-{id}"),
                    true,
                ))),
        );
    }
    let indicator = sending.then(|| {
        el().key("sending-spinner")
            .size(28., 28.)
            .center()
            .help("正在发送…")
            .child(
                rune::icon(&ui::SPINNER, 15.)
                    .color(ui::muted())
                    .looping(rune::LoopSpec::rotation(0.9)),
            )
    });
    if indicator.is_some() || !body.trim().is_empty() {
        let mut bubble_row = row()
            .key("optimistic-row")
            .w_full()
            .justify_end()
            .center_y()
            .gap(8.);
        if let Some(slot) = indicator {
            bubble_row = bubble_row.child(slot);
        }
        if !body.trim().is_empty() {
            let content = Markdown::borrowed()
                .hard_breaks(true)
                .selectable(true)
                .wrap_anywhere(true)
                .render_str(&style, &body);
            let mut bubble = ui::bubble_surface()
                .key("optimistic-bubble")
                .max_w(550.)
                .shrink()
                .px(17.)
                .py(if s.prefs.compact { 6. } else { 10. })
                .child(content);
            if failed_error.is_some() {
                bubble = bubble.border(1., ui::Tone::Danger.colors().1);
            }
            bubble_row = bubble_row.child(bubble);
        }
        stack = stack.child(bubble_row);
    }
    if let Some(err) = failed_error {
        let short = err.lines().next().unwrap_or(err);
        let status = row()
            .w_full()
            .justify_end()
            .center_y()
            .gap(6.)
            .pr(4.)
            .child(ui::badge("发送失败", ui::Tone::Danger).h(20.).px(7.))
            .child(
                ui::label(short, 12., 480.)
                    .color(ui::Tone::Danger.ink())
                    .max_w(470.)
                    .truncate()
                    .help(err.to_owned()),
            );
        let actions = row()
            .w_full()
            .justify_end()
            .center_y()
            .gap(6.)
            .pr(4.)
            .child(
                ui::secondary("重试")
                    .key("retry-failed-send")
                    .h(26.)
                    .px(10.)
                    .help(format!("发送失败：{err}\n点击重试"))
                    .on_press(State::retry_failed_send),
            )
            .child(
                ui::ghost("放回编辑")
                    .key("edit-failed-send")
                    .h(26.)
                    .px(8.)
                    .help("将失败消息放回输入框重新编辑")
                    .on_press(State::edit_failed_send),
            )
            .child(
                ui::danger("放弃")
                    .key("discard-failed-send")
                    .h(26.)
                    .px(10.)
                    .help("放弃这条发送失败的消息")
                    .on_press(|s: &mut State| s.discard_failed_send()),
            );
        stack = stack.child(
            col()
                .key("optimistic-failed")
                .w_full()
                .gap(6.)
                .child(status)
                .child(actions),
        );
    }
    stack
}
