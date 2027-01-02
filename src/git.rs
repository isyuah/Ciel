mod changes;
mod message;
mod operations;
pub(crate) use message::{generated, generating};
mod checkpoint;
mod repo;
mod review;
#[cfg(test)]
mod tests;
mod view;
mod worktree;

use crate::ChatId;
use crate::{State, rpc::Request as RpcRequest, shell::Menu, type_filter::TypeFilter};
use changes::{Changes, File};
use repo::{Location, Repo, Result};
use rune::{TextEdit, Tx};
use rune_kit::diff::{self, DiffState};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    thread,
};

pub use checkpoint::{
    cached_change_paths, checkpoint, history_bytes, move_history, reverted, trim_history, turns,
};
pub use view::{header, view};

pub(super) const BRANCH_FILTER_KEY: &str = "git-branch-filter";

fn visible(s: &State) -> bool {
    s.git.docked || s.menu == Some(Menu::Git)
}

fn close(s: &mut State) {
    s.git.docked = false;
    if s.menu == Some(Menu::Git) {
        s.menu = None;
    }
}

pub(crate) fn dock_width(s: &State, width: f32) -> Option<f32> {
    if !s.git.docked || s.git.drawer.id != s.sessions.active {
        return None;
    }
    let available = width - 12.;
    let preferred = if s.git.drawer.detail.is_some() {
        (available * 0.63).clamp(570., 1050.)
    } else {
        474.
    };
    Some(if available < 930. {
        available
    } else {
        preferred.min(available - 460.)
    })
}

pub fn filter_composing(s: &State) -> bool {
    visible(s) && s.git.drawer.page == Page::Branches && s.git.drawer.branch_filter.is_composing()
}

pub fn clear_filter(s: &mut State, tx: &mut Tx) -> bool {
    if visible(s)
        && let Some(detail) = &mut s.git.drawer.detail
        && detail.more_open
    {
        detail.more_open = false;
        tx.focus("git-detail-more", false);
        return true;
    }
    if visible(s) && s.git.drawer.page == Page::Branches && s.git.drawer.branch_filter.clear() {
        tx.focus(BRANCH_FILTER_KEY, false);
        return true;
    }
    false
}

#[derive(Clone, Copy, Debug)]
pub enum Request {
    Remote(u64),
    Start(ChatId, bool),
    Resume(ChatId),
    Review(ChatId),
    History(u64),
}
impl Request {
    pub fn method(self) -> &'static str {
        match self {
            Self::Remote(_) => "gitDiffToRemote",
            Self::Start(..) => "thread/start",
            Self::Resume(_) => "thread/resume",
            Self::Review(_) => "review/start",
            Self::History(_) => "thread/turns/list",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Page {
    #[default]
    Work,
    Staged,
    Turn,
    Session,
    Remote,
    Branches,
    Log,
    Review,
    Workspace,
    Compare,
}
#[derive(Default)]
struct Drawer {
    id: ChatId,
    project: PathBuf,
    loose: bool,
    page: Page,
    commit: TextEdit,
    body: TextEdit,
    split: bool,
    generation: Option<message::Generation>,
    switch_after_create: bool,
    base: TextEdit,
    branch: TextEdit,
    branch_filter: TypeFilter,
    sha: String,
    branch_action: Option<operations::Branch>,
    branch_name: TextEdit,
    log: Option<operations::Log>,
    log_offset: usize,
    amend: Option<(String, TextEdit)>,
    stash_name: TextEdit,
    drop_stash: Option<String>,
    review: review::Draft,
    remote: Option<(String, Changes)>,
    comparison: Option<worktree::Comparison>,
    detail: Option<Detail>,
    confirm: Option<worktree::Action>,
    error: Option<String>,
    error_expanded: bool,
}
#[derive(Clone, Copy)]
enum Discard {
    File,
    Hunk(usize),
}
struct Detail {
    file: File,
    patch: String,
    diff: DiffState,
    note: Option<(crate::references::Code, TextEdit)>,
    confirming: Option<Discard>,
    more_open: bool,
}
impl Drawer {
    fn show(&mut self, file: File, patch: String) {
        let mut diff = DiffState::new(diff::parse(&patch));
        if self.split {
            diff.set_mode(diff::DiffMode::Split);
        }
        self.detail = Some(Detail {
            file,
            patch,
            diff,
            note: None,
            confirming: None,
            more_open: false,
        });
    }
    fn select(&mut self, page: Page) {
        self.generation = None;
        self.page = page;
        self.branch_filter.reset();
        self.branch_action = None;
        self.log = None;
        self.log_offset = 0;
        self.amend = None;
        self.drop_stash = None;
        self.detail = None;
        self.confirm = None;
        self.error = None;
        self.error_expanded = false;
    }
}

#[derive(Default)]
pub struct Panel {
    drawer: Drawer,
    docked: bool,
    drafts: HashMap<PathBuf, (TextEdit, TextEdit)>,
    repo: Option<Repo>,
    scanned: Option<PathBuf>,
    scan_error: Option<String>,
    linked: HashSet<PathBuf>,
    pub(crate) refresh: bool,
    pub(crate) file_revision: u64,
    pub(crate) file_status: HashMap<PathBuf, char>,
    epoch: u64,
    remote: Option<u64>,
    job: Option<Job>,
    reviews: HashMap<ChatId, review::Pending>,
    history: checkpoint::History,
}

#[cfg(not(target_os = "linux"))]
impl Panel {
    pub fn writing(&self) -> bool {
        self.job
            .as_ref()
            .is_some_and(|job| matches!(job.kind, Kind::Write(_) | Kind::Restore(_)))
    }
}

// Local Git commands run serially, off the UI thread. UI reads can be superseded
// by a different project, whereas completed writes must always be reported.
struct Job {
    rx: Receiver<Result<Outcome>>,
    kind: Kind,
}
enum Kind {
    Scan(PathBuf),
    Read(u64),
    Write(u64),
    Check(u64),
    Restore(ChatId),
}
enum Outcome {
    Scan(Box<Repo>),
    Detail(File, String),
    Log(operations::Log),
    Copy(String),
    Prompt(String),
    Done(String),
    Committed,
    Created(PathBuf, String, Option<String>),
    Removed(PathBuf, PathBuf),
    Compare(worktree::Comparison),
    Prepared(checkpoint::Plan),
    Restored,
}

fn run(s: &mut State, kind: Kind, work: impl FnOnce() -> Result<Outcome> + Send + 'static) {
    if s.git.job.is_some() {
        s.toast("Git 正在处理上一项操作，请稍后重试");
        return;
    }
    let wake = s.waker.clone();
    let (tx, rx) = mpsc::channel();
    match thread::Builder::new()
        .name("ciel-git".into())
        .spawn(move || {
            crate::crash::register_thread();
            let _ = tx.send(work());
            if let Some(wake) = wake {
                wake();
            }
        }) {
        Ok(_) => s.git.job = Some(Job { rx, kind }),
        Err(e) => finish_error(s, kind, e.to_string()),
    }
}

fn finish_error(s: &mut State, kind: Kind, error: String) {
    match kind {
        Kind::Scan(project) => {
            s.git.scanned = Some(project);
            s.git.repo = None;
            s.git.file_status.clear();
            s.git.file_revision += 1;
            s.git.drawer.generation = None;
            s.git.scan_error = Some(error);
            s.git.drawer.error_expanded = false;
        }
        Kind::Check(token) => checkpoint::fail(s, token, error),
        Kind::Restore(id) => checkpoint::restore_failed(s, id, error),
        Kind::Read(epoch) | Kind::Write(epoch) if epoch == s.git.epoch && visible(s) => {
            s.git.drawer.generation = None;
            s.git.drawer.error = Some(error);
            s.git.drawer.error_expanded = false;
            s.git.drawer.confirm = None;
        }
        Kind::Read(_) => (),
        Kind::Write(_) => s.notices.report_from("Git 操作失败", error),
    }
}
fn finish(s: &mut State, kind: Kind, result: Result<Outcome>, tx: &mut Tx) {
    let active = match &kind {
        Kind::Read(e) | Kind::Write(e) => *e == s.git.epoch && visible(s),
        _ => true,
    };
    if matches!(kind, Kind::Read(_)) && !active {
        return;
    }
    if matches!(kind, Kind::Write(_) | Kind::Restore(_)) {
        s.git.refresh = true;
    }
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(e) => return finish_error(s, kind, e),
    };
    match outcome {
        Outcome::Scan(repo) => {
            let Kind::Scan(project) = kind else {
                unreachable!()
            };
            let current = &repo.location.current;
            let mut branch_changed = false;
            for chat in s.sessions.iter_mut() {
                if (chat.workspace.project == project || chat.workspace.project == current.path)
                    && chat.workspace.branch != current.name()
                {
                    chat.workspace.branch = current.name().into();
                    branch_changed = true;
                }
            }
            if branch_changed {
                s.nav.invalidate();
            }
            s.git
                .linked
                .extend(repo.trees.iter().skip(1).map(|tree| tree.path.clone()));
            if repo.location.linked() {
                s.git.linked.insert(current.path.clone());
            } else {
                s.git.linked.remove(&current.path);
            }
            let root_changed = s.git.scanned.as_ref() != Some(&project)
                || s.git
                    .repo
                    .as_ref()
                    .is_none_or(|previous| previous.location.current.path != current.path);
            s.git.scanned = Some(project);
            s.git.file_revision += 1;
            s.git.file_status.clear();
            for file in repo.staged.files.iter().chain(&repo.work.files) {
                let path = current.path.join(&file.path);
                for parent in path.ancestors().skip(1).take_while(|p| *p != current.path) {
                    if s.git.file_status.insert(parent.to_owned(), 'M').is_some() {
                        break;
                    }
                }
                s.git.file_status.insert(path, file.status);
            }
            s.git.drawer.log = None;
            s.git.repo = Some(*repo);
            message::accept(s);
            s.git.scan_error = None;
            if root_changed && s.git.scanned.as_ref() == Some(&s.current().workspace.project) {
                checkpoint::rebuild(s, s.sessions.active);
            }
        }
        Outcome::Prompt(prompt) => message::send(s, prompt),
        Outcome::Copy(patch) => view::copy(tx, patch),
        Outcome::Detail(file, patch) => s.git.drawer.show(file, patch),
        Outcome::Log(log) => s.git.drawer.log = Some(log),
        Outcome::Compare(comparison) => {
            s.git.drawer.sha.clear();
            s.git.drawer.select(Page::Compare);
            s.git.drawer.comparison = Some(comparison);
        }
        Outcome::Committed => {
            if active {
                s.git.drawer.commit = TextEdit::default();
                s.git.drawer.body = TextEdit::default();
                s.git.drawer.detail = None;
            }
            s.toast("已创建提交");
        }
        Outcome::Done(message) => {
            if active {
                if s.git.drawer.page == Page::Compare {
                    s.git.drawer.select(Page::Workspace);
                    s.git.drawer.comparison = None;
                } else {
                    s.git.drawer.select(s.git.drawer.page);
                }
            }
            s.toast(message);
        }
        Outcome::Created(path, branch, project_id) => {
            s.git.linked.insert(path.clone());
            if active && s.git.drawer.switch_after_create {
                let id = s.git.drawer.id;
                close(s);
                if id == s.sessions.active
                    && s.sessions[id].workspace.project == s.git.drawer.project
                {
                    s.change_directory(id, path, project_id, branch);
                } else {
                    s.toast("Worktree 已创建，原会话已变更");
                }
                return;
            }
            if active {
                s.new_in(path.clone(), crate::chat::WorkspaceKind::Project, tx);
                if s.current().workspace.project == path {
                    let chat = s.sessions.current_mut();
                    chat.workspace.branch = branch;
                    if project_id.is_some() {
                        chat.workspace.project_id = project_id;
                    }
                    s.nav.invalidate();
                }
            }
            s.toast(format!("已新建 Worktree：{}", path.display()));
        }
        Outcome::Removed(path, main) => {
            s.git.linked.retain(|dir| !dir.starts_with(&path));
            if active && s.current().workspace.project.starts_with(&path) {
                s.new_in(main, crate::chat::WorkspaceKind::Project, tx);
            }
            s.toast("已清理 Worktree，分支已保留");
        }
        Outcome::Prepared(plan) => {
            let Kind::Check(token) = kind else {
                unreachable!()
            };
            checkpoint::prepared(s, token, plan);
        }
        Outcome::Restored => {
            let Kind::Restore(id) = kind else {
                unreachable!()
            };
            checkpoint::restored(s, id);
        }
    }
}

fn target(s: &State) -> &Path {
    if visible(s) {
        &s.git.drawer.project
    } else {
        &s.current().workspace.project
    }
}
fn repository(s: &State) -> Option<&Repo> {
    s.git
        .repo
        .as_ref()
        .filter(|_| s.git.scanned.as_deref() == Some(target(s)))
}
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if s.git.docked && s.sessions.active != s.git.drawer.id {
        s.git.docked = false;
    }
    if !visible(s) {
        s.git.drawer.generation = None;
        s.git.history.sessions.clear();
        s.git.history.live.clear();
    }
    let mut changed = message::poll(s);
    if let Some(job) = &s.git.job {
        let result = match job.rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return changed,
            Err(mpsc::TryRecvError::Disconnected) => Err("Git 后台任务中断".into()),
        };
        let kind = s.git.job.take().unwrap().kind;
        finish(s, kind, result, tx);
        changed = true;
    }
    if s.git.job.is_some() || checkpoint::poll(s) {
        return changed;
    }
    let open = visible(s) || s.menu == Some(Menu::Tree) || crate::sidebar::choosing_workspace(s);
    if (rune::is_headless()
        || s.current().workspace.loose && s.current().workspace.branch.is_empty()
        || !tx.window_visible())
        && !open
    {
        return changed;
    }
    let project = target(s);
    if !project.as_os_str().is_empty()
        && (s.git.refresh || s.git.scanned.as_deref() != Some(project))
    {
        let project = project.to_owned();
        s.git.refresh = false;
        run(s, Kind::Scan(project.clone()), move || {
            Repo::read(&project).map(Box::new).map(Outcome::Scan)
        });
        changed |= open;
    } else if visible(s)
        && s.git.drawer.page == Page::Log
        && s.git.drawer.log.is_none()
        && s.git.drawer.error.is_none()
        && let Some(repo) = repository(s)
    {
        let tree = repo.location.current.clone();
        let offset = s.git.drawer.log_offset;
        run(s, Kind::Read(s.git.epoch), move || {
            operations::Log::read(&tree, offset).map(Outcome::Log)
        });
        changed = true;
    }
    changed
}

pub(crate) fn workspaces(s: &State) -> impl Iterator<Item = (&Path, &str, bool, bool)> {
    s.git
        .repo
        .iter()
        .filter(|_| s.git.scanned.as_ref() == Some(&s.current().workspace.project))
        .flat_map(|repo| {
            repo.trees.iter().map(|tree| {
                (
                    tree.path.as_path(),
                    tree.name(),
                    tree.path == repo.location.main.path,
                    tree.path == repo.location.current.path,
                )
            })
        })
}

pub(crate) fn create_for_chat(s: &mut State) {
    let id = s.sessions.active;
    if let Some(reason) = s.directory_blocker(id) {
        return s.toast(reason);
    }
    s.open_workspace(s.current().workspace.project.clone(), false);
    s.git.drawer.switch_after_create = s.current().meta.thread.is_some();
}

pub(crate) fn directory_busy(s: &State, id: ChatId) -> bool {
    s.git.reviews.contains_key(&id)
        || s.git.job.as_ref().is_some_and(|job| {
            matches!(job.kind, Kind::Write(_) | Kind::Restore(_) | Kind::Check(_))
        })
}

pub(crate) fn directory_changed(s: &mut State, id: ChatId) {
    if s.sessions.active == id {
        s.git.refresh = true;
        s.git.file_status.clear();
        s.git.file_revision += 1;
        if visible(s) && s.git.drawer.id == id {
            let chat = &s.sessions[id];
            s.git_drawer(
                id,
                chat.workspace.project.clone(),
                chat.workspace.loose,
                Page::Work,
            );
        }
    }
    checkpoint::rebuild(s, id);
}

pub fn is_worktree(s: &State, id: ChatId) -> bool {
    let path = &s.sessions[id].workspace.project;
    s.git.linked.iter().any(|p| path.starts_with(p))
        || path
            .ancestors()
            .filter_map(|p| p.file_name()?.to_str())
            .any(|name| {
                name.rsplit_once(".ciel-worktree-")
                    .is_some_and(|(_, suffix)| {
                        !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_hexdigit())
                    })
            })
}
impl State {
    fn git_drawer(&mut self, id: ChatId, project: PathBuf, loose: bool, page: Page) {
        self.git.epoch += 1;
        self.git.remote = None;
        let old = &mut self.git.drawer;
        let split = old.split;
        if !old.commit.text.is_empty() || !old.body.text.is_empty() {
            self.git.drafts.insert(
                old.project.clone(),
                (
                    std::mem::take(&mut old.commit),
                    std::mem::take(&mut old.body),
                ),
            );
        }
        let (commit, body) = self.git.drafts.remove(&project).unwrap_or_default();
        self.git.drawer = Drawer {
            commit,
            body,
            split,
            id,
            project,
            loose,
            page,
            ..Default::default()
        };
        checkpoint::ensure_session(self, id);
        self.git.refresh = true;
        self.menu = (!self.git.docked).then_some(Menu::Git);
    }
    pub fn open_git(&mut self, id: ChatId) {
        if visible(self) && self.git.drawer.id == id {
            close(self);
            return;
        }
        let chat = &self.sessions[id];
        let initial = if self.git.scanned.as_ref() == Some(&chat.workspace.project)
            && self
                .git
                .repo
                .as_ref()
                .is_some_and(|r| r.work.files.is_empty() && !r.staged.files.is_empty())
        {
            Page::Staged
        } else {
            Page::Work
        };
        self.git_drawer(
            id,
            chat.workspace.project.clone(),
            chat.workspace.loose,
            initial,
        );
    }
    pub fn open_review(&mut self) {
        let chat = self.current();
        self.git_drawer(
            self.sessions.active,
            chat.workspace.project.clone(),
            chat.workspace.loose,
            Page::Review,
        );
    }
    pub fn open_workspace(&mut self, project: PathBuf, loose: bool) {
        self.git_drawer(self.sessions.active, project, loose, Page::Workspace);
    }
}
fn page(s: &mut State, page: Page) {
    s.git.drawer.select(page);
    if page == Page::Session {
        checkpoint::ensure_session(s, s.git.drawer.id);
    }
    s.git.epoch += 1;
    s.git.remote = None;
    if page == Page::Remote {
        s.git.remote = Some(s.git.epoch);
        s.git.drawer.remote = None;
        s.request(
            RpcRequest::Git(Request::Remote(s.git.epoch)),
            json!({"cwd":s.git.drawer.project}),
        );
    }
}
fn write(s: &mut State, action: impl FnOnce(Location) -> Result<Outcome> + Send + 'static) {
    s.git.drawer.generation = None;
    let location = repository(s).unwrap().location.clone();
    if busy(s, &location.current.path) {
        s.toast("此工作区有正在执行的任务，请先等待结束");
        return;
    }
    run(s, Kind::Write(s.git.epoch), move || {
        location.verify()?;
        action(location)
    })
}

fn busy(s: &State, root: &Path) -> bool {
    s.sessions.iter().any(|c| {
        c.workspace.project.starts_with(root)
            && (c.busy() || c.waiting() || c.meta.status == "active")
    })
}

pub fn response(s: &mut State, req: Request, r: &Value) {
    match req {
        Request::Remote(epoch) => {
            if s.git.remote != Some(epoch) {
                return;
            }
            s.git.remote = None;
            if let (Some(sha), Some(patch)) = (r["sha"].as_str(), r["diff"].as_str()) {
                s.git.drawer.remote = Some((sha.into(), Changes::parse(patch.into())));
            } else {
                s.git.drawer.error = Some("远端差异响应缺少基准提交或补丁".into());
            }
        }
        Request::History(token) => checkpoint::page(s, token, r),
        _ => review::response(s, req, r),
    }
}
pub fn failed(s: &mut State, req: Request, error: &Value) {
    let message = format!(
        "{}：{}",
        req.method(),
        error["message"].as_str().unwrap_or("请求失败")
    );
    match req {
        Request::Remote(epoch) => {
            if s.git.remote == Some(epoch) {
                s.git.remote = None;
                s.git.drawer.error = Some(message);
                s.git.drawer.error_expanded = false;
            }
        }
        Request::History(token) => checkpoint::fail(s, token, message),
        Request::Start(id, _) | Request::Resume(id) | Request::Review(id) => {
            review::fail(s, req, id, message)
        }
    }
}
pub fn notify(s: &mut State, method: &str, p: &Value) {
    let Some(id) = p["threadId"]
        .as_str()
        .and_then(|thread| s.sessions.threads.get(thread))
        .copied()
    else {
        return;
    };
    checkpoint::notify(s, id, method, p);
    let file_change = method == "item/fileChange/patchUpdated"
        || (method == "item/completed" && p["item"]["type"] == "fileChange");
    if (file_change || matches!(method, "turn/completed" | "thread/reverted"))
        && (s.sessions[id].workspace.project == target(s)
            || repository(s).is_some_and(|r| {
                s.sessions[id]
                    .workspace
                    .project
                    .starts_with(&r.location.current.path)
            }))
    {
        s.git.refresh = true;
    }
}
pub fn disconnect(s: &mut State) {
    s.git.drawer.generation = None;
    s.git.remote = None;
    for (id, pending) in s.git.reviews.drain() {
        if pending.loading {
            s.sessions[id].history.loading = false;
        }
    }
    s.git.history.disconnect();
}
