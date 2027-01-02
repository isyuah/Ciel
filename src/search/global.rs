use super::*;

fn cancel(s: &mut State) {
    for index in 0..2 {
        if let Some(id) = s.search.global.sources[index].stream.take()
            && s.rpc.ready
        {
            s.request(
                rpc::Request::Search(Request::Cancel),
                json!({"requestId":id}),
            );
        }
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
    if !more {
        cancel(s);
        s.search.global.clear_results();
    }
    s.search.global.due = None;
    for index in 0..2 {
        let q = &mut s.search.global;
        if q.scope != 2 && q.scope != index {
            continue;
        }
        let page = &mut q.sources[index];
        let term = q.query.text.trim();
        if term.is_empty() || page.stream.is_some() || (more && page.cursor.is_none()) {
            continue;
        }
        let id = s.rpc.serial + 1;
        page.stream = Some(id);
        let params = json!({"searchTerm":term,"limit":60,"cursor":page.cursor,"archived":index==1,"sortKey":"recency_at"});
        s.request(rpc::Request::Search(Request::Stream(id)), params);
    }
}
fn collect(s: &mut State, r: &Value, source: usize, partial: bool) {
    for hit in r["data"].as_array().into_iter().flatten() {
        let t = &hit["thread"];
        let Some(thread) = t["id"].as_str() else {
            continue;
        };
        s.register(t);
        let id = s.sessions.threads[thread];
        let q = &mut s.search.global;
        if s.sessions[id].meta.deleted {
            continue;
        }
        if q.snippets.contains_key(&id) {
            if partial {
                continue;
            }
            // A thread can be archived while the two streams are in flight.
            let other = &mut q.sources[1 - source].partial;
            let Some(index) = other.iter().position(|entry| *entry == id) else {
                continue;
            };
            other.remove(index);
        }
        s.sessions[id].meta.archived = source == 1;
        q.snippets
            .insert(id, hit["snippet"].as_str().unwrap_or_default().into());
        if partial {
            q.sources[source].partial.push(id);
        } else {
            q.results.push(id);
        }
    }
}
pub fn notify(s: &mut State, method: &str, p: &Value) {
    if method == "thread/search/partial"
        && let Some(index) = p["requestId"]
            .as_u64()
            .and_then(|id| s.search.global.source(id))
    {
        collect(s, p, index, true);
    }
}
pub fn response(s: &mut State, req: Request, r: &Value) {
    match req {
        Request::Stream(serial) => {
            let Some(index) = s.search.global.source(serial) else {
                return;
            };
            // The final page determines membership, order and snippet text.
            s.search.global.discard_partial(index);
            collect(s, r, index, false);
            let q = &mut s.search.global;
            let page = &mut q.sources[index];
            page.cursor = r["nextCursor"]
                .as_str()
                .filter(|next| page.visited.insert((*next).to_owned()))
                .map(str::to_owned);
            page.stream = None;
            if q.scope == 2 && !q.busy() {
                q.results
                    .sort_by_key(|id| std::cmp::Reverse(s.sessions[*id].meta.updated));
            }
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
        Request::Stream(serial) => {
            let Some(index) = s.search.global.source(serial) else {
                return;
            };
            s.search.global.discard_partial(index);
            s.search.global.sources[index].stream = None;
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
        && q.more()
        && !q.busy()
        && (q.project.is_some()
            || !q.path.text.trim().is_empty()
            || !q.title.text.trim().is_empty())
        && filtered(s).is_empty()
    {
        run(s, true);
    }
}
fn filter_changed(s: &mut State, _: &mut Tx) {
    s.search.global.selected = None;
    continue_filter(s);
}
fn filtered(s: &State) -> Vec<ChatId> {
    let q = &s.search.global;
    let title = q.title.text.trim().to_lowercase();
    let path = q.path.text.trim().to_lowercase();
    q.results
        .iter()
        .chain(q.sources.iter().flat_map(|page| &page.partial))
        .copied()
        .filter(|id| {
            let c = &s.sessions[*id];
            !c.meta.deleted
                && q.project
                    .as_ref()
                    .is_none_or(|p| crate::sidebar::same_path(p, &c.workspace.project))
                && (title.is_empty() || c.title().to_lowercase().contains(&title))
                && (path.is_empty()
                    || c.workspace
                        .project
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&path))
        })
        .collect()
}
fn choose(s: &mut State, id: ChatId, tx: &mut Tx) {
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
    let ids = filtered(s);
    let suffix = if q.more() || q.busy() { "+" } else { "" };
    let header = row()
        .key("global-search-header")
        .w_full()
        .center_y()
        .gap(8.)
        .px(4.)
        .child(label("全局搜索", 14.5, 610.).grow(1.))
        .child(badge(
            format!("{}{} 条结果", ids.len(), suffix),
            Tone::Neutral,
        ))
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
            s.search.global.clear_results();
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
            let selected = s
                .search
                .global
                .selected
                .and_then(|id| ids.iter().position(|candidate| *candidate == id))
                .unwrap_or(0);
            let next = match key.key {
                Key::Down => (selected + 1) % count,
                Key::Up => (selected + count - 1) % count,
                Key::Enter => {
                    choose(s, ids[selected], tx);
                    return true;
                }
                _ => return false,
            };
            s.search.global.selected = Some(ids[next]);
            tx.scroll_key_to(format!("search-result-{}", ids[next]), 0.5);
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
                &["未归档", "已归档", "全部"],
                q.scope,
                190.,
            )
            .on_pick(|s: &mut State, index, _| {
                if s.search.global.scope != index {
                    s.search.global.scope = index;
                    run(s, false);
                }
            }),
        ));
    let name = q
        .project
        .as_deref()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("所有项目");
    let mut project = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(
            secondary(name)
                .key("search-project")
                .max_w(190.)
                .on_press(|s: &mut State| s.search.global.projects_open ^= true),
        )
        .child(
            label(
                q.project.as_deref().map(clean_path).unwrap_or_default(),
                12.,
                460.,
            )
            .shrink()
            .min_w(0.)
            .truncate()
            .color(muted()),
        );
    if q.projects_open {
        let projects: std::collections::BTreeSet<_> = s
            .sessions
            .iter()
            .map(|c| &c.workspace.project)
            .chain(&s.prefs.folders)
            .filter(|p| p.is_absolute())
            .cloned()
            .collect();
        let projects = std::iter::once(None)
            .chain(projects.into_iter().map(Some))
            .collect::<Vec<_>>();
        project = col().w_full().gap(4.).child(project).child(
            inset(col())
                .w_full()
                .max_h(150.)
                .scroll(ScrollSpec::default())
                .child(col().w_full().virtual_rows(
                    projects.len(),
                    32.,
                    |_: &State, i| format!("project-choice-{i}").into(),
                    move |_: &State, i| {
                        let value = projects[i].clone();
                        ghost(
                            &value
                                .as_deref()
                                .map(clean_path)
                                .unwrap_or_else(|| "所有项目".into()),
                        )
                        .h(32.)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.search.global.project = value.clone();
                            s.search.global.projects_open = false;
                            filter_changed(s, tx);
                        })
                    },
                )),
        );
    }
    let mut body = col()
        .w_full()
        .min_h(0.)
        .shrink()
        .max_h(340.)
        .key("global-results")
        .scroll(ScrollSpec::default())
        .on_scroll_offset_state(|s: &mut State, pos, tx| {
            let q = &mut s.search.global;
            if q.paging.approaching_end(pos) && !q.busy() && q.more() {
                run(s, true);
            } else {
                tx.live_only();
            }
        });
    if ids.is_empty() {
        body = body.child(
            label(
                if q.query.text.trim().is_empty() {
                    "输入正文关键词"
                } else if q.busy() || q.due.is_some() {
                    "正在搜索…"
                } else if q.more() {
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
        let selected = q.selected.filter(|id| ids.contains(id)).unwrap_or(ids[0]);
        let ids = std::rc::Rc::<[ChatId]>::from(ids);
        let keys = ids.clone();
        body = body.child(col().w_full().virtual_rows(
            ids.len(),
            79.,
            move |_: &State, n| format!("search-result-{}", keys[n]).into(),
            move |s: &State, n| {
                let id = ids[n];
                let snippet = &s.search.global.snippets[&id];
                let (proj, full_path) = project_label(s, id);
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
                    .fill(Color::WHITE.alpha(if selected == id { 0.13 } else { 0. }))
                    .hover_fill(Color::WHITE.alpha(0.12))
                    .child(label(s.sessions[id].title(), 14., 560.).truncate())
                    .child(
                        row()
                            .center_y()
                            .gap(8.)
                            .children(
                                s.sessions[id]
                                    .meta
                                    .archived
                                    .then(|| badge("已归档", Tone::Neutral)),
                            )
                            .child(proj_el)
                            .children(
                                chrono::DateTime::from_timestamp(s.sessions[id].meta.updated, 0)
                                    .map(|at| {
                                        label(
                                            at.with_timezone(&chrono::Local)
                                                .format("%Y-%m-%d %H:%M")
                                                .to_string(),
                                            12.,
                                            450.,
                                        )
                                        .color(muted())
                                    }),
                            ),
                    )
                    .child(excerpt(snippet, s.search.global.query.text.trim()))
                    .on_press(move |s: &mut State, tx: &mut Tx| choose(s, id, tx))
            },
        ));
    }
    if q.more() && !q.busy() {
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
                .child(project)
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

#[test]
fn display_paths_preserve_network_shares_and_strip_windows_extended_prefixes() {
    for (raw, expected) in [
        (r"E:\Proj\Ciel", r"E:\Proj\Ciel"),
        (r"\\?\E:\Proj\Ciel", r"E:\Proj\Ciel"),
        (r"\\?\UNC\host\share\Ciel", r"\\host\share\Ciel"),
        ("/home/user/Ciel", "/home/user/Ciel"),
    ] {
        assert_eq!(clean_path(std::path::Path::new(raw)), expected);
    }
}
