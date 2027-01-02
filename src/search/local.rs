use super::*;

pub(super) fn refresh(s: &mut State) {
    let q = &mut s.search.local;
    let h = &mut s.sessions.current_mut().history;
    q.earlier.hits.retain(|(key, _)| h.index_of(key).is_none());
    let mut dirty = HashSet::new();
    for (i, _) in q.matches.drain(..) {
        dirty.insert(i);
    }
    if q.finding && !q.query.text.is_empty() {
        for (i, item) in h.items.iter().enumerate() {
            for span in matches(&item.body, &q.query.text, q.case) {
                q.matches.push((i, span.start));
                dirty.insert(i);
            }
        }
    }
    for i in dirty {
        if let Some(item) = h.items.get_mut(i) {
            item.invalidate();
        }
    }
    q.revision = h.generation();
    q.pos = 0;
    q.selected = None;
    q.source_row = None;
}
fn locate(s: &mut State, tx: &mut Tx) {
    let Some(&(i, start)) = s.search.local.matches.get(s.search.local.pos) else {
        return;
    };
    let key = s.current().history.items[i].key.clone();
    s.search.local.selected = Some((key, start));
    s.search.local.source_row = None;
    crate::timeline::jump(s, i, mark(i, start), tx);
}
pub(super) fn next(s: &mut State, back: bool, tx: &mut Tx) {
    let q = &mut s.search.local;
    let older = q.earlier.hits.len();
    let n = older + q.matches.len();
    if n == 0 || q.target.is_some() {
        return;
    }
    let pos = if q.matches.is_empty() {
        if back { older - 1 } else { 0 }
    } else {
        (older + q.pos + if back { n - 1 } else { 1 }) % n
    };
    q.generation += 1;
    if pos < older {
        q.target = Some(q.earlier.hits[pos].clone());
        tx.request_poll();
        return;
    }
    let old = q.matches[q.pos].0;
    q.pos = pos - older;
    s.sessions.current_mut().history.invalidate(old);
    locate(s, tx);
}
pub(super) fn begin(s: &mut State, tx: &mut Tx) {
    crate::workbench::reveal_conversation(s, tx);
    s.search.local.generation += 1;
    s.search.local.finding = true;
    refresh(s);
    tx.focus("find-text", false);
}
pub fn open(s: &mut State, tx: &mut Tx) {
    begin(s, tx);
    earlier::schedule(s, tx, false);
    locate(s, tx);
}
pub fn close(s: &mut State, tx: &mut Tx) {
    s.search.local.finding = false;
    s.search.local.generation += 1;
    earlier::reset(s);
    refresh(s);
    tx.focus("prompt", false);
}
pub fn switch(s: &mut State, id: ChatId) {
    if id != s.sessions.active {
        s.search.local.finding = false;
        s.search.local.generation += 1;
        earlier::reset(s);
        refresh(s);
    }
}
pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    if !s.search.local.finding {
        return changed;
    }
    changed |= earlier::poll(s, tx);
    if s.search.local.revision != s.current().history.generation() {
        let selected = s.search.local.selected.take();
        let source = s.search.local.source_row.take();
        refresh(s);
        if let Some((key, start)) = selected
            && let Some(i) = s.current().history.index_of(&key)
            && let Ok(pos) = s.search.local.matches.binary_search(&(i, start))
        {
            s.search.local.pos = pos;
            s.search.local.selected = Some((key, start));
            s.search.local.source_row = source;
        }
        changed = true;
    }
    if let Some((key, ordinal)) = &s.search.local.target
        && !s.current().history.loading
    {
        let h = &s.current().history;
        if let Some(i) = h.index_of(key) {
            let pos = s.search.local.matches.partition_point(|&(row, _)| row < i) + ordinal;
            let q = &mut s.search.local;
            q.target = None;
            if q.matches.get(pos).is_some_and(|&(row, _)| row == i) {
                if let Some(&(old, _)) = q.matches.get(q.pos) {
                    s.sessions.current_mut().history.invalidate(old);
                }
                q.pos = pos;
                locate(s, tx);
            } else {
                s.toast("历史消息已更新，请重新查找");
            }
        } else if h.cursor.is_some() && !s.current().turn_state.failed && s.rpc.ready {
            s.earlier();
        } else {
            s.search.local.target = None;
            s.toast("无法加载对应的历史消息");
        }
        changed = true;
    }
    changed
}
fn mark(i: usize, start: usize) -> String {
    format!("find-{i}-{start}")
}

// A link destination or a rendered diagram may have no visible text span.
pub fn source_match(s: &State) -> El {
    let q = &s.search.local;
    let (i, start) = q.matches[q.pos];
    let body = &s.current().history.items[i].body;
    let from = body.floor_char_boundary(start.saturating_sub(100));
    let Some(span) = matches(body, &q.query.text, q.case)
        .into_iter()
        .find(|r| r.start == start)
    else {
        return rune::el();
    };
    let to = body.ceil_char_boundary((span.end + 100).min(body.len()));
    let key = format!("source-{}", mark(i, start));
    inline_panel()
        .w_full()
        .padding(10.)
        .gap(4.)
        .child(label("源码匹配", 12., 500.).color(muted()))
        .child(
            label(&body[from..to], s.prefs.font_size, 450.)
                .wrap_anywhere()
                .selectable(true)
                .highlight_texts(|_| {
                    vec![
                        rune::text::TextHighlight::new(
                            start - from..span.end - from,
                            Color::srgba(0xfc9635cb),
                        )
                        .key(&key),
                    ]
                }),
        )
}

pub fn markdown(s: &State, i: usize, body: &str, md: rune_kit::Markdown) -> rune_kit::Markdown {
    use rune_kit::markdown::Highlight;
    let q = &s.search.local;
    if !q.finding || q.query.text.is_empty() {
        return md;
    }
    let active = q.matches.get(q.pos).copied();
    md.highlights(
        matches(body, &q.query.text, q.case)
            .into_iter()
            .map(|span| {
                let current = active == Some((i, span.start));
                let style = Highlight::new()
                    .current_match(current)
                    .key(mark(i, span.start));
                (vec![span], style)
            }),
    )
}

pub fn highlight(s: &State, i: usize, body: &str) -> Option<El> {
    let q = &s.search.local;
    if !q.finding || q.query.text.is_empty() {
        return None;
    }
    let spans = matches(body, &q.query.text, q.case);
    if spans.is_empty() {
        return None;
    }
    let active = q.matches.get(q.pos).copied();
    Some(
        label(body, s.prefs.font_size, 450.)
            .wrap_anywhere()
            .selectable(true)
            .highlight_texts(|_| {
                spans
                    .iter()
                    .map(|r| {
                        let hit = rune::text::TextHighlight::new(
                            r.clone(),
                            Color::srgba(if active == Some((i, r.start)) {
                                0xfc9635cb
                            } else {
                                0xf3cc5066
                            }),
                        );
                        if active == Some((i, r.start)) {
                            hit.key(mark(i, r.start))
                        } else {
                            hit
                        }
                    })
                    .collect::<Vec<_>>()
            }),
    )
}
pub fn bar(s: &State) -> El {
    let q = &s.search.local;
    let older = q.earlier.hits.len();
    let n = q.matches.len() + older;
    let partial = s.current().history.cursor.is_some()
        || !s.current().history.loaded && s.current().meta.thread.is_some();
    floating_panel()
        .pin(None, Some(47.), Some(16.), None)
        .w(384.)
        .padding(6.)
        .radius(12.)
        .hit()
        .child(
            row()
                .w_full()
                .center_y()
                .gap(4.)
                .child(
                    search(&q.query, "find-text", "查找对话")
                        .grow(1.)
                        .shrink()
                        .on_edit(|s: &mut State| &mut s.search.local.query)
                        .on_input_change(|s: &mut State, tx| {
                            open(s, tx);
                        })
                        .on_input_key(|s: &mut State, k, tx| {
                            if k.key != Key::Enter || s.search.local.query.is_composing() {
                                return false;
                            }
                            next(s, k.mods.shift, tx);
                            true
                        }),
                )
                .child(label(
                    format!(
                        "{} / {n}",
                        if q.matches.is_empty() {
                            0
                        } else {
                            older + q.pos + 1
                        }
                    ),
                    12.,
                    480.,
                ))
                .child({
                    let toggle = ghost("Aa")
                        .key("find-case")
                        .px(6.)
                        .help("区分大小写")
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.search.local.case = !s.search.local.case;
                            open(s, tx);
                        });
                    if q.case {
                        toggle
                            .fill(accent().alpha(0.18))
                            .border(1., accent().alpha(0.45))
                    } else {
                        toggle
                    }
                })
                .child(
                    icon_button(&ic::ARROW_UP, "上一个")
                        .on_press(|s: &mut State, tx: &mut Tx| next(s, true, tx)),
                )
                .child(
                    icon_button(&ic::CHEVRON_DOWN, "下一个")
                        .on_press(|s: &mut State, tx: &mut Tx| next(s, false, tx)),
                )
                .child(icon_button(&ic::CLOSE, "关闭查找").on_press(close)),
        )
        .children((partial && !q.query.text.is_empty()).then(|| {
            row()
                .center_y()
                .gap(6.)
                .px(6.)
                .child(
                    label(
                        if q.target.is_some() {
                            "正在定位历史消息…"
                        } else {
                            q.earlier.status()
                        },
                        12.,
                        460.,
                    )
                    .color(muted())
                    .shrink(),
                )
                .child(rune::el().grow(1.))
                .children((older > 0 && q.target.is_none()).then(|| {
                    ghost(&format!("更早的 {older} 处"))
                        .key("find-earlier")
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let q = &mut s.search.local;
                            q.target = q.earlier.hits.last().cloned();
                            q.generation += 1;
                            tx.request_poll();
                        })
                }))
        }))
}
