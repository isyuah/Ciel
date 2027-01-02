use super::{Group, browser::pages, catalog, export, listing, send};
use crate::ChatId;
use crate::{Menu, State};
use rune::Tx;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, hash_map::Entry};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifecycle {
    Archive,
    Unarchive,
    Delete,
}

#[derive(Clone, Copy, Debug)]
pub enum Request {
    Projects(u64),
    ProjectThreads(u64),
    Visited,
    Create,
    Import,
    UpdateProject,
    MoveProject,
    DeleteProject,
    Sections(u64),
    Members(u64, usize),
    CreateSection(Option<ChatId>),
    UpdateSection,
    DeleteSection,
    MoveThread(ChatId),
    Assign(ChatId),
    Name(ChatId),
    Read(ChatId, Option<bool>),
    Mark(ChatId),
    Archives(u64),
    Lifecycle(ChatId, Lifecycle),
    Export(ChatId),
    ActiveTurn(ChatId),
}
impl Request {
    pub fn method(self) -> &'static str {
        match self {
            Self::Projects(_) => "project/list",
            Self::Create => "project/create",
            Self::Import => "project/import",
            Self::UpdateProject => "project/update",
            Self::MoveProject => "project/move",
            Self::DeleteProject => "project/delete",
            Self::Sections(_) => "threadSection/list",
            Self::CreateSection(_) => "threadSection/create",
            Self::UpdateSection => "threadSection/update",
            Self::DeleteSection => "threadSection/delete",
            Self::MoveThread(_) => "thread/section/move",
            Self::Members(..) | Self::Archives(_) | Self::ProjectThreads(_) | Self::Visited => {
                "thread/list"
            }
            Self::Assign(_) => "thread/metadata/update",
            Self::Name(_) => "thread/name/set",
            Self::Read(..) => "thread/read",
            Self::Mark(_) => "thread/readState/update",
            Self::Lifecycle(_, Lifecycle::Archive) => "thread/archive",
            Self::Lifecycle(_, Lifecycle::Unarchive) => "thread/unarchive",
            Self::Lifecycle(_, Lifecycle::Delete) => "thread/delete",
            Self::Export(_) | Self::ActiveTurn(_) => "thread/turns/list",
        }
    }
}
#[derive(Default)]
pub(super) struct Sessions {
    pub paging: super::paging::Scroll,
    pub cursor: Option<String>,
    pub loading: bool,
    pub retry: bool,
    archive_epoch: u64,
    revisions: HashMap<ChatId, String>,
    marking: HashSet<ChatId>,
    names: HashMap<ChatId, String>,
    reload: HashMap<ChatId, u64>,
    lifecycle: HashMap<ChatId, Lifecycle>,
    fallback: Option<ChatId>,
    last_visible: Option<ChatId>,
    pending_read: Option<ChatId>,
}
impl super::Navigation {
    pub(crate) fn deleting(&self, id: ChatId) -> bool {
        self.sessions.lifecycle.get(&id) == Some(&Lifecycle::Delete)
    }
}
pub fn ready(s: &mut State) {
    catalog::projects(s);
    catalog::sections(s);
    pages::restore_visits(s);
    if s.prefs.tasks.enabled || s.prefs.tasks.has_reminders() {
        pages::restore_tasks(s);
    }
    if s.nav.browser.is_some() {
        pages::load(s);
    }
    if s.nav.archived {
        archives(s, true);
    }
}
pub fn disconnect(s: &mut State) {
    if let Some(browser) = &mut s.nav.browser {
        browser.pages = Default::default();
        s.nav.invalidate();
    }
    s.nav.catalog.reset();
    s.nav.sessions = Sessions::default();
    s.nav.exports.clear();
    s.nav.undo = None;
    s.nav.open_dir = None;
}
pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    if let Some(id) = s.nav.sessions.fallback.take()
        && s.sessions.active == id
    {
        if let Some(dest) = listing::neighbor(s, id) {
            s.select(dest, tx);
        } else {
            s.new_chat(tx);
        }
        changed = true;
    }
    let mut reload = vec![];
    s.nav.sessions.reload.retain(|&id, generation| {
        let c = &s.sessions[id];
        if c.meta.deleted || c.history.generation() != *generation {
            return false;
        }
        if c.history.loading {
            return true;
        }
        reload.push(id);
        false
    });
    for id in reload {
        reverted(s, id);
        changed = true;
    }
    let visible = crate::desktop::visible_active_chat(s);
    let became_visible = visible.is_some() && visible != s.nav.sessions.last_visible;
    s.nav.sessions.last_visible = visible;
    if let Some(id) = visible
        && !s.sessions[id].meta.deleted
        && s.sessions[id].meta.thread.is_some()
        && s.sessions[id].history.loaded
    {
        let should_read = s.nav.sessions.pending_read == Some(id)
            || (became_visible && s.sessions[id].meta.unread);
        if should_read {
            s.nav.sessions.pending_read = None;
            if s.sessions[id].meta.unread {
                mark(s, id, false);
                changed = true;
            }
        }
    }
    changed
}

pub fn receipts(s: &mut State, states: &Value) {
    if let Some(entries) = states.as_object() {
        for (thread, state) in entries {
            apply_receipt(s, thread, state);
        }
    }
}
pub fn receipt(s: &mut State, thread: &Value, state: &Value) {
    if let Some(thread) = thread.as_str() {
        apply_receipt(s, thread, state);
    }
}
fn apply_receipt(s: &mut State, thread: &str, state: &Value) {
    if let (Some(&id), Some(revision), Some(first)) = (
        s.sessions.threads.get(thread),
        state["revision"].as_str(),
        state.get("firstUnread"),
    ) && !s.sessions[id].meta.deleted
    {
        s.nav.sessions.revisions.insert(id, revision.to_owned());
        let unread = !first.is_null();
        if s.sessions[id].meta.unread != unread {
            s.sessions[id].meta.unread = unread;
            s.nav.activity_changed();
        }
    }
}
pub fn selected(s: &mut State, id: ChatId) {
    super::tasks::selected(s, id);
    let c = &s.sessions[id];
    if c.meta.archived && !s.nav.archived {
        s.nav.archived = true;
        archives(s, true);
    } else if !c.meta.archived && s.nav.archived {
        s.nav.invalidate();
        s.nav.archived = false;
    }
    let unread = {
        let c = &s.sessions[id];
        let mut reopened = false;
        let inline = !s.prefs.tasks.enabled
            && s.prefs.project_view
            && !s.prefs.project_flyout
            && s.nav.browser.is_none();
        if inline
            && let Some(project) = &c.workspace.project_id
            && s.nav.closed.remove(&Group::Project(project.clone()))
        {
            reopened = true;
        }
        if inline
            && let Some(section) = c.workspace.section["id"].as_str()
            && s.nav.closed.remove(&Group::Section(section.to_owned()))
        {
            reopened = true;
        }
        let unread = c.meta.unread && !c.meta.deleted && c.meta.thread.is_some();
        if reopened {
            s.nav.invalidate();
            super::persist_closed(s);
        }
        unread
    };
    let visible = crate::desktop::visible_active_chat(s);
    let restoring = s.sessions.restoring_select;
    if restoring {
        // Sync last_visible on automatic startup restore so a freshly relaunched
        // focused window does not immediately clear unread before the user interacts.
        s.nav.sessions.last_visible = visible;
        s.nav.sessions.pending_read = None;
    } else if unread {
        if visible == Some(id) && s.sessions[id].history.loaded {
            s.nav.sessions.pending_read = None;
            mark(s, id, false);
        } else {
            s.nav.sessions.pending_read = Some(id);
        }
    } else if s.nav.sessions.pending_read == Some(id) {
        s.nav.sessions.pending_read = None;
    }
}
fn read(s: &mut State, id: ChatId, unread: Option<bool>) {
    send(
        s,
        Request::Read(id, unread),
        json!({"threadId":s.sessions[id].meta.thread,"includeTurns":false}),
    );
}
pub fn mark_read(s: &mut State, id: ChatId) {
    if s.nav.sessions.pending_read == Some(id) {
        s.nav.sessions.pending_read = None;
    }
    if s.sessions[id].meta.unread
        && !s.sessions[id].meta.deleted
        && s.sessions[id].meta.thread.is_some()
    {
        mark(s, id, false);
    }
}
pub(super) fn mark(s: &mut State, id: ChatId, unread: bool) {
    if unread && s.nav.sessions.pending_read == Some(id) {
        s.nav.sessions.pending_read = None;
    }
    if !s.nav.sessions.marking.insert(id) {
        return;
    }
    if let Some(revision) = s.nav.sessions.revisions.get(&id) {
        let operation = if unread { "unread" } else { "read" };
        let params = json!({"threadId":s.sessions[id].meta.thread,"operation":{"type":operation},"expectedRevision":revision});
        send(s, Request::Mark(id), params);
    } else {
        read(s, id, Some(unread));
    }
}
fn read_response(s: &mut State, id: ChatId, unread: Option<bool>, r: &Value) {
    if unread.is_some() {
        s.nav.sessions.marking.remove(&id);
    }
    if s.sessions[id].meta.deleted {
        return;
    }
    let thread = &r["thread"];
    if thread["id"].as_str() != s.sessions[id].meta.thread.as_deref() {
        s.toast("读取的会话 ID 不匹配");
        return;
    }
    s.register(thread);
    receipt(s, &thread["id"], &r["readState"]);
    if let Some(unread) = unread
        && s.sessions[id].meta.unread != unread
    {
        if r["readState"]["revision"].is_string() {
            mark(s, id, unread);
        } else if s.sessions.active == id && !unread {
            s.sessions[id].meta.unread = false;
            s.nav.activity_changed();
        } else {
            s.toast("此对话暂不支持同步已读状态");
        }
    }
}
pub(super) fn rename(s: &mut State, id: ChatId, name: String) {
    if s.nav.sessions.names.contains_key(&id) {
        s.toast("正在保存标题");
        return;
    }
    let params = json!({"threadId":s.sessions[id].meta.thread,"name":name});
    s.nav.sessions.names.insert(id, name);
    send(s, Request::Name(id), params);
}
pub(super) fn assign(s: &mut State, id: ChatId, project: &str) {
    if s.sessions[id].switching_directory() {
        return s.toast("正在切换工作目录");
    }
    send(
        s,
        Request::Assign(id),
        json!({"threadId":s.sessions[id].meta.thread,"projectId":project}),
    );
}
fn assigned(s: &mut State, id: ChatId, project: &Value) {
    let project = project
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    if project.is_none()
        && s.prefs
            .detached_threads
            .insert(s.sessions[id].meta.thread.clone().unwrap())
    {
        s.save_prefs();
    }
    catalog::resolve_project(s, id, project);
    if s.sessions[id]
        .workspace
        .server_project
        .as_ref()
        .is_some_and(|key| s.nav.catalog.project(key).is_none())
    {
        catalog::projects(s);
    }
}

pub(super) fn toggle_archives(s: &mut State, tx: &mut Tx) {
    super::tasks::finish_selection(s);
    s.nav.classic = Default::default();
    s.nav.browser = None;
    s.nav.query = Default::default();
    s.nav.invalidate();
    s.nav.archived = !s.nav.archived;
    tx.scroll_to_y("history", 0.);
    if s.nav.archived {
        archives(s, true);
    }
}
pub(super) fn archives(s: &mut State, refresh: bool) {
    s.nav.invalidate();
    let state = &mut s.nav.sessions;
    if refresh {
        state.archive_epoch += 1;
        state.cursor = None;
    } else if state.loading {
        return;
    }
    if state.retry {
        s.notices
            .clear_error_from(Request::Archives(state.archive_epoch).method());
    }
    state.loading = true;
    state.retry = false;
    let params = json!({"archived":true,"limit":80,"cursor":state.cursor,"sortKey":"recency_at","modelProviders":[],"sourceKinds":["cli","appServer","vscode","subAgentThreadSpawn"]});
    let epoch = state.archive_epoch;
    send(s, Request::Archives(epoch), params);
}
fn archived_page(s: &mut State, epoch: u64, r: &Value) -> Result<(), String> {
    if s.nav.sessions.archive_epoch != epoch {
        return Ok(());
    }
    let (data, next) = crate::rpc::thread_page(r, s.nav.sessions.cursor.as_deref())?;
    for t in data {
        let thread = t["id"].as_str().unwrap();
        s.register(t);
        let id = s.sessions.threads[thread];
        s.sessions[id].meta.archived = true;
    }
    receipts(s, &r["readStates"]);
    s.nav.sessions.cursor = next;
    s.nav.sessions.loading = false;
    Ok(())
}
pub(super) fn archive(s: &mut State, id: ChatId, archived: bool) {
    let action = if archived {
        Lifecycle::Archive
    } else {
        Lifecycle::Unarchive
    };
    lifecycle(s, id, action);
}
pub(super) fn lifecycle(s: &mut State, id: ChatId, action: Lifecycle) {
    if s.sessions[id].switching_directory() {
        return s.toast("正在切换工作目录");
    }
    if action == Lifecycle::Delete && s.workbench.unsaved(id) {
        s.toast("请先保存或关闭对话中的未保存文件");
        return;
    }
    let Entry::Vacant(slot) = s.nav.sessions.lifecycle.entry(id) else {
        s.toast("正在处理该对话");
        return;
    };
    slot.insert(action);
    let req = Request::Lifecycle(id, action);
    if action == Lifecycle::Delete {
        s.notices.clear_error_from(req.method());
        s.nav.invalidate();
    }
    send(s, req, json!({"threadId":s.sessions[id].meta.thread}));
}
fn archived(s: &mut State, id: ChatId, archived: bool) {
    s.nav.invalidate();
    if s.sessions[id].meta.deleted || s.sessions[id].meta.archived == archived {
        return;
    }
    s.sessions[id].meta.archived = archived;
    if archived {
        super::tasks::archived(s, id);
        s.sessions[id].session.subscription = crate::chat::Subscription::Inactive;
        s.sessions[id].outbox.state.pause();
    } else if s.nav.undo.is_some_and(|(target, _)| target == id) {
        s.nav.undo = None;
    }
    if id == s.sessions.active && !archived {
        s.nav.archived = false;
    }
    if s.nav.sessions.loading {
        archives(s, true);
    }
}
fn closed(s: &mut State, id: ChatId) {
    s.nav.invalidate();
    s.workbench.revoke_browser(id);
    let c = &mut s.sessions[id];
    c.session.subscription = crate::chat::Subscription::Inactive;
    c.turn_state.compacting = false;
    c.meta.status = "notLoaded".into();
    c.clear_retry_notice();
    c.turn_state.approvals.clear();
    c.outbox.state.finish_stop();
    if let Some(turn) = c.turn_state.id.take() {
        c.history.finish_turn(&turn);
    }
    if !c.outbox.queue.is_empty() {
        c.outbox.state.pause();
    }
}
fn deleted(s: &mut State, id: ChatId) {
    s.nav.invalidate();
    if s.sessions[id].meta.deleted {
        return;
    }
    // Either the notification or the request response can arrive first.
    if s.nav.sessions.lifecycle.remove(&id) == Some(Lifecycle::Delete) {
        s.toast("已删除对话");
    }
    let next = (s.sessions.active == id)
        .then(|| listing::neighbor(s, id))
        .flatten();
    closed(s, id);
    s.delete_conversation(id);
    s.discard_history(id);
    crate::workbench::discard(s, id);
    let c = &mut s.sessions[id];
    c.turn_state.retry = None;
    c.outbox.delivery = Default::default();
    c.outbox.state.pause();
    let thread = c.meta.thread.as_ref().unwrap();
    let visited = s.prefs.visits.remove(thread).is_some();
    let pinned = s.prefs.pinned.remove(thread);
    let ordered = s.prefs.thread_order.remove(thread).is_some();
    let plan = s.prefs.plan_threads.remove(thread);
    let browser = s.prefs.browser.remove_thread(thread);
    if s.prefs.detached_threads.remove(thread) || pinned || plan || visited || browser || ordered {
        s.save_prefs();
    }
    s.sessions.recent.retain(|&i| i != id);
    s.nav.exports.remove(&id);
    s.nav.sessions.revisions.remove(&id);
    if s.nav.undo.is_some_and(|(target, _)| target == id) {
        s.nav.undo = None;
    }
    if s.nav.rename == Some(id) {
        s.nav.rename = None;
    }
    if s.menu == Some(Menu::Sidebar) && s.nav.menu.targets_chat(id) {
        s.menu = None;
    }
    s.tip = None;
    if s.sessions.active == id {
        s.sessions.select_branch = next.map(|dest| (id, dest));
        s.nav.sessions.fallback = Some(id);
    }
}
fn reverted(s: &mut State, id: ChatId) {
    let c = &s.sessions[id];
    if c.history.loading && !s.fetching_history(id) {
        s.nav.sessions.reload.insert(id, c.history.generation());
        return;
    }
    s.reset_after_revert(id);
    if s.sessions.active == id {
        s.load_turns(id);
    }
    read(s, id, None);
}
pub(super) fn stop(s: &mut State, id: ChatId) {
    if s.sessions[id].busy() {
        s.stop_chat(id);
    } else {
        send(
            s,
            Request::ActiveTurn(id),
            json!({"threadId":s.sessions[id].meta.thread,"sortDirection":"desc","limit":1,"itemsView":"notLoaded"}),
        );
    }
}
fn active_turn(s: &mut State, id: ChatId, r: &Value) {
    let last = &r["data"][0];
    let c = &mut s.sessions[id];
    if !c.meta.deleted
        && last["status"] == "inProgress"
        && let Some(turn) = last["id"].as_str()
        && c.turn_state
            .id
            .as_deref()
            .is_none_or(|current| current == turn)
        && c.turn_state.completed.as_deref() != Some(turn)
    {
        c.turn_state.id = Some(turn.to_owned());
        s.stop_chat(id);
    } else {
        s.toast("该任务已结束");
    }
}

pub fn notify(s: &mut State, method: &str, p: &Value) {
    if matches!(
        method,
        "project/changed"
            | "thread/section/changed"
            | "thread/name/updated"
            | "turn/started"
            | "turn/completed"
    ) {
        s.nav.invalidate();
    }
    if matches!(
        method,
        "thread/status/changed" | "thread/compacted" | "serverRequest/resolved"
    ) {
        s.nav.activity_changed();
    }
    if method == "project/changed" {
        catalog::project_changed(s, p);
        return;
    }
    let Some(thread) = p["threadId"].as_str() else {
        return;
    };
    if !s.sessions.threads.contains_key(thread) {
        match method {
            "thread/deleted" => s.register(&json!({"id":thread})),
            "thread/unarchived" | "thread/project/updated" => {
                s.preview_thread(thread);
                return;
            }
            "thread/archived" if s.nav.archived => {
                archives(s, true);
                return;
            }
            "thread/section/changed" => {
                catalog::sections(s);
                return;
            }
            _ => return,
        }
    }
    let id = s.sessions.threads[thread];
    if s.sessions[id].meta.deleted {
        return;
    }
    match method {
        "turn/started" => super::tasks::started(s, id),
        "thread/project/updated" if s.sessions[id].switching_directory() => (),
        "thread/project/updated" => assigned(s, id, &p["projectId"]),
        "thread/section/changed" => {
            catalog::set_section(s, id, p["sectionId"].as_str());
            catalog::sections(s);
        }
        "thread/archived" => archived(s, id, true),
        "thread/unarchived" => archived(s, id, false),
        "thread/deleted" => deleted(s, id),
        "thread/closed" if s.eviction_closed(id) => {
            s.sessions[id].meta.status = "notLoaded".into();
            s.nav.invalidate();
        }
        "thread/closed" => closed(s, id),
        "thread/reverted" => reverted(s, id),
        "thread/readState/changed" => apply_receipt(s, thread, &p["readState"]),
        "turn/completed" if p["turn"]["status"] == "completed" => {
            if let Some(time) = p["turn"]["completedAt"].as_i64() {
                let c = &mut s.sessions[id];
                c.meta.updated = c.meta.updated.max(time);
            }
            let viewing =
                crate::desktop::visible_active_chat(s) == Some(id) && s.sessions[id].history.loaded;
            if !viewing {
                s.sessions[id].meta.unread = true;
                s.nav.sessions.revisions.remove(&id);
                if id == s.sessions.active {
                    s.nav.sessions.pending_read = Some(id);
                }
            } else if s.sessions[id].meta.unread {
                s.nav.sessions.pending_read = None;
                mark(s, id, false);
            } else {
                // If thread/readState/changed arrives right after turn/completed,
                // clear it on the next poll while the chat remains focused and visible.
                s.nav.sessions.pending_read = Some(id);
            }
        }
        _ => (),
    }
}

pub fn response(s: &mut State, req: Request, r: &Value) {
    if !matches!(
        req,
        Request::Export(_) | Request::Mark(_) | Request::Read(..)
    ) {
        s.nav.invalidate();
    }
    let result = match req {
        Request::ProjectThreads(ticket) => pages::response(s, Some(ticket), r),
        Request::Visited => pages::response(s, None, r),
        Request::Archives(epoch) => archived_page(s, epoch, r),
        Request::Export(id) => export::page(s, id, r),
        Request::ActiveTurn(id) => return active_turn(s, id, r),
        Request::Assign(id) => return assigned(s, id, &r["thread"]["projectId"]),
        Request::Name(id) => {
            s.sessions[id].meta.name = s.nav.sessions.names.remove(&id).unwrap();
            return;
        }
        Request::Read(id, unread) => return read_response(s, id, unread, r),
        Request::Mark(id) => {
            s.nav.sessions.marking.remove(&id);
            let thread = s.sessions[id].meta.thread.clone().unwrap();
            return apply_receipt(s, &thread, &r["readState"]);
        }
        Request::Lifecycle(id, Lifecycle::Archive) => {
            s.nav.sessions.lifecycle.remove(&id);
            archived(s, id, true);
            if !s.sessions[id].meta.deleted {
                s.nav.undo = Some((id, None));
                s.sidebar = true;
            }
            return;
        }
        Request::Lifecycle(id, Lifecycle::Unarchive) => {
            s.nav.sessions.lifecycle.remove(&id);
            s.register(&r["thread"]);
            archived(s, id, false);
            s.toast("已取消归档");
            return;
        }
        Request::Lifecycle(id, Lifecycle::Delete) => return deleted(s, id),
        _ => catalog::response(s, req, r),
    };
    if let Err(message) = result {
        failed(s, req, &json!({"message":message}));
    }
}
pub fn failed(s: &mut State, req: Request, error: &Value) {
    s.nav.invalidate();
    match req {
        Request::ProjectThreads(ticket) => {
            if !pages::failed(s, ticket) {
                return;
            }
        }
        Request::Archives(epoch) => {
            if epoch != s.nav.sessions.archive_epoch {
                return;
            }
            s.nav.sessions.loading = false;
            s.nav.sessions.retry = true;
        }
        Request::Name(id) => {
            s.nav.sessions.names.remove(&id);
        }
        Request::Export(id) => {
            s.nav.exports.remove(&id);
        }
        Request::Lifecycle(id, action) => {
            s.nav.sessions.lifecycle.remove(&id);
            if action == Lifecycle::Delete {
                if s.sessions[id].meta.deleted {
                    return;
                }
                let reason = error["message"].as_str().unwrap_or("请求失败");
                let title = s.sessions[id].title();
                s.notices
                    .report_from(req.method(), format!("删除“{title}”失败，{reason}"));
                return;
            }
        }
        Request::Mark(id) => {
            s.nav.sessions.marking.remove(&id);
            s.nav.sessions.revisions.remove(&id);
            if s.rpc.ready && !s.sessions[id].meta.deleted {
                read(s, id, None);
            }
        }
        Request::Read(id, Some(_)) => {
            s.nav.sessions.marking.remove(&id);
        }
        _ => catalog::failed(s, req),
    }
    let message = error["message"].as_str().unwrap_or("请求失败");
    s.notices.report_from(req.method(), message);
}
