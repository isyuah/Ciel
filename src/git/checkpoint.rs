use super::{
    Changes, Kind, Outcome, Request, Result, RpcRequest,
    repo::{self, DIFF, Scratch, run},
    run as spawn,
};
use crate::ChatId;
use crate::history_actions::HistoryAction;
use crate::{
    Menu, State,
    ui::{Tone, badge, danger, ghost, inset, label, muted, secondary},
};
use rune::{El, ScrollSpec, TextStyle, col, row};
use rune_kit::diff::{self, FileDiff, FileStatus};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path, PathBuf},
};

mod aggregates;
mod changes;
mod preflight;
mod records;
mod restore;
#[cfg(test)]
mod tests;

use aggregates::{Aggregates, Patch};
use changes::{change, relative};
#[cfg(test)]
use preflight::prepare;
pub use records::{cached_change_paths, history_bytes, move_history, trim_history, turns};
use records::{clear, updates};
pub(super) use records::{ensure_session, notify, rebuild};
pub use restore::reverted;
pub(super) use restore::{recovery, restore_failed, restored};
#[derive(Default)]
pub(super) struct History {
    pub live: HashMap<ChatId, Changes>,
    pub sessions: HashMap<ChatId, Changes>,
    aggregates: Aggregates,
    recorded: HashMap<ChatId, HashMap<String, Vec<Value>>>,
    serial: u64,
    reading: Option<Reading>,
    ready: Option<Ready>,
    pending: Option<(ChatId, Plan)>,
    restore: Option<(ChatId, Plan)>,
    retry: Option<(ChatId, Plan)>,
}
impl History {
    pub fn disconnect(&mut self) {
        self.reading = None;
        self.ready = None;
        self.pending = None;
    }
}
struct Ready {
    id: ChatId,
    item: usize,
    key: String,
    project: PathBuf,
    plan: Plan,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AffectedFile {
    pub path: String,
    pub moved_from: Option<String>,
    pub status: FileStatus,
}
struct Reading {
    id: ChatId,
    item: usize,
    turn: String,
    key: String,
    project: PathBuf,
    pages: HashSet<String>,
    patches: Vec<(PathBuf, Source)>,
    started: bool,
}
enum Source {
    Diff(Patch),
    Change(Value),
}
#[derive(Clone)]
pub(super) struct Plan {
    roots: Vec<RootPlan>,
    changes: Vec<AffectedFile>,
}

#[derive(Clone)]
struct RootPlan {
    root: PathBuf,
    location: repo::Tree,
    patch: Vec<u8>,
    paths: Vec<String>,
    after: String,
    before: String,
}

fn status_badge(status: FileStatus) -> (&'static str, Tone) {
    match status {
        FileStatus::Added | FileStatus::Copied => ("恢复文件", Tone::Success),
        FileStatus::Deleted => ("移除新增", Tone::Danger),
        FileStatus::Renamed => ("恢复路径", Tone::Accent),
        FileStatus::Modified => ("还原修改", Tone::Warning),
    }
}

fn apply_forward_change(
    effects: &mut HashMap<String, AffectedFile>,
    path: String,
    moved_to: Option<String>,
    status: FileStatus,
) {
    match status {
        FileStatus::Added | FileStatus::Copied => {
            effects.insert(
                path.clone(),
                AffectedFile {
                    path,
                    moved_from: None,
                    status: FileStatus::Deleted,
                },
            );
        }
        FileStatus::Deleted => {
            if let Some(prev) = effects.get(&path)
                && prev.status == FileStatus::Deleted
            {
                effects.remove(&path);
            } else {
                effects.insert(
                    path.clone(),
                    AffectedFile {
                        path,
                        moved_from: None,
                        status: FileStatus::Added,
                    },
                );
            }
        }
        FileStatus::Renamed => {
            let dest = moved_to.unwrap_or_else(|| path.clone());
            if let Some(prev) = effects.remove(&path) {
                if prev.status == FileStatus::Deleted {
                    effects.insert(
                        dest.clone(),
                        AffectedFile {
                            path: dest,
                            moved_from: None,
                            status: FileStatus::Deleted,
                        },
                    );
                } else {
                    let origin = prev.path;
                    effects.insert(
                        origin.clone(),
                        AffectedFile {
                            path: origin,
                            moved_from: Some(dest),
                            status: FileStatus::Renamed,
                        },
                    );
                }
            } else {
                effects.insert(
                    path.clone(),
                    AffectedFile {
                        path,
                        moved_from: Some(dest),
                        status: FileStatus::Renamed,
                    },
                );
            }
        }
        FileStatus::Modified => {
            effects.entry(path.clone()).or_insert(AffectedFile {
                path,
                moved_from: None,
                status: FileStatus::Modified,
            });
        }
    }
}

fn estimated_changes(s: &State, i: usize) -> Vec<AffectedFile> {
    let chat = s.current();
    let Some(items) = chat.history.items.get(i..) else {
        return Vec::new();
    };
    let mut effects: HashMap<String, AffectedFile> = HashMap::new();
    let mut seen_turns = HashSet::new();
    let mut turn_order = Vec::new();
    for item in items {
        let turn = item.turn();
        if seen_turns.insert(turn) {
            turn_order.push(turn);
        }
        if item.status == "completed" && !item.changes.is_empty() {
            for change in &item.changes {
                apply_forward_change(
                    &mut effects,
                    change.path.clone(),
                    change.moved_to.clone(),
                    change.status,
                );
            }
        }
    }
    if effects.is_empty()
        && let Some(recorded) = s.git.history.recorded.get(&s.sessions.active)
    {
        for turn in turn_order {
            if let Some(changes) = recorded.get(turn) {
                for change in changes {
                    let Some(path) = change["path"].as_str() else {
                        continue;
                    };
                    let moved_to = change["kind"]["move_path"].as_str().map(str::to_owned);
                    let status = match change["kind"]["type"].as_str() {
                        Some("add") => FileStatus::Added,
                        Some("delete") => FileStatus::Deleted,
                        _ if moved_to.is_some() => FileStatus::Renamed,
                        _ => FileStatus::Modified,
                    };
                    apply_forward_change(&mut effects, path.to_owned(), moved_to, status);
                }
            }
        }
    }
    let mut list: Vec<_> = effects.into_values().collect();
    list.sort_by(|a, b| a.path.cmp(&b.path));
    list
}

fn file_list_view(key_prefix: &str, files: &[AffectedFile], max_h: f32) -> El {
    let mut box_el = inset(col())
        .key(format!("{key_prefix}-files"))
        .w_full()
        .padding(8.)
        .gap(5.)
        .max_h(max_h)
        .scroll(ScrollSpec::default());
    for (idx, file) in files.iter().enumerate() {
        let (tag, tone) = status_badge(file.status);
        let display_path = if let Some(from) = &file.moved_from {
            format!("{from} → {}", file.path)
        } else {
            file.path.clone()
        };
        box_el = box_el.child(
            row()
                .key(format!("{key_prefix}-file-{idx}"))
                .w_full()
                .center_y()
                .gap(7.)
                .child(badge(tag, tone).h(20.).px(7.))
                .child(
                    label(display_path, 12., 480.)
                        .font(TextStyle::new(12., 480.).mono())
                        .color(crate::ui::ink().alpha(0.9))
                        .grow(1.)
                        .shrink()
                        .wrap_anywhere()
                        .selectable(true),
                ),
        );
    }
    box_el
}

pub fn checkpoint(s: &State, i: usize) -> El {
    let h = &s.git.history;
    let key = s.current().history.items[i].key.clone();
    if let Some(ready) = &h.ready
        && ready.id == s.sessions.active
        && ready.item == i
        && ready.key == key
    {
        let changes = &ready.plan.changes;
        let mut section = col().key("git-checkpoint-ready").w_full().gap(8.).child(
            row()
                .w_full()
                .center_y()
                .flex_wrap()
                .gap(6.)
                .child(label("待恢复的本地文件", 13., 600.))
                .child(badge("已校验无冲突", Tone::Success).h(20.).px(7.))
                .child(
                    badge(
                        if changes.is_empty() {
                            "无文件内容差异".into()
                        } else {
                            format!("{} 个文件", changes.len())
                        },
                        if changes.is_empty() {
                            Tone::Neutral
                        } else {
                            Tone::Warning
                        },
                    )
                    .h(20.)
                    .px(7.),
                ),
        );
        for part in &ready.plan.roots {
            section = section.child(
                label(part.root.display().to_string(), 12., 500.)
                    .color(muted())
                    .wrap_anywhere(),
            );
        }
        if !changes.is_empty() {
            section = section.child(file_list_view("checkpoint-verified", changes, 160.));
        }
        let ready_view = section
            .child(
                label(
                    "确认后将先回退对话，再按上述列表恢复或覆盖本地工作区文件。",
                    12.,
                    500.,
                )
                .wrap_anywhere()
                .color(Tone::Warning.ink()),
            )
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .gap(6.)
                    .child(
                        danger("确认回退对话并恢复文件")
                            .key("git-checkpoint-confirm")
                            .on_press(confirm_restore),
                    )
                    .child(ghost("取消文件恢复").key("git-checkpoint-cancel").on_press(
                        |s: &mut State| {
                            s.git.history.ready = None;
                        },
                    )),
            );
        return col()
            .key("git-checkpoint-section")
            .w_full()
            .child(ready_view);
    }

    let loading = h.reading.is_some();
    let message = if loading {
        "正在校验文件补丁…"
    } else {
        "校验并预览待恢复的本地文件"
    };
    let estimated = estimated_changes(s, i);
    let mut section = col().key("git-checkpoint-preview").w_full().gap(7.).child(
        label(
            "下方“仅回退对话”不会改动本地文件。如需同时恢复本地文件，请先校验补丁并确认受影响文件。",
            12.,
            470.,
        )
        .wrap_anywhere()
        .color(muted()),
    );
    if !estimated.is_empty() {
        section = section
            .child(
                row()
                    .key("checkpoint-estimated-header")
                    .w_full()
                    .center_y()
                    .gap(6.)
                    .child(label("预计涉及的本地文件", 12.5, 560.))
                    .child(
                        badge(format!("{} 个文件", estimated.len()), Tone::Warning)
                            .h(20.)
                            .px(7.),
                    ),
            )
            .child(file_list_view("checkpoint-estimated", &estimated, 130.));
    }
    col().key("git-checkpoint-section").w_full().child(
        section.child(
            secondary(message)
                .key("git-checkpoint")
                .disabled(loading)
                .on_press(move |s: &mut State| begin(s, i, &key)),
        ),
    )
}
fn begin(s: &mut State, i: usize, key: &str) {
    let c = s.current();
    let Some(item) = c
        .history
        .items
        .get(i)
        .filter(|item| item.key == key && c.can_change_history())
    else {
        return s.toast("会话已更新，请重新选择回退位置");
    };
    let history = &s.git.history;
    if history.reading.is_some()
        || history.pending.is_some()
        || history.restore.is_some()
        || history.retry.is_some()
    {
        return s.toast("请先完成上一次文件回退");
    }
    let reading = Reading {
        id: s.sessions.active,
        item: i,
        turn: item.turn().into(),
        key: key.into(),
        project: c.workspace.project.clone(),
        pages: HashSet::new(),
        patches: vec![],
        started: false,
    };
    s.git.history.ready = None;
    s.git.history.serial += 1;
    s.git.history.reading = Some(reading);
    request(s, Value::Null);
}
fn confirm_restore(s: &mut State) {
    let Some(ready) = s.git.history.ready.take() else {
        return;
    };
    if !valid_target(s, ready.id, ready.item, &ready.key, &ready.project) {
        s.toast("会话已更新，请重新选择回退位置");
        return;
    }
    if ready.plan.busy(s) {
        s.notices.report("工作区有运行中的任务，请等任务结束后回退");
        return;
    }
    let item = ready.item;
    s.git.history.pending = Some((ready.id, ready.plan));
    s.change_history(HistoryAction::RevertBefore(item));
}
fn request(s: &mut State, cursor: Value) {
    let h = &s.git.history;
    let id = h.reading.as_ref().unwrap().id;
    s.request(
        RpcRequest::Git(Request::History(h.serial)),
        json!({
            "threadId":s.sessions[id].meta.thread, "sortDirection":"desc", "itemsView":"full",
            "limit":24, "deferImages":true, "cursor":cursor
        }),
    );
}
fn valid_target(s: &State, id: ChatId, item: usize, key: &str, project: &Path) -> bool {
    let c = &s.sessions[id];
    s.sessions.active == id
        && s.menu == Some(Menu::Revert(item))
        && c.workspace.project == project
        && c.can_change_history()
        && c.history.items.get(item).is_some_and(|i| i.key == key)
}
fn valid(s: &State, reading: &Reading) -> bool {
    valid_target(s, reading.id, reading.item, &reading.key, &reading.project)
}
pub(super) fn fail(s: &mut State, token: u64, error: String) {
    if s.git.history.serial == token && s.git.history.reading.take().is_some() {
        s.notices.report_from("文件回退已停止", error);
    }
}
pub(super) fn page(s: &mut State, token: u64, r: &Value) {
    let h = &mut s.git.history;
    if token != h.serial {
        return;
    }
    let Some(reading) = &mut h.reading else {
        return;
    };
    for turn in r["data"].as_array().into_iter().flatten() {
        let Some(t) = turn["id"].as_str() else {
            return fail(s, token, "轮次缺少 ID".into());
        };
        if turn["itemsView"] != "full" || turn["status"] == "inProgress" {
            return fail(s, token, "会话记录不完整或仍在运行".into());
        }
        let Some(items) = turn["items"].as_array() else {
            return fail(s, token, "文件变更记录不完整".into());
        };
        if items.iter().any(|i| {
            i["type"] == "fileChange"
                && (i["status"] == "inProgress"
                    || i["status"] == "completed" && !i["changes"].is_array())
        }) {
            return fail(s, token, "文件变更记录不完整".into());
        }
        let directory = s.sessions[reading.id].turn_directory(t);
        if let Some(diff) = h.aggregates.get(reading.id, t) {
            if !diff.is_empty() {
                reading
                    .patches
                    .push((directory.to_owned(), Source::Diff(diff.clone())));
            }
        } else {
            reading.patches.extend(
                updates(turn)
                    .into_iter()
                    .rev()
                    .map(|change| (directory.to_owned(), Source::Change(change))),
            );
        }
        if reading.turn == t {
            if reading.patches.is_empty() {
                return fail(s, token, "所选轮次没有可逆文件补丁".into());
            }
            reading.started = true;
            poll(s);
            return;
        }
    }
    if let Some(cursor) = r["nextCursor"].as_str()
        && reading.pages.insert(cursor.to_owned())
    {
        request(s, json!(cursor));
    } else {
        fail(s, token, "找不到所选轮次，请重新加载会话".into());
    }
}
pub(super) fn poll(s: &mut State) -> bool {
    if s.git.job.is_some() {
        return false;
    }
    if let Some((id, plan)) = s.git.history.restore.take() {
        if plan.busy(s) {
            s.git.history.retry = Some((id, plan));
            restore_failed(s, id, "工作区有任务运行，请在结束后重试".into());
            return true;
        }
        s.git.history.retry = Some((id, plan.clone()));
        spawn(s, Kind::Restore(id), move || {
            plan.restore()?;
            Ok(Outcome::Restored)
        });
        return true;
    }
    if let Some(ready) = &s.git.history.ready
        && !valid_target(s, ready.id, ready.item, &ready.key, &ready.project)
    {
        s.git.history.ready = None;
        return true;
    }
    if let Some(reading) = &s.git.history.reading
        && !valid(s, reading)
    {
        s.git.history.reading = None;
        return true;
    }
    if let Some(reading) = &mut s.git.history.reading
        && reading.started
    {
        reading.started = false;
        let patches = std::mem::take(&mut reading.patches);
        spawn(s, Kind::Check(s.git.history.serial), move || {
            preflight::prepare_roots(patches).map(Outcome::Prepared)
        });
        return true;
    }
    false
}
pub(super) fn prepared(s: &mut State, token: u64, plan: Plan) {
    if token != s.git.history.serial {
        return;
    }
    if let Some(reading) = s.git.history.reading.take()
        && valid(s, &reading)
    {
        if plan.busy(s) {
            s.notices.report("工作区有运行中的任务，请等任务结束后回退");
            return;
        }
        s.git.history.ready = Some(Ready {
            id: reading.id,
            item: reading.item,
            key: reading.key,
            project: reading.project,
            plan,
        });
    }
}
