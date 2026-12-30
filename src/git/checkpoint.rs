use super::{
    Changes, Kind, Outcome, Request, Result, RpcRequest,
    repo::{self, DIFF, Scratch, run},
    run as spawn,
};
use crate::ChatId;
use crate::history_actions::HistoryAction;
use crate::{
    Menu, State,
    ui::{button, label, muted, secondary},
};
use rune::{El, col};
use rune_kit::diff::{self, FileDiff, FileStatus};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

mod changes;
mod preflight;
mod records;
mod restore;
#[cfg(test)]
mod tests;

use changes::{change, relative};
use preflight::prepare;
use records::{clear, updates};
pub use records::{history_bytes, move_history, trim_history, turns};
pub(super) use records::{ensure_session, notify, rebuild};
pub use restore::reverted;
pub(super) use restore::{recovery, restore_failed, restored};
#[derive(Default)]
pub(super) struct History {
    pub live: HashMap<ChatId, Changes>,
    pub sessions: HashMap<ChatId, Changes>,
    sessions_dirty: HashSet<ChatId>,
    // The server can replace a turn's aggregate multiple times, including with
    // an empty diff. Keep that separate from reconstructed historical changes.
    aggregates: HashMap<(ChatId, String), Arc<str>>,
    order: HashMap<ChatId, Vec<String>>,
    recorded: HashMap<ChatId, HashMap<String, Vec<Value>>>,
    serial: u64,
    reading: Option<Reading>,
    pending: Option<(ChatId, Plan)>,
    restore: Option<(ChatId, Plan)>,
    retry: Option<(ChatId, Plan)>,
}
impl History {
    pub fn disconnect(&mut self) {
        self.reading = None;
        self.pending = None;
    }
}
struct Reading {
    id: ChatId,
    item: usize,
    turn: String,
    key: String,
    project: PathBuf,
    pages: HashSet<String>,
    patches: Vec<Source>,
    started: bool,
}
enum Source {
    Diff(Arc<str>),
    Change(Value),
}
#[derive(Clone)]
pub(super) struct Plan {
    root: PathBuf,
    location: repo::Tree,
    patch: Vec<u8>,
    paths: Vec<String>,
    after: String,
}
pub fn checkpoint(s: &State, i: usize) -> El {
    let h = &s.git.history;
    let message = if h.reading.is_some() {
        "正在校验文件补丁…"
    } else {
        "同时恢复本地文件并回退对话"
    };
    let key = s.current().history.items[i].key.clone();
    col()
        .w_full()
        .gap(5.)
        .child(
            label(
                "下方“确认回退”仅移除对话。恢复文件会先检查本轮及后续轮次的补丁冲突。",
                12.,
                470.,
            )
            .wrap_anywhere()
            .color(muted()),
        )
        .child(
            button(message)
                .key("git-checkpoint")
                .on_press(move |s: &mut State| begin(s, i, &key)),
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
    s.git.history.serial += 1;
    s.git.history.reading = Some(reading);
    request(s, Value::Null);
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
fn valid(s: &State, reading: &Reading) -> bool {
    let c = &s.sessions[reading.id];
    s.sessions.active == reading.id
        && s.menu == Some(Menu::Revert(reading.item))
        && c.workspace.project == reading.project
        && c.can_change_history()
        && c.history
            .items
            .get(reading.item)
            .is_some_and(|i| i.key == reading.key)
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
        let key = (reading.id, t.to_owned());
        if let Some(diff) = h.aggregates.get(&key) {
            if !diff.is_empty() {
                reading.patches.push(Source::Diff(diff.clone()));
            }
        } else {
            reading
                .patches
                .extend(updates(turn).into_iter().rev().map(Source::Change));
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
        if super::busy(s, &plan.root) {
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
        let project = reading.project.clone();
        let patches = std::mem::take(&mut reading.patches);
        spawn(s, Kind::Check(s.git.history.serial), move || {
            prepare(&project, patches).map(Outcome::Prepared)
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
        if super::busy(s, &plan.root) {
            s.notices.report("工作区有运行中的任务，请等任务结束后回退");
            return;
        }
        s.git.history.pending = Some((reading.id, plan));
        s.change_history(HistoryAction::RevertBefore(reading.item));
    }
}
