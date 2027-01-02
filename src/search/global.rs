use super::*;

fn cancel(s: &mut State) {
    if let Some(id) = s.search.global.stream.take()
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
        self.search.global.query = TextEdit::new(query);
        self.search.global.focus = true;
        run(self, false);
    }
}
fn run(s: &mut State, more: bool) {
    cancel(s);
    let q = &mut s.search.global;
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
        if s.sessions[id].meta.deleted || !s.search.global.seen.insert(id) {
            continue;
        }
        s.sessions[id].meta.archived = s.search.global.archived;
        s.search
            .global
            .results
            .push((id, hit["snippet"].as_str().unwrap_or_default().into()));
    }
}
pub fn notify(s: &mut State, method: &str, p: &Value) {
    if method == "thread/search/partial"
        && s.search.global.stream.is_some()
        && p["requestId"].as_u64() == s.search.global.stream
    {
        collect(s, p);
    }
}
pub fn response(s: &mut State, req: Request, r: &Value) {
    match req {
        Request::Stream(serial) if s.search.global.stream == Some(serial) => {
            collect(s, r);
            let q = &mut s.search.global;
            q.cursor = r["nextCursor"]
                .as_str()
                .filter(|&next| Some(next) != q.cursor.as_deref())
                .map(str::to_owned);
            q.stream = None;
            continue_filter(s);
        }
        Request::Occurrences(id, version)
            if id == s.sessions.active && version == s.search.local.query_id =>
        {
            earlier::response(s, r);
        }
        _ => (),
    }
}
pub fn failed(s: &mut State, req: Request, error: &Value) {
    match req {
        Request::Stream(serial) if s.search.global.stream == Some(serial) => {
            s.search.global.stream = None
        }
        Request::Occurrences(id, v) if s.sessions.active == id && s.search.local.query_id == v => {
            earlier::failed(s);
        }
        _ => return,
    }
    s.notices.report_from(
        req.method(),
        error["message"].as_str().unwrap_or("搜索失败"),
    );
}
fn continue_filter(s: &mut State) {
    let q = &s.search.global;
    if s.menu == Some(Menu::GlobalSearch)
        && q.cursor.is_some()
        && q.stream.is_none()
        && (!q.path.text.trim().is_empty() || !q.title.text.trim().is_empty())
        && filtered(s).is_empty()
    {
        run(s, true);
    }
}
fn filter_changed(s: &mut State, _: &mut Tx) {
    s.search.global.selected = 0;
    continue_filter(s);
}
fn filtered(s: &State) -> Vec<usize> {
    let title = s.search.global.title.text.trim().to_lowercase();
    let path = s.search.global.path.text.trim().to_lowercase();
    s.search
        .global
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
    let id = s.search.global.results[n].0;
    let term = s.search.global.query.text.trim().to_owned();
    cancel(s);
    s.select(id, tx);
    if s.sessions.active != id {
        return;
    }
    s.search.local.query = TextEdit::new(&term);
    s.search.local.case = false;
    local::begin(s, tx);
    earlier::schedule(s, tx, true);
}
fn clean_path(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_owned()
    }
}

fn project_label(s: &State, id: ChatId) -> (String, String) {
    let path = clean_path(&s.sessions[id].workspace.project);
    let named = crate::sidebar::project_name(s, id);
    if !named.is_empty() {
        return (named, path);
    }
    if path.is_empty() {
        return ("无项目".into(), String::new());
    }
    let short = std::path::Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| path.clone());
    (short, path)
}

pub fn global(s: &State) -> El {
    let q = &s.search.global;
    let header = row()
        .key("global-search-header")
        .w_full()
        .center_y()
        .gap(8.)
        .px(4.)
        .child(label("全局搜索", 14.5, 610.).grow(1.))
        .child(keycap("Esc"))
        .child(
            icon_button(&ic::CLOSE, "关闭全局搜索")
                .key("global-search-close")
                .size(28., 28.)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    cancel(s);
                    s.menu = None;
                    tx.focus("prompt", false);
                }),
        );
    let query = search(&q.query, "global-text", "搜索全部会话正文…")
        .on_edit(|s: &mut State| &mut s.search.global.query)
        .on_input_change(|s: &mut State, tx| {
            cancel(s);
            s.search.global.results.clear();
            s.search.global.cursor = None;
            let due = tx.clock() + 0.18;
            s.search.global.due = Some(due);
            tx.wake_at(due);
        })
        .on_input_key(|s: &mut State, key, tx| {
            if s.search.global.query.is_composing() {
                return false;
            }
            let ids = filtered(s);
            let count = ids.len();
            if key.key == Key::Enter && s.search.global.due.is_some() {
                run(s, false);
                return true;
            }
            if count == 0 {
                return false;
            }
            match key.key {
                Key::Down => s.search.global.selected = (s.search.global.selected + 1) % count,
                Key::Up => {
                    s.search.global.selected = (s.search.global.selected + count - 1) % count
                }
                Key::Enter => {
                    choose(s, ids[s.search.global.selected.min(count - 1)], tx);
                    return true;
                }
                _ => return false,
            }
            tx.scroll_key_to(format!("search-result-{}", s.search.global.selected), 0.5);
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
                .on_edit(|s: &mut State| &mut s.search.global.title)
                .on_input_change(filter_changed),
        )
        .child(
            search(&q.path, "search-path", "筛选项目路径")
                .grow(1.)
                .shrink()
                .on_edit(|s: &mut State| &mut s.search.global.path)
                .on_input_change(filter_changed),
        )
        .child(segmented(
            segments(
                "search-archived",
                &["未归档", "已归档"],
                usize::from(q.archived),
                136.,
            )
            .on_pick(|s: &mut State, index, _| {
                let archived = index == 1;
                if s.search.global.archived != archived {
                    s.search.global.archived = archived;
                    run(s, false);
                }
            }),
        ));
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
                } else if q.cursor.is_some() {
                    "已搜索的会话中暂无匹配"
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
            79.,
            |_: &State, n| format!("search-result-{n}").into(),
            move |s: &State, n| {
                let idx = ids[n];
                let (id, snippet) = &s.search.global.results[idx];
                let (proj, full_path) = project_label(s, *id);
                let mut proj_el = label(proj, 12., 480.)
                    .min_w(0.)
                    .shrink()
                    .truncate()
                    .grow(1.)
                    .color(muted());
                if !full_path.is_empty() {
                    proj_el = proj_el.help(full_path);
                }
                col()
                    .h(79.)
                    .w_full()
                    .radius(9.)
                    .padding(7.)
                    .gap(3.)
                    .fill(Color::WHITE.alpha(if s.search.global.selected == n {
                        0.13
                    } else {
                        0.
                    }))
                    .hover_fill(Color::WHITE.alpha(0.12))
                    .child(label(s.sessions[*id].title(), 14., 560.).truncate())
                    .child(row().center_y().gap(8.).child(proj_el).children(
                        chrono::DateTime::from_timestamp(s.sessions[*id].meta.updated, 0).map(
                            |at| {
                                label(
                                    at.with_timezone(&chrono::Local)
                                        .format("%Y-%m-%d %H:%M")
                                        .to_string(),
                                    12.,
                                    450.,
                                )
                                .color(muted())
                            },
                        ),
                    ))
                    .child(excerpt(snippet, s.search.global.query.text.trim()))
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
    panel_layer(col())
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
                .child(header)
                .child(divider())
                .child(query)
                .child(filters)
                .child(body),
        )
}
pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    if s.menu == Some(Menu::GlobalSearch) {
        if std::mem::take(&mut s.search.global.focus) {
            tx.focus("global-text", false);
            changed = true;
        }
        if s.search.global.due.is_some_and(|due| tx.clock() >= due) {
            run(s, false);
            changed = true;
        }
    } else {
        cancel(s);
        s.search.global.due = None;
    }
    changed
}
