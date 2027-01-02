use super::markdown::{formulas, galleries};
use super::*;
use crate::ChatId;

fn prompt_body(s: &State, id: ChatId, i: usize, body: El) -> El {
    let history = &s.sessions[id].history;
    let generation = history.generation();
    let item = &history.items[i];
    let limit = s.prefs.font_size * 1.64 * 13.;
    let content = col()
        .child(body)
        .on_layout_tx(move |s: &mut State, [_, _, _, height], tx| {
            let history = &mut s.sessions[id].history;
            if history.generation() == generation
                && let Some(item) = history.items.get_mut(i)
                && item.long_prompt != (height > limit + 0.5)
            {
                item.long_prompt = height > limit + 0.5;
                item.invalidate();
            } else {
                tx.live_only();
            }
        });
    let mut area = col().child(content);
    if !item.expanded {
        area = area.max_h(limit).clip_rounded(0.);
        if item.long_prompt {
            area = area.clip_fade(0., 0., 0., 42.);
        }
    }
    if !item.long_prompt {
        return area;
    }
    col().gap(3.).child(area).child(
        row().child(
            ui::button(if item.expanded {
                "收起"
            } else {
                "展开全部"
            })
            .key(format!("prompt-fold-{i}"))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                toggle_row(s, id, Row::Message(i), tx);
            }),
        ),
    )
}
pub(super) fn render_message(
    page: Page,
    i: usize,
    s: &State,
    width: f32,
    copies: &crate::blocks::Copies,
) -> El {
    let (user, body) = page.message(s, i);
    // Only deltas append to a stream. A completed item is an authoritative snapshot
    // and can replace earlier bytes, so it takes the normal Markdown path.
    let markdown = match page {
        Page::Chat(id) if s.sessions[id].history.items[i].live() && !user => {
            Markdown::for_stream(StreamSourceKey::new(
                id.0 as u64 + 1,
                (s.sessions[id].history.generation() << 32) | i as u64,
                body.len(),
            ))
        }
        Page::Stress if i + 1 == STRESS_ROWS && s.stream.playing() => {
            Markdown::for_stream(StreamSourceKey::new(0, s.stream.epoch, body.len()))
        }
        _ => Markdown::borrowed(),
    };
    let style = markdown::style(s);
    let native = s.prefs.generative == crate::preferences::Generative::Ciel;
    let markdown = match page {
        Page::Stress => markdown,
        Page::Chat(_) => galleries(s, i, crate::links::wire(markdown, s, i), &body),
    };
    let content = || {
        let markdown = match page {
            Page::Chat(_) => crate::search::markdown(s, i, &body, markdown),
            Page::Stress => markdown,
        };
        let md = crate::blocks::wire(markdown, !user && native, width, copies, s, i, &style)
            .hard_breaks(user)
            .selectable(true)
            .wrap_anywhere(true)
            .render_str(&style, &body);
        if matches!(page, Page::Chat(_)) && !s.current().history.items[i].live() {
            let sources = formulas(&body);
            if !sources.is_empty() {
                let mut bar = row().w_full().justify_end().gap(4.).scroll_x();
                let multiple = sources.len() > 1;
                for (n, source) in sources.into_iter().enumerate() {
                    let title = if multiple {
                        format!("复制公式 {}", n + 1)
                    } else {
                        "复制公式".into()
                    };
                    bar = bar.child(
                        ui::button(title)
                            .key(format!("copy-formula-{n}"))
                            .focusable(true)
                            .help(source.clone())
                            .on_press(move |_: &mut State, tx: &mut Tx| {
                                tx.copy_then(
                                    source.clone(),
                                    |s: &mut State, result, _| match result {
                                        Ok(()) => s.toast("已复制公式源码"),
                                        Err(e) => s.notices.report(e.to_string()),
                                    },
                                );
                            }),
                    );
                }
                return col().w_full().child(md).child(bar);
            }
        }
        md
    };
    if user {
        let mut message = col()
            .w_full()
            .hover_group_focus()
            .py(if s.prefs.compact { 6. } else { 12. })
            .gap(4.);
        if !body.trim().is_empty() {
            message = message.child(
                row().w_full().justify_end().child(
                    ui::bubble_surface()
                        .max_w(550.)
                        .shrink()
                        .px(17.)
                        .py(if s.prefs.compact { 6. } else { 10. })
                        .child(match page {
                            Page::Chat(id) => prompt_body(s, id, i, content()),
                            Page::Stress => content(),
                        }),
                ),
            );
        }
        if let Page::Chat(_) = page {
            message = message.child(crate::history_actions::message_actions(s, i, copies));
        }
        return message;
    }
    let mut message = col().w_full();
    if !body.trim().is_empty() {
        message = message.child(content());
    }
    message
}

pub(super) fn gallery(s: &State, start: usize, end: usize) -> El {
    let items = &s.current().history.items[start..end];
    let open = items[0].group_open;
    let parts = items
        .iter()
        .flat_map(|i| i.user_parts.iter().cloned())
        .collect::<Vec<_>>();
    let mut panel = col().w_full().gap(5.).py(6.);
    if items.len() > 1 {
        let caption = if items
            .iter()
            .all(|i| matches!(i.detail, Detail::Image { generated: false }))
        {
            "已查看"
        } else {
            "共"
        };
        let symbol = if open {
            &ic::CHEVRON_DOWN
        } else {
            &ic::CHEVRON_RIGHT
        };
        let text = format!("{caption} {} 张图像", parts.len());
        panel = panel.child(
            row()
                .h(28.)
                .px(8.)
                .gap(6.)
                .center_y()
                .radius(8.)
                .role("button")
                .focusable(true)
                .label(text.clone())
                .hover_fill(Color::WHITE.alpha(0.08))
                .press_scale(0.97)
                .motion(rune::tok::motion::SNAPPY)
                .child(rune::icon(symbol, 13.).color(ui::muted()))
                .child(ui::label(text, 13., 530.).color(ui::muted()))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    toggle_row(s, s.sessions.active, Row::Gallery(start, end), tx);
                }),
        );
    }
    if (open || items.len() == 1) && !parts.is_empty() {
        panel = panel.child(crate::media::gallery(
            s,
            &parts,
            &items[0].key,
            Gallery::Tool,
        ));
    }
    for (offset, item) in items.iter().enumerate() {
        if item.live()
            || item.failed()
            || item.user_parts.is_empty()
            || matches!(item.detail, Detail::Image { generated: true })
        {
            let text = if !item.live() && item.user_parts.is_empty() && !item.failed() {
                "图像数据不可用"
            } else {
                &item.title
            };
            panel = panel.child(
                row()
                    .center_y()
                    .gap(8.)
                    .child(ui::label(text, 13., 530.).color(ui::muted()))
                    .child(crate::output::badge(item)),
            );
        }
        if !item.body.is_empty() && (open || item.failed() || items.len() == 1) {
            panel = panel.child(
                crate::search::highlight(s, start + offset, &item.body).unwrap_or_else(|| {
                    ui::label(&item.body, 13., 450.)
                        .wrap_anywhere()
                        .selectable(true)
                        .color(ui::muted())
                }),
            );
        }
    }
    panel
}

fn notice(s: &State, i: usize) -> El {
    let item = &s.current().history.items[i];
    if matches!(item.detail, Detail::Compaction) {
        let line = || el().grow(1.).h(1.).fill(Color::WHITE.alpha(0.15));
        return row()
            .w_full()
            .center_y()
            .gap(9.)
            .py(9.)
            .child(line())
            .child(
                ui::label(
                    if item.live() {
                        "正在压缩上下文…"
                    } else if item.failed() {
                        "压缩已中断"
                    } else {
                        "已压缩上下文"
                    },
                    12.,
                    480.,
                )
                .color(ui::muted()),
            )
            .child(line());
    }
    let mut panel = col().w_full().gap(4.).py(5.).child(
        row()
            .center_y()
            .gap(9.)
            .child(ui::label(&item.title, 13., 540.).color(ui::muted()))
            .child(crate::output::badge(item)),
    );
    if !item.body.is_empty() {
        let content = if matches!(item.detail, Detail::Review) {
            let style = markdown::style(s);
            let md = crate::links::wire(Markdown::borrowed(), s, i);
            crate::search::markdown(s, i, &item.body, md)
                .selectable(true)
                .render_str(&style, &item.body)
        } else {
            crate::search::highlight(s, i, &item.body).unwrap_or_else(|| {
                ui::label(&item.body, 13., 450.)
                    .wrap_anywhere()
                    .selectable(true)
                    .color(ui::muted())
            })
        };
        panel = panel.child(content);
    }
    panel
}
pub(super) fn message_row(s: &State, id: ChatId, i: usize, width: f32) -> El {
    let h = &s.sessions[id].history;
    let item = &h.items[i];
    let plan = item.kind == Kind::Plan;
    if item.kind == Kind::Notice {
        return notice(s, i);
    }
    let key = format!("message-{id}-{}-{i}", h.generation());
    let copies = s.copies.message(format!("{id}/{}", item.key));
    let c = &s.sessions[id];
    let width = if plan { (width - 28.).max(1.) } else { width };
    let revision = if item.live() && h.rows.last() == Some(&Row::Message(i)) {
        s.timeline
            .viewport
            .revision(Page::Chat(id), h.rows.len() - 1, item.revision())
    } else {
        item.revision()
    };
    let body = memo(
        key.clone(),
        (
            revision,
            (width.to_bits(), s.inline_images.side()),
            s.prefs.generative,
            s.prefs.font_size.to_bits(),
            s.prefs.code_size.to_bits(),
            (
                s.prefs.compact,
                s.prefs.accent,
                ui::is_solid(),
                (item.kind == Kind::User).then(ui::today),
            ),
            c.can_change_history(),
            math::version(&key),
            &copies,
        ),
        || {
            math::collect(&key, || {
                render_message(Page::Chat(id), i, s, width, &copies)
            })
        },
    );
    if plan {
        return crate::plan::body(body);
    }
    // Playback updates separately from memoized Markdown and syntax layout.
    let mut message = col().w_full();
    if item.kind == Kind::User && !item.user_parts.is_empty() {
        message = message.child(row().w_full().justify_end().child(
            col().w_full().max_w(550.).child(crate::media::parts(
                s,
                &item.user_parts,
                &item.key,
                true,
            )),
        ));
    }
    message = message.child(body);
    if !item.questions.is_empty() {
        message = message.child(crate::requests::inline(s, i));
    }
    if item.kind == Kind::Reply {
        message = if h.is_final(i, c.turn_state.id.as_deref()) {
            message
                .hover_group_focus()
                .py(if s.prefs.compact { 4. } else { 9. })
                .gap(5.)
                .child(crate::history_actions::answer_actions(s, i, &copies))
        } else {
            message.py(if s.prefs.compact { 2. } else { 5. })
        };
    }
    if i + 1 == h.items.len()
        && item.kind == Kind::User
        && c.turn_state.id.as_deref() == Some(item.turn())
    {
        message = message.child(
            row()
                .h(33.)
                .center_y()
                .pl(27.)
                .child(work::progress(Activity::Think, "正在思考…")),
        );
    }
    message
}
