use super::{
    Changes, Kind, Outcome, Request, Result, RpcRequest,
    repo::{self, DIFF, Scratch, run},
    run as spawn,
};
use crate::ChatId;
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

#[derive(Default)]
pub(super) struct History {
    pub live: HashMap<ChatId, Changes>,
    pub sessions: HashMap<ChatId, Changes>,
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
fn relative(root: &Path, project: &Path, name: &str) -> Result<String> {
    let path = project.join(name);
    let rel = if let Ok(rel) = path.strip_prefix(root) {
        rel.to_path_buf()
    } else {
        // Git can expand a Windows short path or drop its verbatim prefix.
        // Resolve only the directories: a deleted file may no longer exist.
        let outside = |_| format!("补丁路径超出仓库，{name}");
        let suffix = path.strip_prefix(project).map_err(outside)?;
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let project = project.canonicalize().map_err(|e| e.to_string())?;
        project.strip_prefix(root).map_err(outside)?.join(suffix)
    };
    if rel.as_os_str().is_empty()
        || rel.components().any(|p| {
            !matches!(p, Component::Normal(_)) || p.as_os_str().eq_ignore_ascii_case(".git")
        })
    {
        return Err(format!("无效的补丁路径，{name}"));
    }
    Ok(rel
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/"))
}
fn change(root: &Path, project: &Path, v: &Value) -> Result<String> {
    let src = v["diff"].as_str().ok_or("文件补丁缺少内容")?;
    let path = relative(root, project, v["path"].as_str().ok_or("文件补丁缺少路径")?)?;
    let moved = v["kind"]["move_path"]
        .as_str()
        .map(|p| relative(root, project, p))
        .transpose()?;
    let (mut file, status) = match v["kind"]["type"].as_str() {
        Some("add") => (FileDiff::from_texts(&path, "", src), FileStatus::Added),
        Some("delete") => (FileDiff::from_texts(&path, src, ""), FileStatus::Deleted),
        Some("update") => {
            let file = if src.is_empty() && moved.is_some() {
                FileDiff::from_texts(&path, "", "")
            } else {
                let patch = if src.starts_with("@@ ") {
                    format!("--- a/file\n+++ b/file\n{src}")
                } else {
                    src.to_owned()
                };
                let mut files = diff::parse(&patch);
                if files.len() != 1 || files[0].hunks.is_empty() {
                    return Err(format!("{path} 的修改缺少完整补丁"));
                }
                files.pop().unwrap()
            };
            (
                file,
                if moved.is_some() {
                    FileStatus::Renamed
                } else {
                    FileStatus::Modified
                },
            )
        }
        _ => return Err("未知文件修改类型".into()),
    };
    file.status = status;
    file.old_path = (status != FileStatus::Added).then(|| path.clone());
    file.new_path = (status != FileStatus::Deleted).then_some(moved.unwrap_or(path));
    Ok(file.patch())
}
fn updates(turn: &Value) -> Vec<Value> {
    turn["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["type"] == "fileChange" && i["status"] == "completed")
        .flat_map(|i| i["changes"].as_array().into_iter().flatten())
        .cloned()
        .collect()
}
pub(super) fn rebuild(s: &mut State, id: ChatId) {
    let c = &s.sessions[id];
    let project = &c.workspace.project;
    let root = s
        .git
        .repo
        .as_ref()
        .filter(|repo| project.starts_with(&repo.location.current.path))
        .map_or(project, |repo| &repo.location.current.path);
    let history = &mut s.git.history;
    let mut patch = String::new();
    let mut latest = 0;
    let mut seen = HashSet::new();
    for turn in c
        .history
        .items
        .iter()
        .map(|item| item.turn())
        .chain(
            history
                .order
                .get(&id)
                .into_iter()
                .flatten()
                .map(String::as_str),
        )
        .chain(c.turn_state.completed.as_deref())
        .chain(c.turn_state.id.as_deref())
    {
        if !seen.insert(turn) {
            continue;
        }
        latest = patch.len();
        let key = (id, turn.to_owned());
        if let Some(diff) = history.aggregates.get(&key) {
            patch.push_str(diff);
        } else if let Some(items) = history.recorded.get(&id).and_then(|turns| turns.get(turn)) {
            for item in items {
                if let Ok(src) = change(root, project, item) {
                    patch.push_str(&src);
                }
            }
        }
        if !patch.is_empty() && !patch.ends_with('\n') {
            patch.push('\n');
        }
    }
    if c.turn_state.id.is_none() && c.turn_state.completed.is_none() {
        history
            .live
            .insert(id, Changes::parse(patch[latest..].to_owned()));
        s.sessions[id].turn_state.has_diff = latest < patch.len();
    } else if let Some(turn) = c.turn_state.completed.as_ref()
        && c.turn_state.id.is_none()
        && !history.live.contains_key(&id)
        && let Some(diff) = history.aggregates.get(&(id, turn.clone()))
    {
        history.live.insert(id, Changes::parse(diff.to_string()));
    }
    history.sessions.insert(id, Changes::parse(patch));
}
pub fn turns(s: &mut State, id: ChatId, r: &Value) {
    for turn in r["data"].as_array().into_iter().flatten() {
        if let Some(t) = turn["id"].as_str() {
            let changes = updates(turn);
            let recorded = s.git.history.recorded.entry(id).or_default();
            if changes.is_empty() {
                recorded.remove(t);
            } else {
                recorded.insert(t.into(), changes);
            }
        }
    }
    rebuild(s, id);
}
pub fn history_bytes(s: &State, id: ChatId) -> usize {
    let history = &s.git.history;
    let recorded = history
        .recorded
        .get(&id)
        .into_iter()
        .flat_map(|turns| turns.values())
        .flatten()
        .filter_map(|change| change["diff"].as_str())
        .map(str::len)
        .sum::<usize>();
    recorded
        + history
            .sessions
            .get(&id)
            .map_or(0, |session| session.patch.capacity())
        + history
            .live
            .get(&id)
            .map_or(0, |live| live.patch.capacity())
}

// Server pages recreate recorded changes. Keep live aggregates: checkpoint
// rollback prefers them over a reconstruction from individual file edits.
pub fn trim_history(s: &mut State, id: ChatId) {
    let chat = &s.sessions[id];
    let history = &mut s.git.history;
    if chat.history.loaded {
        if let Some(recorded) = history.recorded.get_mut(&id) {
            recorded.retain(|turn, _| chat.history.turns.contains_key(turn));
        }
        rebuild(s, id);
    } else {
        history.recorded.remove(&id);
        history.sessions.remove(&id);
        history.live.remove(&id);
    }
}

pub fn move_history(s: &mut State, old: ChatId, id: ChatId) {
    let h = &mut s.git.history;
    if let Some(turns) = h.order.remove(&old) {
        for turn in &turns {
            let patch = h.aggregates.remove(&(old, turn.clone())).unwrap();
            h.aggregates.insert((id, turn.clone()), patch);
        }
        h.order.insert(id, turns);
    }
    if let Some(recorded) = h.recorded.remove(&old) {
        h.recorded.insert(id, recorded);
    }
    for cache in [&mut h.live, &mut h.sessions] {
        if let Some(changes) = cache.remove(&old) {
            cache.insert(id, changes);
        }
    }
}

fn clear(s: &mut State, id: ChatId) {
    s.sessions[id].turn_state.has_diff = false;
    let history = &mut s.git.history;
    history.live.remove(&id);
    history.order.remove(&id);
    history.sessions.remove(&id);
    history.aggregates.retain(|(chat, _), _| *chat != id);
    history.recorded.remove(&id);
}
pub(super) fn notify(s: &mut State, id: ChatId, method: &str, p: &Value) {
    match method {
        "turn/started" => {
            s.sessions[id].turn_state.has_diff = false;
            s.git.history.live.remove(&id);
        }
        "turn/diff/updated" => {
            let (Some(turn), Some(patch)) = (p["turnId"].as_str(), p["diff"].as_str()) else {
                return;
            };
            let chat = &mut s.sessions[id];
            if !s.git.history.aggregates.contains_key(&(id, turn.into())) {
                s.git.history.order.entry(id).or_default().push(turn.into());
            }
            s.git
                .history
                .aggregates
                .insert((id, turn.into()), patch.into());
            if chat
                .turn_state
                .id
                .as_deref()
                .or(chat.turn_state.completed.as_deref())
                .is_none_or(|t| t == turn)
            {
                chat.turn_state.has_diff = !patch.is_empty();
                s.git.history.live.insert(id, Changes::parse(patch.into()));
            }
            rebuild(s, id);
        }
        "item/completed"
            if p["item"]["type"] == "fileChange" && p["item"]["status"] == "completed" =>
        {
            if let Some(t) = p["turnId"].as_str() {
                s.git
                    .history
                    .recorded
                    .entry(id)
                    .or_default()
                    .entry(t.into())
                    .or_default()
                    .extend(
                        p["item"]["changes"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .cloned(),
                    );
                rebuild(s, id);
            }
        }
        "thread/deleted" => clear(s, id),
        "thread/reverted"
            if s.git
                .history
                .pending
                .as_ref()
                .is_none_or(|(chat, _)| *chat != id) =>
        {
            clear(s, id)
        }
        _ => (),
    }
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
        s.change_history(reading.item, false);
    }
}
pub fn reverted(s: &mut State, id: ChatId, success: bool) {
    if success {
        clear(s, id);
        s.git.refresh = true;
    }
    let h = &mut s.git.history;
    if h.pending.as_ref().is_some_and(|(chat, _)| *chat == id) {
        let plan = h.pending.take();
        if success {
            h.restore = plan;
            poll(s);
        }
    }
}
pub(super) fn restored(s: &mut State, _id: ChatId) {
    s.git.history.retry = None;
    s.toast("对话和文件已回退");
}
pub(super) fn restore_failed(s: &mut State, id: ChatId, error: String) {
    s.notices.report(format!(
        "对话已回退，恢复文件遇到冲突。请在 Git 面板重试或复制补丁。{error}"
    ));
    if s.sessions.active == id && s.menu != Some(Menu::Git) {
        s.open_git(id);
    }
}
pub(super) fn recovery(s: &State) -> Option<El> {
    let (id, plan) = s.git.history.retry.as_ref()?;
    if *id != s.git.drawer.id
        || matches!(s.git.job.as_ref().map(|j| &j.kind), Some(Kind::Restore(_)))
    {
        return None;
    }
    let project = plan.root.display().to_string();
    Some(
        col()
            .child(label(format!("待恢复文件 · {project}"), 12., 520.).truncate())
            .child(
                rune::row()
                    .gap(4.)
                    .child(secondary("重试恢复文件").on_press(|s: &mut State| {
                        s.git.history.restore = s.git.history.retry.take();
                        poll(s);
                    }))
                    .child(secondary("复制恢复补丁").on_press(
                        |s: &mut State, tx: &mut rune::Tx| {
                            let (_, plan) = s.git.history.retry.as_ref().unwrap();
                            match String::from_utf8(plan.patch.clone()) {
                                Ok(patch) => super::view::copy(tx, patch),
                                Err(_) => s.toast("文件补丁含非 UTF-8 字节，请使用重试恢复"),
                            }
                        },
                    ))
                    .child(
                        secondary("保留现有文件")
                            .on_press(|s: &mut State| s.git.history.retry = None),
                    ),
            ),
    )
}

fn current(root: &Path) -> Result<repo::Tree> {
    repo::trees(root)?
        .into_iter()
        .find(|t| t.path == root)
        .ok_or("工作区已变化".into())
}
// Materialize only the affected paths. A private index lets each inverse patch
// see the result of later turns, then Git produces one atomic working-tree patch.
fn capture(tmp: &Scratch, root: &Path, paths: &[String]) -> Result<String> {
    tmp.git(root, &["read-tree", "--empty"])?;
    let mut list = Vec::new();
    for path in paths {
        let path_on_disk = root.join(path);
        match std::fs::symlink_metadata(&path_on_disk) {
            Ok(meta) if meta.is_file() => {
                list.extend_from_slice(path.as_bytes());
                list.push(0);
            }
            Ok(_) => return Err(format!("{path} 不是普通文件，请手动检查")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.to_string()),
        }
    }
    if !list.is_empty() {
        run(
            tmp.command(root).args([
                "add",
                "-A",
                "-f",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ]),
            Some(&list),
        )?;
    }
    tmp.tree(root)
}
fn prepare(project: &Path, sources: Vec<Source>) -> Result<Plan> {
    let root = repo::root(project)?;
    let location = current(&root)?;
    let mut paths = HashSet::new();
    let mut patches = vec![];
    for source in sources {
        let patch = match source {
            Source::Diff(patch) => patch.to_string(),
            Source::Change(v) => change(&root, project, &v)?,
        };
        let files = diff::parse(&patch);
        if files.is_empty() {
            return Err("无法识别完整的轮次补丁".into());
        }
        for file in files {
            for name in file.old_path.iter().chain(&file.new_path) {
                paths.insert(relative(&root, &root, name)?);
            }
        }
        patches.push(patch);
    }
    let paths: Vec<_> = paths.into_iter().collect();
    let tmp = Scratch::new(&root)?;
    let after = capture(&tmp, &root, &paths)?;
    for patch in patches {
        run(
            tmp.command(&root)
                .args(["apply", "--cached", "--reverse", "--whitespace=nowarn"]),
            Some(patch.as_bytes()),
        )
        .map_err(|e| format!("文件冲突，{e}"))?;
    }
    let before = tmp.tree(&root)?;
    let patch = run(
        tmp.command(&root)
            .args(DIFF)
            .args(["--binary", "--full-index", &after, &before]),
        None,
    )?;
    if !patch.is_empty() {
        repo::apply(&root, &patch, &[], true)?;
    }
    Ok(Plan {
        root,
        location,
        patch,
        paths,
        after,
    })
}
impl Plan {
    fn restore(&self) -> Result<()> {
        let tmp = Scratch::new(&self.root)?;
        if current(&self.root)? != self.location
            || capture(&tmp, &self.root, &self.paths)? != self.after
        {
            return Err("分支或文件在回退期间发生变化".into());
        }
        if !self.patch.is_empty() {
            repo::apply(&self.root, &self.patch, &[], false)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{
        repo::{git, local_patch, stage},
        tests::RepoTest,
    };
    use std::fs;
    fn diff(root: &Path) -> Source {
        Source::Diff(
            String::from_utf8(local_patch(root, false, &[]).unwrap())
                .unwrap()
                .into(),
        )
    }
    #[test]
    fn reverse_later_turns_first_and_preserve_independent_user_staging() {
        let working = RepoTest::new();
        let root = &working.0;
        fs::write(root.join("user.txt"), "staged\n").unwrap();
        stage(root, &["user.txt".into()]).unwrap();
        fs::write(root.join("主 文件.txt"), "first turn\n").unwrap();
        let first = diff(root);
        fs::write(root.join("主 文件.txt"), "second turn\n").unwrap();
        let second = Source::Change(
            json!({"path":"主 文件.txt","kind":{"type":"update"},"diff":"@@ -1 +1 @@\n-first turn\n+second turn\n"}),
        );
        let plan = prepare(root, vec![second, first]).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("主 文件.txt")).unwrap(),
            "second turn\n"
        );
        plan.restore().unwrap();
        assert_eq!(
            fs::read_to_string(root.join("主 文件.txt")).unwrap(),
            "base\n"
        );
        assert_eq!(git(root, &["show", ":user.txt"]).unwrap(), "staged\n");
    }
    #[test]
    fn conflict_prevents_partial_restore_and_catches_changes_after_preflight() {
        let working = RepoTest::new();
        let root = &working.0;
        fs::write(root.join("new.txt"), "created\n").unwrap();
        fs::remove_file(root.join("主 文件.txt")).unwrap();
        let source = diff(root);
        let plan = prepare(root, vec![diff(root)]).unwrap();
        fs::write(root.join("new.txt"), "user edit\n").unwrap();
        assert!(plan.restore().is_err());
        assert!(prepare(root, vec![source]).is_err());
        assert!(!root.join("主 文件.txt").exists());
        assert_eq!(
            fs::read_to_string(root.join("new.txt")).unwrap(),
            "user edit\n"
        );
        fs::write(root.join("new.txt"), "created\n").unwrap();
        plan.restore().unwrap();
        assert_eq!(
            fs::read_to_string(root.join("主 文件.txt")).unwrap(),
            "base\n"
        );
        assert!(!root.join("new.txt").exists());
    }
    #[cfg(windows)]
    #[test]
    fn checkpoint_resolves_deleted_paths_across_windows_directory_aliases() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let project = root.join("子目录");
        fs::create_dir(&project).unwrap();
        let project = project.canonicalize().unwrap();
        let deleted = project.join("gone.txt");
        for name in ["gone.txt", deleted.to_str().unwrap()] {
            assert_eq!(relative(root, &project, name).unwrap(), "子目录/gone.txt");
        }
        assert!(relative(root, &project, "../../outside.txt").is_err());
    }
    #[test]
    fn recorded_changes_resolve_project_paths_and_restore_moves_and_deletions() {
        let working = RepoTest::new();
        let project = working.0.join("目录");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("after.txt"), "moved").unwrap();
        fs::write(project.join("new.txt"), "new file\n").unwrap();
        let changes = vec![
            Source::Change(
                json!({"path":"before.txt", "kind":{"type":"update","move_path":"after.txt"},"diff":""}),
            ),
            Source::Change(
                json!({"path":"gone.txt", "kind":{"type":"delete"},"diff":"old file\n"}),
            ),
            Source::Change(
                json!({"path":project.join("new.txt"), "kind":{"type":"add"},"diff":"new file\n"}),
            ),
        ];
        prepare(&project, changes).unwrap().restore().unwrap();
        assert_eq!(
            fs::read_to_string(project.join("before.txt")).unwrap(),
            "moved"
        );
        assert_eq!(
            fs::read_to_string(project.join("gone.txt")).unwrap(),
            "old file\n"
        );
        assert!(!project.join("new.txt").exists());
        assert!(!project.join("after.txt").exists());
    }

    #[test]
    fn binary_patch_cannot_overwrite_a_later_user_edit() {
        let working = RepoTest::new();
        let root = &working.0;
        let path = root.join("binary.dat");
        fs::write(&path, [0, 1, 2, 255]).unwrap();
        let plan = prepare(root, vec![diff(root)]).unwrap();
        fs::write(&path, [0, 1, 3, 255]).unwrap();
        assert!(plan.restore().is_err());
        assert!(
            prepare(
                root,
                vec![Source::Change(
                    json!({"path":"../outside", "kind":{"type":"delete"},"diff":"old"})
                )]
            )
            .is_err()
        );
        assert_eq!(fs::read(path).unwrap(), [0, 1, 3, 255]);
    }

    #[test]
    fn paginated_checkpoint_waits_for_revert_and_can_retry_after_rejection() {
        let working = RepoTest::new();
        let path = working.0.join("主 文件.txt");
        fs::write(&path, "last\n").unwrap();
        let mut s = State::new();
        let (server, rx) = crate::codex::Server::in_memory();
        s.rpc.server = Some(server);
        s.rpc.ready = true;
        let c = &mut s.sessions[ChatId(0)];
        c.meta.thread = Some("thread".into());
        c.session.resumed = true;
        c.workspace.project = working.0.clone();
        let item = crate::items::Item::parse(
            "first",
            &json!({
                "type":"userMessage", "id":"prompt", "content":[{"type":"text","text":"edit"}]
            }),
            false,
        )
        .unwrap();
        c.history.prepend(vec![item]);
        let turn = |id: &str, from: &str, to: &str| {
            json!({
                "id":id, "itemsView":"full", "status":"completed", "items":[{
                    "type":"fileChange", "status":"completed", "changes":[{
                        "path":"主 文件.txt", "kind":{"type":"update"},
                        "diff":format!("@@ -1 +1 @@\n-{from}\n+{to}\n")
                    }]
                }]
            })
        };
        let finish_job = |s: &mut State| {
            let job = s.git.job.take().unwrap();
            let result = job
                .rx
                .recv_timeout(std::time::Duration::from_secs(30))
                .unwrap();
            super::super::finish(s, job.kind, result, &mut rune::Tx::default());
        };
        for success in [false, true] {
            s.confirm_revert(0);
            begin(&mut s, 0, "first/prompt");
            let token = s.git.history.serial;
            assert_eq!(rx.try_recv().unwrap()["method"], "thread/turns/list");
            page(
                &mut s,
                token,
                &json!({"data":[turn("last", "middle", "last")],"nextCursor":"next"}),
            );
            assert_eq!(rx.try_recv().unwrap()["params"]["cursor"], "next");
            page(
                &mut s,
                token,
                &json!({"data":[turn("first", "base", "middle")]}),
            );
            finish_job(&mut s);
            let request = rx.try_recv().unwrap();
            assert_eq!(request["method"], "thread/revert");
            assert_eq!(request["params"]["beforeTurnId"], "first");
            assert_eq!(fs::read_to_string(&path).unwrap(), "last\n");
            s.sessions[ChatId(0)].history.loading = false;
            reverted(&mut s, ChatId(0), success);
            if !success {
                assert!(s.git.job.is_none());
                assert_eq!(fs::read_to_string(&path).unwrap(), "last\n");
            }
        }
        finish_job(&mut s);
        assert_eq!(fs::read_to_string(&path).unwrap(), "base\n");
    }
}
