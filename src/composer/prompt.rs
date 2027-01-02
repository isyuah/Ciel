use super::*;

fn resize_handle(id: ChatId, limit: f32) -> El {
    row()
        .key("prompt-resize")
        .pin(Some(18.), Some(0.), Some(18.), None)
        .h(9.)
        .center()
        .hover_group()
        .cursor(rune::Cursor::ResizeRow)
        .child(
            el().size(32., 3.)
                .radius(1.5)
                .fill(Color::WHITE.alpha(0.32))
                .group_opacity(0.45, 1.)
                .motion(rune::tok::motion::SNAPPY),
        )
        .on_double_press(move |s: &mut State| s.sessions[id].input.prompt_height = None)
        .on_drag(move |s: &mut State, d, _| {
            let chat = &mut s.sessions[id];
            if d.phase == rune::Phase::Down {
                d.data = chat.input.measured_prompt;
            }
            if !d.escaped && !d.cancelled && d.dy.abs() >= 1. {
                let h = (d.data - d.dy).clamp(43., limit);
                chat.input.prompt_height = (h > 43.).then_some(h);
            }
        })
}
fn quotes(s: &State) -> El {
    let mut list = col()
        .w_full()
        .gap(6.)
        .max_h(124.)
        .scroll(ScrollSpec::default());
    for (i, quote) in s.current().input.draft.quotes.iter().enumerate() {
        let card = row()
            .key(format!("quote-{i}"))
            .w_full()
            .center_y()
            .gap(8.)
            .radius(10.)
            .px(9.)
            .py(6.)
            .fill(Color::WHITE.alpha(0.055))
            .border(1., Color::WHITE.alpha(0.08))
            .child(el().size(3., 31.).radius(2.).fill(accent()))
            .child(icon(&ic::OUTLINE_QUOTE, 15.).color(muted()))
            .child(
                label(quote, 12.5, 470.)
                    .grow(1.)
                    .shrink()
                    .wrap_anywhere()
                    .max_lines(2)
                    .help(quote.clone()),
            )
            .child(
                icon_button(&ic::CLOSE_SMALL, "移除引用")
                    .size(24., 24.)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.sessions.current_mut().input.draft.quotes.remove(i);
                        s.save_draft(s.sessions.active);
                        focus_prompt(s, tx);
                    }),
            );
        list = list.child(card);
    }
    list
}
fn playback(s: &State) -> El {
    let playing = s.stream.playing();
    row()
        .w_full()
        .h(68.0)
        .px(18.0)
        .center_y()
        .gap(8.0)
        .child(label("Markdown", 15.0, 560.0).grow(1.0))
        .child(
            action(&ic::ARROW_UP, "顶部", false)
                .key("first")
                .on_press(|_: &mut State, tx: &mut Tx| tx.scroll_to_y("timeline", 0.0)),
        )
        .child(
            action(&ic::ARROW_DOWN_TO_LINE, "底部", false)
                .key("last")
                .on_press(|_: &mut State, tx: &mut Tx| tx.scroll_to_bottom_instant("timeline")),
        )
        .child(
            action(
                if playing { &ic::STOP } else { &ic::WAVEFORM },
                if playing {
                    "停止回放"
                } else {
                    "流式回放"
                },
                true,
            )
            .key("stream")
            .on_press(|s: &mut State, tx: &mut Tx| {
                if s.stream.playing() {
                    s.stream.stop();
                } else {
                    s.stream.start(tx);
                }
            }),
        )
}
fn prompt(s: &State, scale: f32, limit: f32) -> El {
    let c = s.current();
    let mut body = col()
        .w_full()
        .px(12.)
        .py(9.)
        .gap(7.)
        .cursor(rune::Cursor::Text)
        .on_press(focus_prompt);
    if c.turn_state.compacting {
        let (bg, stroke, ink) = Tone::Accent.colors();
        body = body.child(
            row()
                .key("compacting-banner")
                .w_full()
                .center_y()
                .gap(8.)
                .px(10.)
                .py(7.)
                .radius(10.)
                .fill(bg)
                .border(0.8, stroke)
                .child(
                    icon(&SPINNER, 14.)
                        .color(ink)
                        .looping(rune::LoopSpec::rotation(0.9)),
                )
                .child(badge("压缩上下文", Tone::Accent).h(20.).px(7.))
                .child(
                    label("正在整理历史对话，完成后可继续输入", 12.5, 500.)
                        .color(ink)
                        .grow(1.)
                        .shrink()
                        .wrap_anywhere(),
                ),
        );
    }
    if c.input.history_edit.is_some() {
        let (bg, stroke, ink) = Tone::Warning.colors();
        body = body.child(
            row()
                .key("history-edit")
                .w_full()
                .center_y()
                .gap(8.)
                .px(10.)
                .py(6.)
                .radius(10.)
                .fill(bg)
                .border(0.8, stroke)
                .child(icon(&ic::PENCIL_LINE, 15.).color(ink))
                .child(badge("编辑历史", Tone::Warning).h(20.).px(7.))
                .child(
                    label("发送时可选择新建分支或回退原会话", 12.5, 520.)
                        .color(ink)
                        .grow(1.)
                        .shrink()
                        .wrap_anywhere(),
                )
                .child(
                    ghost("取消编辑")
                        .h(26.)
                        .px(8.)
                        .key("cancel-history-edit")
                        .child(keycap("Esc"))
                        .on_press(State::cancel_history_edit),
                ),
        );
    }
    if c.input.options.plan {
        body = body.child(crate::plan::banner());
    }
    if let Some(pending) = &s.suggest.pending {
        body = body.child(
            inset(row())
                .key("quote-pending-banner")
                .w_full()
                .center_y()
                .gap(8.)
                .px(10.)
                .py(6.)
                .child(
                    icon(&SPINNER, 14.)
                        .color(muted())
                        .looping(rune::LoopSpec::rotation(0.9)),
                )
                .child(
                    label(format!("正在引用{}…", pending.title), 12.5, 510.)
                        .color(muted())
                        .truncate()
                        .grow(1.)
                        .shrink(),
                )
                .child(
                    ghost("取消引用")
                        .h(26.)
                        .px(8.)
                        .on_press(|s: &mut State| s.suggest.pending = None),
                ),
        );
    }
    if let Some(issue) = &c.turn_state.issue {
        body = body.child(issue.view(s));
    }
    if !c.input.draft.quotes.is_empty() {
        body = body.child(quotes(s));
    }
    if !c.input.draft.files.is_empty() {
        body = body.child(attachments::strip(s, scale));
    }
    if let Some(preview) = &s.suggest.preview
        && preview.present(s)
    {
        body = body.child(preview.view(s, limit));
    }
    body.child(editor(s, limit)).child(controls(s))
}
fn editor(s: &State, limit: f32) -> El {
    let id = s.sessions.active;
    let c = s.current();
    let input = crate::ui::editor(&c.input.draft.text, TextStyle::new(15., 470.).lh(24.))
        .key("prompt")
        .pill_style(references::style)
        .pill_copy_text(references::copy)
        .on_pill_press(editing::expand)
        .on_pill_secondary(editing::remove)
        .label("对话输入")
        .w_full()
        .wrap_anywhere()
        .animate_edit_layout()
        .color(Color::WHITE)
        .placeholder(
            if c.busy() {
                "补充说明或排队发送…"
            } else {
                "给 Codex 发送消息…"
            },
            muted(),
        )
        .on_edit(|s: &mut State| &mut s.sessions.current_mut().input.draft.text)
        .on_input_change(State::input_changed)
        .on_input_selection(|s: &mut State, _| {
            if matches!(s.menu, Some(Menu::Files | Menu::Skills | Menu::Commands))
                && let Some(token) = &s.suggest.token
                && s.current().input.draft.text.range() != (token.end, token.end)
            {
                s.menu = None;
                suggestions::stop(s);
            }
        })
        .on_input_key(State::input_key)
        .on_input_paste(State::paste_prompt);
    let mut area = auto_grow(input, 1, 7)
        .key("prompt-area")
        .min_h(43.)
        .px(5.)
        .cursor(rune::Cursor::Text)
        .on_press(focus_prompt);
    if let Some(h) = c.input.prompt_height {
        let h = h.min(limit);
        area = area.min_h(h).max_h(h);
    }
    area.on_layout_tx(move |s: &mut State, [_, _, _, h], tx| {
        s.sessions[id].input.measured_prompt = h;
        tx.live_only();
    })
}
pub fn view(s: &State, height: f32, scale: f32) -> El {
    let limit = (height * 0.48).max(43.);
    let id = s.sessions.active;
    if !s.stress && s.nav.deleting(id) {
        return composer_surface()
            .key("deleting-chat")
            .h(56.)
            .center()
            .child(pending_label("正在删除对话…"));
    }
    let body = if s.stress {
        playback(s)
    } else {
        prompt(s, scale, limit)
    };
    let card = composer_surface().key("composer").child(body);
    let mut stack = col().w_full().gap(8.).key("composer-stack");
    if !s.stress {
        stack = stack.children(crate::plan::tracker(s));
        if !s.current().outbox.queue.is_empty() {
            stack = stack.child(crate::queue::view(s));
        }
        if crate::requests::visible(s) {
            stack = stack.child(inline_panel().padding(12.).child(crate::requests::view(s)));
        }
    }
    stack.child(card.children((!s.stress).then(|| resize_handle(id, limit))))
}
