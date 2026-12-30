use crate::ChatId;
use crate::{Menu, State, rpc, ui::*};
use rune::{Color, El, Key, ScrollSpec, TextEdit, Tx, col, row};
use rune_theme_opencode::icons as ic;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Clone, Copy)]
pub enum Request {
    Stream(u64),
    Cancel,
    Occurrences(ChatId, u64),
}
impl Request {
    pub fn method(self) -> &'static str {
        match self {
            Self::Stream(_) => "thread/search/stream",
            Self::Cancel => "thread/search/stream/cancel",
            Self::Occurrences(..) => "thread/searchOccurrences",
        }
    }
}
#[derive(Default)]
pub struct Search {
    pub finding: bool,
    pub local: TextEdit,
    case: bool,
    matches: Vec<(usize, usize)>,
    pos: usize,
    target: Option<String>,
    revision: u64,
    query: TextEdit,
    title: TextEdit,
    path: TextEdit,
    archived: bool,
    results: Vec<(ChatId, String)>,
    seen: HashSet<ChatId>,
    selected: usize,
    stream: Option<u64>,
    cursor: Option<String>,
    focus: bool,
    due: Option<f64>,
    generation: u64,
}
fn cancel(s: &mut State) {
    if let Some(id) = s.search.stream.take()
        && s.rpc.ready
    {
        s.request(
            rpc::Request::Search(Request::Cancel),
            json!({"requestId":id}),
        );
    }
}
impl State {
    pub fn global_search(&mut self, query: String) {
        self.menu = Some(Menu::GlobalSearch);
        self.search.query = TextEdit::new(query);
        self.search.focus = true;
        run(self, false);
    }
}
fn run(s: &mut State, more: bool) {
    cancel(s);
    let q = &mut s.search;
    if !more {
        q.results.clear();
        q.seen.clear();
        q.selected = 0;
        q.cursor = None;
    }
    q.due = None;
    let term = q.query.text.trim();
    if term.is_empty() {
        return;
    }
    let id = s.rpc.serial + 1;
    q.stream = Some(id);
    let params = json!({"searchTerm":term,"limit":60,"cursor":q.cursor,"archived":q.archived,"sortKey":"recency_at"});
    s.request(rpc::Request::Search(Request::Stream(id)), params);
}
fn collect(s: &mut State, r: &Value) {
    for hit in r["data"].as_array().into_iter().flatten() {
        let t = &hit["thread"];
        let Some(thread) = t["id"].as_str() else {
            continue;
        };
        s.register(t);
        let id = s.sessions.threads[thread];
        if s.sessions[id].meta.deleted || !s.search.seen.insert(id) {
            continue;
        }
        s.sessions[id].meta.archived = s.search.archived;
        s.search
            .results
            .push((id, hit["snippet"].as_str().unwrap_or_default().into()));
    }
}
pub fn notify(s: &mut State, method: &str, p: &Value) {
    if method == "thread/search/partial"
        && s.search.stream.is_some()
        && p["requestId"].as_u64() == s.search.stream
    {
        collect(s, p);
    }
}
pub fn response(s: &mut State, req: Request, r: &Value) {
    match req {
        Request::Stream(serial) if s.search.stream == Some(serial) => {
            collect(s, r);
            s.search.cursor = r["nextCursor"].as_str().map(str::to_owned);
            s.search.stream = None;
        }
        Request::Occurrences(id, version)
            if id == s.sessions.active && version == s.search.generation =>
        {
            let hit = &r["data"][0];
            if let (Some(turn), Some(item)) = (hit["turnId"].as_str(), hit["itemId"].as_str()) {
                s.search.target = Some(format!("{turn}/{item}"));
            } else {
                s.toast("未找到可定位的消息");
            }
        }
        _ => (),
    }
}
pub fn failed(s: &mut State, req: Request, error: &Value) {
    match req {
        Request::Stream(serial) if s.search.stream == Some(serial) => s.search.stream = None,
        Request::Occurrences(id, v) if s.sessions.active == id && s.search.generation == v => (),
        _ => return,
    }
    s.notices
        .report(error["message"].as_str().unwrap_or("搜索失败"));
}
fn filtered(s: &State) -> Vec<usize> {
    let title = s.search.title.text.trim().to_lowercase();
    let path = s.search.path.text.trim().to_lowercase();
    s.search
        .results
        .iter()
        .enumerate()
        .filter_map(|(n, (id, _))| {
            let c = &s.sessions[*id];
            (!c.meta.deleted
                && (title.is_empty() || c.title().to_lowercase().contains(&title))
                && (path.is_empty()
                    || c.workspace
                        .project
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&path)))
            .then_some(n)
        })
        .collect()
}
fn choose(s: &mut State, n: usize, tx: &mut Tx) {
    let id = s.search.results[n].0;
    let term = s.search.query.text.trim().to_owned();
    cancel(s);
    s.select(id, tx);
    if s.sessions.active != id {
        return;
    }
    s.search.local = TextEdit::new(&term);
    s.search.finding = true;
    s.search.case = false;
    refresh(s);
    s.search.generation += 1;
    s.request(
        rpc::Request::Search(Request::Occurrences(id, s.search.generation)),
        json!({"threadId":s.current().meta.thread,"searchTerm":term,"limit":1}),
    );
}
pub fn global(s: &State) -> El {
    let q = &s.search;
    let query = search(&q.query, "global-text", "搜索全部会话正文…")
        .on_edit(|s: &mut State| &mut s.search.query)
        .on_input_change(|s: &mut State, tx| {
            cancel(s);
            s.search.results.clear();
            s.search.cursor = None;
            let due = tx.clock() + 0.18;
            s.search.due = Some(due);
            tx.wake_at(due);
        })
        .on_input_key(|s: &mut State, key, tx| {
            if s.search.query.is_composing() {
                return false;
            }
            let ids = filtered(s);
            let count = ids.len();
            if key.key == Key::Enter && s.search.due.is_some() {
                run(s, false);
                return true;
            }
            if count == 0 {
                return false;
            }
            match key.key {
                Key::Down => s.search.selected = (s.search.selected + 1) % count,
                Key::Up => s.search.selected = (s.search.selected + count - 1) % count,
                Key::Enter => {
                    choose(s, ids[s.search.selected.min(count - 1)], tx);
                    return true;
                }
                _ => return false,
            }
            tx.scroll_key_to(format!("search-result-{}", s.search.selected), 0.5);
            true
        });
    let filters = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(
            search(&q.title, "search-title", "筛选标题")
                .grow(1.)
                .shrink()
                .on_edit(|s: &mut State| &mut s.search.title)
                .on_input_change(|s: &mut State, _| s.search.selected = 0),
        )
        .child(
            search(&q.path, "search-path", "筛选项目路径")
                .grow(1.)
                .shrink()
                .on_edit(|s: &mut State| &mut s.search.path)
                .on_input_change(|s: &mut State, _| s.search.selected = 0),
        )
        .child(
            if q.archived {
                secondary("✓ 已归档")
                    .h(34.)
                    .px(10.)
                    .fill(accent().alpha(0.18))
                    .border(1., accent().alpha(0.42))
            } else {
                secondary("未归档").h(34.).px(10.)
            }
            .on_press(|s: &mut State| {
                s.search.archived = !s.search.archived;
                run(s, false);
            }),
        );
    let ids = filtered(s);
    let mut body = col()
        .w_full()
        .min_h(0.)
        .shrink()
        .max_h(340.)
        .scroll(ScrollSpec::default());
    if ids.is_empty() {
        body = body.child(
            label(
                if q.query.text.trim().is_empty() {
                    "输入正文关键词"
                } else if q.stream.is_some() || q.due.is_some() {
                    "正在搜索…"
                } else {
                    "没有匹配的对话"
                },
                13.,
                500.,
            )
            .padding(12.),
        );
    } else {
        body = body.child(col().w_full().virtual_rows(
            ids.len(),
            59.,
            |_: &State, n| format!("search-result-{n}").into(),
            move |s: &State, n| {
                let idx = ids[n];
                let (id, snippet) = &s.search.results[idx];
                col()
                    .h(59.)
                    .w_full()
                    .radius(9.)
                    .padding(7.)
                    .gap(3.)
                    .fill(Color::WHITE.alpha(if s.search.selected == n { 0.13 } else { 0. }))
                    .hover_fill(Color::WHITE.alpha(0.12))
                    .child(label(s.sessions[*id].title(), 14., 560.).truncate())
                    .child(excerpt(snippet, s.search.query.text.trim()))
                    .on_press(move |s: &mut State, tx: &mut Tx| choose(s, idx, tx))
            },
        ));
    }
    if q.cursor.is_some() && q.stream.is_none() {
        body = body.child(
            row().w_full().center().pt(4.).child(
                secondary("更多结果")
                    .h(30.)
                    .on_press(|s: &mut State| run(s, true)),
            ),
        );
    }
    col()
        .pin(Some(12.), Some(69.), Some(12.), Some(12.))
        .items_center()
        .child(
            floating_panel()
                .w_full()
                .max_w(590.)
                .shrink()
                .min_h(0.)
                .padding(12.)
                .gap(7.)
                .hit()
                .child(query)
                .child(filters)
                .child(body),
        )
}
fn matches(body: &str, term: &str, case: bool) -> Vec<std::ops::Range<usize>> {
    if term.is_empty() {
        return vec![];
    }
    if case {
        return body
            .match_indices(term)
            .map(|(i, m)| i..i + m.len())
            .collect();
    }
    let query = term.to_lowercase();
    let lower = body.to_lowercase();
    let mut result = Vec::new();
    let mut chars = body.char_indices().peekable();
    let mut at = 0;
    for (i, m) in lower.match_indices(&query) {
        while at < i {
            let Some((_, c)) = chars.next() else { break };
            at += c.to_lowercase().map(char::len_utf8).sum::<usize>();
        }
        let start = chars.peek().map_or(body.len(), |v| v.0);
        while at < i + m.len() {
            let Some((_, c)) = chars.next() else { break };
            at += c.to_lowercase().map(char::len_utf8).sum::<usize>();
        }
        let end = chars.peek().map_or(body.len(), |v| v.0);
        if end > start {
            result.push(start..end);
        }
    }
    result
}
fn context(body: &str, term: &str) -> String {
    let hit = matches(body, term, false).first().map_or(0, |r| r.start);
    let start = body[..hit]
        .char_indices()
        .rev()
        .nth(11)
        .map_or(0, |(i, _)| i);
    let mut line = String::new();
    if start > 0 {
        line.push('…');
    }
    line.extend(
        body[start..]
            .chars()
            .take(160)
            .map(|c| if c.is_whitespace() { ' ' } else { c }),
    );
    line
}
pub fn excerpt(body: &str, term: &str) -> El {
    let line = context(body, term);
    let spans = matches(&line, term, false);
    label(line, 12., 460.)
        .color(muted())
        .truncate()
        .highlight_texts(|_| {
            spans
                .iter()
                .map(|r| rune::text::TextHighlight::new(r.clone(), Color::srgba(0xf3cc5066)))
                .collect::<Vec<_>>()
        })
}
fn refresh(s: &mut State) {
    let q = &mut s.search;
    let h = &mut s.sessions.current_mut().history;
    let mut dirty = HashSet::new();
    for (i, _) in q.matches.drain(..) {
        dirty.insert(i);
    }
    if q.finding && !q.local.text.is_empty() {
        for (i, item) in h.items.iter().enumerate() {
            for span in matches(&item.body, &q.local.text, q.case) {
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
}
fn locate(s: &mut State, tx: &mut Tx) {
    let Some(&(i, _)) = s.search.matches.get(s.search.pos) else {
        return;
    };
    crate::timeline::jump(s, i, tx);
}
fn next(s: &mut State, back: bool, tx: &mut Tx) {
    let n = s.search.matches.len();
    if n == 0 {
        return;
    }
    let old = s.search.matches[s.search.pos].0;
    s.sessions.current_mut().history.invalidate(old);
    s.search.pos = (s.search.pos + if back { n - 1 } else { 1 }) % n;
    locate(s, tx);
}
pub fn open(s: &mut State, tx: &mut Tx) {
    s.search.finding = true;
    refresh(s);
    tx.focus("find-text", false);
}
pub fn close(s: &mut State, tx: &mut Tx) {
    s.search.finding = false;
    s.search.generation += 1;
    s.search.target = None;
    refresh(s);
    tx.focus("prompt", false);
}
pub fn switch(s: &mut State, id: ChatId) {
    if id != s.sessions.active {
        s.search.finding = false;
        s.search.generation += 1;
        s.search.target = None;
        refresh(s);
    }
}
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    if s.menu == Some(Menu::GlobalSearch) {
        if std::mem::take(&mut s.search.focus) {
            tx.focus("global-text", false);
            changed = true;
        }
        if s.search.due.is_some_and(|due| tx.clock() >= due) {
            run(s, false);
            changed = true;
        }
    } else {
        cancel(s);
        s.search.due = None;
    }
    if !s.search.finding {
        return changed;
    }
    if s.search.revision != s.current().history.generation() {
        refresh(s);
        changed = true;
    }
    if s.search.target.is_some() && !s.current().history.loading {
        let key = s.search.target.as_deref().unwrap();
        if let Some(pos) = s
            .search
            .matches
            .iter()
            .position(|&(i, _)| s.current().history.items[i].key == key)
        {
            s.search.pos = pos;
            s.search.target = None;
            locate(s, tx);
        } else if s.current().history.cursor.is_some() && !s.current().turn_state.failed {
            s.earlier();
        } else {
            s.search.target = None;
            locate(s, tx);
        }
        changed = true;
    }
    changed
}
pub fn highlight(s: &State, i: usize, body: &str) -> Option<El> {
    let q = &s.search;
    if !q.finding || q.local.text.is_empty() {
        return None;
    }
    let spans = matches(body, &q.local.text, q.case);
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
                        rune::text::TextHighlight::new(
                            r.clone(),
                            Color::srgba(if active == Some((i, r.start)) {
                                0xfc9635cb
                            } else {
                                0xf3cc5066
                            }),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
    )
}
pub fn bar(s: &State) -> El {
    let q = &s.search;
    let n = q.matches.len();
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
                    search(&q.local, "find-text", "查找对话")
                        .grow(1.)
                        .shrink()
                        .on_edit(|s: &mut State| &mut s.search.local)
                        .on_input_change(|s: &mut State, tx| {
                            s.search.target = None;
                            s.search.generation += 1;
                            refresh(s);
                            locate(s, tx);
                        })
                        .on_input_key(|s: &mut State, k, tx| {
                            if k.key != Key::Enter || s.search.local.is_composing() {
                                return false;
                            }
                            next(s, k.mods.shift, tx);
                            true
                        }),
                )
                .child(label(
                    format!("{} / {n}", if n > 0 { q.pos + 1 } else { 0 }),
                    12.,
                    480.,
                ))
                .child(
                    button("Aa")
                        .help("区分大小写")
                        .fill(Color::WHITE.alpha(if q.case { 0.2 } else { 0. }))
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.search.case = !s.search.case;
                            refresh(s);
                            locate(s, tx);
                        }),
                )
                .child(
                    icon_button(&ic::ARROW_UP, "上一个")
                        .on_press(|s: &mut State, tx: &mut Tx| next(s, true, tx)),
                )
                .child(
                    icon_button(&ic::ARROW_DOWN_TO_LINE, "下一个")
                        .on_press(|s: &mut State, tx: &mut Tx| next(s, false, tx)),
                )
                .child(icon_button(&ic::CLOSE, "关闭查找").on_press(close)),
        )
}
#[test]
fn unicode_case_and_offsets() {
    assert_eq!(matches("İ中文A", "中文a", false), vec![2..9]);
    assert!(matches("a", "A", true).is_empty());
}
#[test]
fn stale_partial_results_are_ignored() {
    let mut s = State::new();
    s.search.stream = Some(5);
    notify(
        &mut s,
        "thread/search/partial",
        &json!({"requestId":4,"data":[{"thread":{"id":"old"}}]}),
    );
    assert!(s.search.results.is_empty());
}
#[test]
fn context_shows_late_unicode_hits_and_keeps_highlight_ranges_valid() {
    let body = format!("{}\n通道 Rust 语言", "前文".repeat(200));
    let line = context(&body, "RUST");
    assert!(line.starts_with('…'));
    assert_eq!(&line[matches(&line, "rust", false)[0].clone()], "Rust");
}
