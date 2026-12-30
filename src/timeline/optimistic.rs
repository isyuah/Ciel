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
    let indicator = if sending {
        Some(
            el().key("sending-spinner")
                .size(28., 28.)
                .center()
                .help("正在发送…")
                .child(
                    rune::icon(&ui::SPINNER, 15.)
                        .color(ui::muted())
                        .looping(rune::LoopSpec::rotation(0.9)),
                ),
        )
    } else if let Some(err) = failed_error {
        let (bg, stroke, ink) = ui::Tone::Danger.colors();
        Some(
            el().key("retry-failed-send")
                .size(28., 28.)
                .radius(14.)
                .center()
                .fill(bg)
                .border(0.9, stroke)
                .hover_fill(Color::srgba(0xf05d6838))
                .role("button")
                .focusable(true)
                .label("重试发送")
                .help(format!("发送失败：{err}\n点击重试"))
                .press_scale(0.92)
                .motion(rune::tok::motion::SNAPPY)
                .child(rune::icon(&ic::REFRESH, 14.).color(ink))
                .on_press(State::retry_failed_send),
        )
    } else {
        None
    };
    let mut bubble_row = row().w_full().justify_end().center_y().gap(8.);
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
    } else if let Some(err) = failed_error {
        bubble_row = bubble_row.child(
            ui::label(err, 12.5, 500.)
                .color(ui::Tone::Danger.ink())
                .max_w(420.)
                .truncate(),
        );
    }
    stack = stack.child(bubble_row);
    if let Some(err) = failed_error {
        let short = err.lines().next().unwrap_or(err);
        stack = stack.child(
            row().w_full().justify_end().pr(4.).child(
                ui::label(format!("发送失败：{short}"), 11.5, 480.)
                    .color(ui::Tone::Danger.ink())
                    .max_w(540.)
                    .truncate()
                    .help(err.to_owned()),
            ),
        );
    }
    stack
}
