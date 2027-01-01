use super::*;
use crate::{
    items::{Detail, Item},
    ui::*,
};
use rune::{El, TextStyle, col, el, row};
use rune_theme_opencode::{icons as ic, kit};
use serde_json::json;
use std::time::{Duration, Instant};

pub(super) mod records;

#[derive(Default)]
pub(super) struct Jobs {
    running: Vec<Job>,
    pages: Vec<Job>,
    busy: bool,
    error: Option<String>,
    due: Option<Instant>,
    selected: Option<String>,
    records: records::Filter,
    selection: Option<String>,
    pub(super) find: Option<LogFind>,
}

#[derive(Default)]
pub(super) struct LogFind {
    pub query: find::Query,
    revision: Option<(u64, u64)>,
    matches: Vec<rune_kit::AnsiMatch>,
}

impl Jobs {
    pub(super) fn command<'a>(&self, s: &'a State, chat: ChatId) -> Option<&'a Item> {
        let h = &s.sessions[chat].history;
        let item = &h.items[h.index_of(self.selected.as_ref()?)?];
        matches!(item.detail, Detail::Command(_)).then_some(item)
    }
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    item_id: String,
    process_id: String,
    command: String,
    cwd: String,
}

pub fn show(s: &mut State, tx: &mut Tx) {
    reveal(s, tx);
    choose(s, None);
    tx.focus("terminal-commands", false);
    refresh(s);
}

pub fn show_output(s: &mut State, key: &str, tx: &mut Tx) {
    reveal(s, tx);
    choose(s, Some(key.to_owned()));
    tx.focus("agent-output", false);
}

fn reveal(s: &mut State, tx: &mut Tx) {
    if s.settings {
        s.toggle_settings();
    }
    s.menu = None;
    let panel = s.workbench.panels.entry(s.sessions.active).or_default();
    panel.files.maximized = false;
    panel.term.open = true;
    panel.activity = true;
    mark_changed(s, tx);
}

fn refresh(s: &mut State) {
    let chat = s.sessions.active;
    let jobs = &mut s.workbench.panels.get_mut(&chat).unwrap().jobs;
    if jobs.busy || !s.rpc.ready {
        return;
    }
    jobs.error = None;
    jobs.due = None;
    jobs.pages.clear();
    page(s, chat, None);
}
fn page(s: &mut State, chat: ChatId, cursor: Option<&str>) {
    let Some(thread) = s.sessions[chat].meta.thread.as_deref() else {
        return;
    };
    let params = json!({"threadId":thread,"limit":100,"cursor":cursor});
    s.workbench.panels.get_mut(&chat).unwrap().jobs.busy = true;
    s.request(rpc::Request::Workbench(Request::List(chat)), params);
}

pub(super) fn response(s: &mut State, chat: ChatId, req: Request, r: &Value) {
    let Some(panel) = s.workbench.panels.get_mut(&chat) else {
        return;
    };
    let jobs = &mut panel.jobs;
    if matches!(req, Request::List(_)) {
        let Ok(rows) = serde_json::from_value::<Vec<Job>>(r["data"].clone()) else {
            failed(s, chat, "后台进程列表格式错误");
            return;
        };
        jobs.pages.extend(rows);
        if let Some(cursor) = r["nextCursor"].as_str() {
            page(s, chat, Some(cursor));
            return;
        }
        jobs.running = std::mem::take(&mut jobs.pages);
        jobs.busy = false;
        jobs.due = Some(Instant::now() + Duration::from_secs(4));
    } else {
        if matches!(req, Request::Terminate(_)) && r["terminated"] == false {
            s.toast("该进程已结束");
        }
        page(s, chat, None);
    }
}
pub(super) fn failed(s: &mut State, chat: ChatId, message: &str) {
    if let Some(panel) = s.workbench.panels.get_mut(&chat) {
        panel.jobs.busy = false;
        panel.jobs.error = Some(message.to_owned());
        panel.jobs.due = None;
        panel.jobs.pages.clear();
    }
}
pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let chat = s.sessions.active;
    let Some(panel) = s.workbench.panel(chat) else {
        return false;
    };
    if !panel.activity || s.settings || !tx.window_visible() {
        return false;
    }
    let changed = panel.jobs.command(s, chat).is_none() && records::poll(s);
    let jobs = &s.workbench.panels[&chat].jobs;
    if !s.rpc.ready || jobs.busy || jobs.error.is_some() || s.current().meta.thread.is_none() {
        return changed;
    }
    if let Some(delay) = jobs
        .due
        .and_then(|due| due.checked_duration_since(Instant::now()))
    {
        tx.wake_after(delay);
        return changed;
    }
    refresh(s);
    true
}
fn stop(s: &mut State, process: Option<&str>) {
    let chat = s.sessions.active;
    let jobs = &mut s.workbench.panels.get_mut(&chat).unwrap().jobs;
    if jobs.busy {
        return;
    }
    let Some(thread) = s.sessions[chat].meta.thread.as_ref() else {
        return;
    };
    let (req, params) = match process {
        Some(id) => (
            Request::Terminate(chat),
            json!({"threadId":thread,"processId":id}),
        ),
        None => (Request::Clean(chat), json!({"threadId":thread})),
    };
    jobs.busy = true;
    jobs.error = None;
    s.request(rpc::Request::Workbench(req), params);
}

pub(super) fn view(s: &State, jobs: &Jobs) -> El {
    if let Some(item) = jobs.command(s, s.sessions.active) {
        return output(s, item, jobs);
    }
    let mut list = col()
        .key("agent-command-list")
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .gap(3.)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        });
    if !jobs.records.active() {
        list = background(s, jobs, list);
    }
    records::view(s, &jobs.records, list)
}

fn background(s: &State, jobs: &Jobs, mut list: El) -> El {
    let history = &s.current().history;
    let mut header = row()
        .key("jobs-header")
        .w_full()
        .center_y()
        .gap(5.)
        .h(31.)
        .child(label(
            format!("后台进程  {}", jobs.running.len()),
            12.,
            560.,
        ))
        .child(el().grow(1.));
    if !jobs.busy && !jobs.running.is_empty() {
        header = header.child(
            danger("结束全部后台进程")
                .key("jobs-clean")
                .h(26.)
                .on_press(|s: &mut State| stop(s, None)),
        );
    }
    header = header.child(
        icon_button(&ic::REFRESH, "刷新后台进程")
            .size(26., 26.)
            .key("jobs-refresh")
            .on_press(refresh),
    );
    list = list.child(header);
    if let Some(error) = &jobs.error {
        list = list.child(
            label(error, 12., 480.)
                .key("jobs-error")
                .color(muted())
                .wrap_anywhere(),
        );
    }
    if !s.rpc.ready {
        list = list.child(
            label("Codex 已断开", 12., 480.)
                .key("jobs-disconnected")
                .color(muted()),
        );
    }
    for job in &jobs.running {
        let pid = job.process_id.clone();
        let mut entry = row()
            .key(format!("job-{pid}"))
            .w_full()
            .center_y()
            .gap(5.)
            .h(32.)
            .child(
                label(&job.command, 12., 500.)
                    .grow(1.)
                    .shrink()
                    .truncate()
                    .help(format!("{}\n{}", job.command, job.cwd)),
            );
        if let Some(item) = history.items.iter().rev().find(|i| {
            i.key
                .split_once('/')
                .is_some_and(|(_, id)| id == job.item_id)
                && matches!(i.detail, Detail::Command(_))
        }) {
            let key = item.key.clone();
            entry = entry.child(
                ghost("输出")
                    .key(format!("job-output-{pid}"))
                    .h(26.)
                    .on_press(move |s: &mut State, tx: &mut Tx| show_output(s, &key, tx)),
            );
        }
        if !jobs.busy {
            entry = entry.child(
                icon_button(&ic::STOP, "结束后台进程")
                    .key(format!("terminate-{pid}"))
                    .size(25., 25.)
                    .on_press(move |s: &mut State| stop(s, Some(&pid))),
            );
        }
        list = list.child(entry);
    }
    list
}
fn choose(s: &mut State, key: Option<String>) {
    let jobs = &mut s.workbench.panels.get_mut(&s.sessions.active).unwrap().jobs;
    jobs.selected = key;
    jobs.find = None;
    jobs.selection = None;
}
fn log<'a>(s: &'a State, chat: ChatId, key: &str) -> &'a rune_kit::AnsiLog {
    let history = &s.sessions[chat].history;
    let item = &history.items[history.index_of(key).unwrap()];
    let Detail::Command(cmd) = &item.detail else {
        unreachable!()
    };
    cmd.log(item)
}
pub(super) fn refresh_find(s: &mut State, chat: ChatId, reset: bool, tx: &mut Tx) -> bool {
    let jobs = &mut s.workbench.panels.get_mut(&chat).unwrap().jobs;
    let Some(find) = &mut jobs.find else {
        return false;
    };
    let history = &s.sessions[chat].history;
    let item = &history.items[history.index_of(jobs.selected.as_ref().unwrap()).unwrap()];
    let Detail::Command(cmd) = &item.detail else {
        unreachable!()
    };
    let log = cmd.log(item);
    let revision = (item.revision(), log.revision());
    if !reset && (find.query.input.text.is_empty() || find.revision == Some(revision)) {
        return false;
    }
    find.revision = Some(revision);
    find.matches = log.find_matches(&find.query.input.text, find.query.case);
    let reveal = reset || find.query.count == 0;
    find.query.update(find.matches.len(), reset);
    if reveal {
        reveal_find(s, chat, tx);
    }
    true
}

pub(super) fn reveal_find(s: &State, chat: ChatId, tx: &mut Tx) {
    let jobs = &s.workbench.panels[&chat].jobs;
    let find = jobs.find.as_ref().unwrap();
    if let Some(hit) = find.matches.get(find.query.pos) {
        let line = log(s, chat, jobs.selected.as_ref().unwrap())
            .line(hit.line)
            .unwrap();
        tx.scroll_center_highlight_in_instant(
            "agent-output",
            format!("l-{}", line.seq()),
            "command-hit",
        );
    }
}

fn output(s: &State, item: &Item, jobs: &Jobs) -> El {
    let find = jobs.find.as_ref();
    let chat = s.sessions.active;
    let key = item.key.clone();
    let log_key = key.clone();
    let copy_key = key.clone();
    let size = s.prefs.code_size;
    let title = item.title.trim_start_matches("运行  ");
    let mut header = row()
        .w_full()
        .gap(4.)
        .center_y()
        .h(31.)
        .child(
            icon_button(&ic::ARROW_LEFT, "返回命令列表")
                .key("back-to-commands")
                .size(26., 26.)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    choose(s, None);
                    tx.focus(records::FIELD, false);
                }),
        )
        .child(
            label(title, 12., 520.)
                .shrink()
                .truncate()
                .help(title.to_owned())
                .grow(1.),
        )
        .child(label(crate::output::status(item), 12., 500.).color(muted()));
    if !item.body.is_empty() {
        header = header
            .child(find::Target::Command(chat).button())
            .children(browser::command_shortcut(s, item))
            .child(
                icon_button(&ic::COPY, "复制命令输出")
                    .key("copy-command")
                    .size(25., 25.)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        tx.copy(log(s, chat, &copy_key).plain_text())
                    }),
            )
            .child(
                ghost(if jobs.selection.is_some() {
                    "引用选区"
                } else {
                    "引用输出"
                })
                .key("quote-command")
                .h(26.)
                .keeps_text_selection()
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let selected = s
                        .workbench
                        .panels
                        .get_mut(&chat)
                        .unwrap()
                        .jobs
                        .selection
                        .take();
                    let text = selected.unwrap_or_else(|| log(s, chat, &key).plain_text());
                    tx.clear_text_selection();
                    quote(s, text, tx);
                }),
            );
    }
    let mut body = rune_kit::LogView::new(move |s: &State| log(s, chat, &log_key))
        .style(TextStyle::new(size, 450.).mono().lh(size + 6.))
        .plain()
        .scroll_bar()
        .wrap_anywhere(true)
        .selectable(true)
        .stick_bottom(item.live() && find.is_none());
    if let Some(find) = find {
        body = body
            .highlights_version((
                &find.query.input.text,
                find.query.case,
                find.query.pos,
                find.revision,
            ))
            .line_highlights(move |s, index| {
                let Some(find) = &s.workbench.panels[&chat].jobs.find else {
                    return vec![];
                };
                let first = find.matches.partition_point(|m| m.line < index);
                find.matches[first..]
                    .iter()
                    .take_while(|m| m.line == index)
                    .enumerate()
                    .map(|(n, m)| {
                        let active = first + n == find.query.pos;
                        let mark = kit(true).find_highlight(m.range.clone(), active);
                        if active {
                            mark.key("command-hit")
                        } else {
                            mark
                        }
                    })
                    .collect()
            });
    }
    let selected_key = item.key.clone();
    let body = body
        .build(s, kit(true))
        .key(format!("command-log-{}", item.key))
        .on_selection_change(move |s: &mut State, change, tx| {
            let Some(panel) = s.workbench.panels.get(&chat) else {
                return;
            };
            if change.dragging() || panel.jobs.selected.as_ref() != Some(&selected_key) {
                tx.live_only();
                return;
            }
            let selection = change
                .virtual_document_selection()
                .and_then(|range| log(s, chat, &selected_key).copy_virtual_range(range))
                .or_else(|| change.selection().map(|sel| sel.text().to_owned()));
            s.workbench.panels.get_mut(&chat).unwrap().jobs.selection = selection;
        });
    col()
        .key("agent-output")
        .focusable(true)
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .child(header)
        .children(find.map(|f| find::Target::Command(chat).bar(&f.query)))
        .child(body.grow(1.).shrink().min_h(0.))
}
