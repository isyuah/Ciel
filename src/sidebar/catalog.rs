use super::{Group, Request, receipts, send};
use crate::ChatId;
use crate::State;
use rune::Tx;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

// The app-server reserves this UUID even when the display language changes.
pub(super) const PINNED: &str = "01984de2-8f74-7c91-a3b2-5c5e937cf318";

pub fn server_pins(s: &State) -> bool {
    s.nav.catalog.section(PINNED).is_some()
}

pub fn pinned(s: &State, id: ChatId) -> bool {
    if s.prefs.tasks.enabled {
        return s.prefs.tasks.item(&super::tasks::key_for(s, id)).pinned;
    }
    pinned_with_source(s, id, server_pins(s))
}

pub(super) fn pinned_with_source(s: &State, id: ChatId, server_pins: bool) -> bool {
    let c = &s.sessions[id];
    if server_pins {
        c.workspace.section["id"] == PINNED
    } else {
        c.meta
            .thread
            .as_ref()
            .is_some_and(|key| s.prefs.pinned.contains(key))
    }
}

pub fn toggle_pin(s: &mut State, id: ChatId) {
    if s.prefs.tasks.enabled {
        return super::tasks::toggle_pin(s, super::tasks::key_for(s, id));
    }
    s.nav.invalidate();
    if server_pins(s) {
        let section = (!pinned(s, id)).then(|| PINNED.to_owned());
        move_thread(s, id, section, None);
    } else {
        let thread = s.sessions[id].meta.thread.as_ref().unwrap();
        if !s.prefs.pinned.remove(thread) {
            s.prefs.pinned.insert(thread.clone());
        }
        s.save_prefs();
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Project {
    pub id: String,
    pub name: String,
    pub roots: Vec<Root>,
    pub recency_at: Option<i64>,
}
#[derive(Deserialize, Serialize, Clone)]
pub(super) struct Root {
    pub path: PathBuf,
}
#[derive(Deserialize, Serialize)]
pub(super) struct Section {
    pub id: String,
    pub name: String,
    appearance: Option<Value>,
}

pub(super) struct OpenProject {
    dir: PathBuf,
    draft: Option<DraftOrigin>,
}

struct DraftOrigin {
    id: ChatId,
    project: PathBuf,
    loose: bool,
    thread: Option<String>,
}

impl OpenProject {
    fn new(s: &State, dir: PathBuf, draft: Option<ChatId>) -> Self {
        let draft = draft.map(|id| {
            let workspace = &s.sessions[id].workspace;
            DraftOrigin {
                id,
                project: workspace.project.clone(),
                loose: workspace.loose,
                thread: s.sessions[id].meta.thread.clone(),
            }
        });
        Self { dir, draft }
    }

    pub(super) fn finish(self, s: &mut State, tx: &mut Tx) {
        let Some(origin) = self.draft else {
            new_chat(s, self.dir, tx);
            return;
        };
        // A later workspace choice takes precedence over a delayed project/create reply.
        let chat = &s.sessions[origin.id];
        if chat.meta.deleted
            || chat.meta.thread != origin.thread
            || chat.workspace.loose != origin.loose
            || chat.workspace.project != origin.project
        {
            s.toast("项目已添加，原会话已变更");
            return;
        }
        if origin.thread.is_some() {
            if origin.id == s.sessions.active {
                let project = project_id(s, &self.dir);
                s.change_directory(origin.id, self.dir, project, String::new());
            } else {
                s.toast("项目已添加，当前会话已变更");
            }
            return;
        }
        let kind = crate::chat::WorkspaceKind::Project;
        if origin.id == s.sessions.active {
            s.switch_workspace(self.dir, kind, tx);
        } else if chat.can_move_draft() {
            s.move_local_session(origin.id, self.dir, kind);
        } else {
            s.toast("项目已添加，原会话有待处理的消息");
        }
    }
}

#[derive(Default)]
pub(super) struct Catalog {
    pub projects: Vec<Project>,
    pub sections: Vec<Section>,
    pub positions: HashMap<String, usize>,
    roots: HashMap<PathBuf, usize>,
    project_indices: HashMap<String, usize>,
    pub qualifiers: HashMap<String, String>,
    projects_pending: Vec<Project>,
    sections_pending: Vec<Section>,
    project_epoch: u64,
    section_epoch: u64,
    loaded: bool,
    pending_open: Option<OpenProject>,
    creating: Option<OpenProject>,
    importing: Option<PathBuf>,
    moving: HashMap<ChatId, Option<String>>,
}

impl Catalog {
    fn disambiguate(&mut self) {
        self.roots.clear();
        self.project_indices.clear();
        for (i, p) in self.projects.iter().enumerate() {
            self.project_indices.insert(p.id.clone(), i);
            for root in &p.roots {
                if !root.path.as_os_str().is_empty() {
                    self.roots.insert(path_key(&root.path), i);
                }
            }
        }
        self.qualifiers.clear();
        let mut groups: HashMap<String, Vec<(&str, &Path)>> = HashMap::new();
        for project in &self.projects {
            if let Some(parent) = project.roots.first().and_then(|r| r.path.parent()) {
                groups
                    .entry(project.name.to_lowercase())
                    .or_default()
                    .push((&project.id, parent));
            }
        }
        for paths in groups.values().filter(|group| group.len() > 1) {
            let mut counts = HashMap::new();
            for &(_, parent) in paths {
                *counts.entry(parent.file_name()).or_insert(0) += 1;
            }
            for &(id, parent) in paths {
                let label = match parent.file_name() {
                    Some(name) if counts[&Some(name)] == 1 => {
                        format!("{}/", name.to_string_lossy())
                    }
                    _ => parent.display().to_string(),
                };
                self.qualifiers.insert(id.to_owned(), label);
            }
        }
    }
    pub(super) fn project_position(&self, id: &str) -> Option<usize> {
        self.project_indices.get(id).copied()
    }
    pub fn project(&self, id: &str) -> Option<&Project> {
        self.project_indices.get(id).map(|&i| &self.projects[i])
    }
    pub fn section(&self, id: &str) -> Option<&Section> {
        self.sections.iter().find(|p| p.id == id)
    }
    pub fn reset(&mut self) {
        self.loaded = false;
        self.projects_pending.clear();
        self.sections_pending.clear();
        self.pending_open = None;
        self.creating = None;
        self.importing = None;
        self.moving.clear();
    }
}

// Compare path components, so a sibling such as /work/app2 never belongs to /work/app.
fn path_key(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let path = path.to_string_lossy();
        let plain = path.strip_prefix(r"\\?\").unwrap_or(&path);
        if let Some(unc) = plain.strip_prefix(r"UNC\") {
            return PathBuf::from(format!(r"\\{}", unc.to_lowercase()));
        }
        PathBuf::from(plain.to_lowercase())
    }
    #[cfg(not(windows))]
    path.to_owned()
}
pub fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}
impl Catalog {
    fn matching(&self, dir: &Path, exact: bool) -> Option<&Project> {
        let path = path_key(dir);
        let mut ancestors = path.ancestors().take(if exact { 1 } else { usize::MAX });
        ancestors.find_map(|dir| self.roots.get(dir).map(|&i| &self.projects[i]))
    }

    fn resolve(&self, c: &mut crate::chat::Chat, detached: &HashSet<String>) {
        if c.meta.thread.is_none() && c.workspace.loose {
            return;
        }
        let removed = c
            .meta
            .thread
            .as_ref()
            .is_some_and(|id| detached.contains(id));
        c.workspace.project_id = c
            .workspace
            .server_project
            .clone()
            .filter(|id| !self.loaded || self.project(id).is_some())
            .or_else(|| {
                if removed {
                    None
                } else {
                    self.matching(&c.workspace.project, false)
                        .map(|p| p.id.clone())
                }
            });
        if c.meta.thread.is_some() {
            c.workspace.loose = c.workspace.project_id.is_none() && !c.workspace.switched;
        }
    }
}

pub fn resolve_project(s: &mut State, id: ChatId, project: Option<String>) {
    s.nav.invalidate();
    let c = &mut s.sessions[id];
    c.workspace.server_project = project.filter(|key| !key.is_empty());
    let attached = c.workspace.server_project.is_some()
        && c.meta
            .thread
            .as_ref()
            .is_some_and(|thread| s.prefs.detached_threads.remove(thread));
    s.nav.catalog.resolve(c, &s.prefs.detached_threads);
    if attached {
        s.save_prefs();
    }
}
pub fn project_id(s: &State, dir: &Path) -> Option<String> {
    s.nav.catalog.matching(dir, false).map(|p| p.id.clone())
}
pub fn project_name(s: &State, id: ChatId) -> String {
    let chat = &s.sessions[id];
    chat.workspace
        .project_id
        .as_deref()
        .and_then(|id| s.nav.catalog.project(id))
        .map(|p| p.name.clone())
        .unwrap_or_default()
}

pub(super) fn projects(s: &mut State) {
    let catalog = &mut s.nav.catalog;
    catalog.project_epoch += 1;
    catalog.projects_pending.clear();
    let epoch = catalog.project_epoch;
    project_page(s, epoch, &Value::Null);
}
fn project_page(s: &mut State, epoch: u64, cursor: &Value) {
    send(
        s,
        Request::Projects(epoch),
        json!({"cursor":cursor,"limit":100,"sortKey":"position","sortDirection":"asc"}),
    );
}

fn projects_loaded(s: &mut State, epoch: u64, r: &Value) -> Result<(), String> {
    if epoch != s.nav.catalog.project_epoch {
        return Ok(());
    }
    let mut page: Vec<Project> =
        serde_json::from_value(r["data"].clone()).map_err(|e| format!("无法解析项目列表，{e}"))?;
    let catalog = &mut s.nav.catalog;
    catalog.projects_pending.append(&mut page);
    if r["nextCursor"].is_string() {
        project_page(s, epoch, &r["nextCursor"]);
        return Ok(());
    }
    let mut ids = HashSet::new();
    catalog
        .projects_pending
        .retain(|p| ids.insert(p.id.clone()));
    catalog.projects = std::mem::take(&mut catalog.projects_pending);
    catalog.disambiguate();
    catalog.loaded = true;
    if s.nav
        .tasks
        .project
        .as_deref()
        .is_some_and(|id| catalog.project(id).is_none())
    {
        s.nav.tasks.project = None;
    }
    for c in s.sessions.iter_mut() {
        catalog.resolve(c, &s.prefs.detached_threads);
    }
    if let Some(dir) = catalog.pending_open.take() {
        create(s, dir);
    }
    migrate(s);
    Ok(())
}

fn project_params(dir: &Path, import: bool) -> Value {
    let name = dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy();
    let key = if import {
        format!("ciel:import:{}", path_key(dir).display())
    } else {
        format!(
            "ciel:create:{}:{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )
    };
    json!({"name":name,"roots":[{"path":dir}],"idempotencyKey":key})
}
fn migrate(s: &mut State) {
    let catalog = &mut s.nav.catalog;
    if catalog.importing.is_some() || catalog.creating.is_some() {
        return;
    }
    let original = s.prefs.folders.len();
    let mut seen = HashSet::new();
    s.prefs
        .folders
        .retain(|dir| seen.insert(path_key(dir)) && catalog.matching(dir, true).is_none());
    if s.prefs.folders.len() != original {
        s.save_prefs();
    }
    if let Some(dir) = s.prefs.folders.first().cloned() {
        s.nav.catalog.importing = Some(dir.clone());
        send(s, Request::Import, project_params(&dir, true));
    }
}
pub fn reveal_project(s: &mut State, dir: &Path) {
    let project = project_id(s, dir).or_else(|| {
        let workspace = &s.current().workspace;
        (workspace.project == dir)
            .then(|| workspace.project_id.clone())
            .flatten()
    });
    if s.prefs.tasks.enabled {
        if s.nav.tasks.project.is_some() {
            s.nav.tasks.project = project;
        }
        s.nav.tasks.invalidate();
        return;
    }
    s.nav.invalidate();
    if let Some(project) = project {
        let group = Group::Project(project);
        s.nav.closed.remove(&group);
        s.nav.folds.remove(&group);
        super::persist_closed(s);
    }
}
pub(super) fn new_chat(s: &mut State, dir: PathBuf, tx: &mut Tx) {
    reveal_project(s, &dir);
    s.new_in(dir, crate::chat::WorkspaceKind::Project, tx);
}
pub fn open(s: &mut State, dir: PathBuf, tx: &mut Tx) {
    open_project(s, dir, None, tx);
}

pub(super) fn open_project(s: &mut State, dir: PathBuf, draft: Option<ChatId>, tx: &mut Tx) {
    s.menu = None;
    if !s.rpc.ready {
        s.toast("请先连接 Codex 再打开项目");
        return;
    }
    let destination = OpenProject::new(s, dir, draft);
    if !s.nav.catalog.loaded {
        s.nav.catalog.pending_open = Some(destination);
        projects(s);
    } else if s.nav.catalog.matching(&destination.dir, true).is_some() {
        destination.finish(s, tx);
    } else {
        create(s, destination);
    }
}
fn create(s: &mut State, destination: OpenProject) {
    let catalog = &mut s.nav.catalog;
    if catalog.matching(&destination.dir, true).is_some() {
        s.nav.open_dir = Some(destination);
        return;
    }
    if catalog
        .importing
        .as_ref()
        .is_some_and(|p| same_path(p, &destination.dir))
    {
        catalog.pending_open = Some(destination);
        return;
    }
    if catalog.creating.is_some() {
        s.toast("正在添加项目，请稍后再试");
        return;
    }
    let params = project_params(&destination.dir, false);
    catalog.creating = Some(destination);
    send(s, Request::Create, params);
}

pub(super) fn create_project(
    s: &mut State,
    name: String,
    roots: Vec<PathBuf>,
    draft: Option<ChatId>,
) {
    if !s.rpc.ready {
        s.toast("请先连接 Codex 再创建项目");
        return;
    }
    let name = name.trim();
    if name.is_empty() {
        s.toast("请输入项目名称");
        return;
    }
    let roots = dedup_roots(roots);
    if roots.is_empty() {
        s.toast("请至少添加一个工作区目录");
        return;
    }
    if s.nav.catalog.creating.is_some() {
        s.toast("正在添加项目，请稍后再试");
        return;
    }
    let key = format!(
        "ciel:create:{}:{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let payload: Vec<Value> = roots.iter().map(|dir| json!({"path": dir})).collect();
    s.nav.catalog.creating = Some(OpenProject::new(s, roots[0].clone(), draft));
    send(
        s,
        Request::Create,
        json!({"name": name, "roots": payload, "idempotencyKey": key}),
    );
}

pub(super) fn update_project(s: &mut State, id: String, name: String, roots: Vec<PathBuf>) {
    if !s.rpc.ready {
        s.toast("请先连接 Codex 再更新项目");
        return;
    }
    let name = name.trim();
    if name.is_empty() {
        s.toast("请输入项目名称");
        return;
    }
    let roots = dedup_roots(roots);
    if roots.is_empty() {
        s.toast("项目至少保留 1 个工作区目录");
        return;
    }
    let payload: Vec<Value> = roots.iter().map(|dir| json!({"path": dir})).collect();
    send(
        s,
        Request::UpdateProject,
        json!({"projectId": id, "name": name, "roots": payload}),
    );
}

fn dedup_roots(roots: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    roots
        .into_iter()
        .filter(|dir| !dir.as_os_str().is_empty() && seen.insert(path_key(dir)))
        .collect()
}

pub(super) fn sections(s: &mut State) {
    let catalog = &mut s.nav.catalog;
    catalog.section_epoch += 1;
    catalog.sections_pending.clear();
    let epoch = catalog.section_epoch;
    send(s, Request::Sections(epoch), json!({"limit":100}));
}
fn sections_loaded(s: &mut State, epoch: u64, r: &Value) -> Result<(), String> {
    let catalog = &mut s.nav.catalog;
    if epoch != catalog.section_epoch {
        return Ok(());
    }
    let mut page: Vec<Section> =
        serde_json::from_value(r["data"].clone()).map_err(|e| format!("无法解析分组列表，{e}"))?;
    catalog.sections_pending.append(&mut page);
    if r["nextCursor"].is_string() {
        send(
            s,
            Request::Sections(epoch),
            json!({"limit":100,"cursor":r["nextCursor"]}),
        );
        return Ok(());
    }
    let mut ids = HashSet::new();
    catalog
        .sections_pending
        .retain(|sec| ids.insert(sec.id.clone()));
    catalog.sections = std::mem::take(&mut catalog.sections_pending);
    let sections: HashMap<_, _> = catalog
        .sections
        .iter()
        .map(|sec| (sec.id.as_str(), json!(sec)))
        .collect();
    for chat in s.sessions.iter_mut() {
        if let Some(id) = chat.workspace.section["id"].as_str() {
            chat.workspace.section = sections.get(id).cloned().unwrap_or_default();
        }
    }
    catalog.positions.clear();
    members(s, epoch, 0, &Value::Null);
    Ok(())
}
// The notification only contains the section ID. Re-read its authoritative ordering.
fn members(s: &mut State, epoch: u64, index: usize, cursor: &Value) {
    let Some(section) = s.nav.catalog.sections.get(index) else {
        return;
    };
    send(
        s,
        Request::Members(epoch, index),
        json!({"sectionId":section.id,"limit":100,"cursor":cursor,
        "sortKey":"section_position","sortDirection":"asc","modelProviders":[],"sourceKinds":["cli","appServer","vscode","subAgentThreadSpawn"]}),
    );
}
fn members_loaded(s: &mut State, epoch: u64, index: usize, r: &Value) -> Result<(), String> {
    if epoch != s.nav.catalog.section_epoch {
        return Ok(());
    }
    let data = r["data"].as_array().ok_or("无法解析分组会话")?;
    for t in data {
        let thread = t["id"].as_str().ok_or("分组会话缺少 ID")?;
        s.register(t);
        let positions = &mut s.nav.catalog.positions;
        positions.insert(thread.to_owned(), positions.len());
    }
    receipts(s, &r["readStates"]);
    let next = index + usize::from(!r["nextCursor"].is_string());
    members(s, epoch, next, &r["nextCursor"]);
    Ok(())
}
pub(super) fn move_project(s: &mut State, id: &str, before: Option<String>) {
    send(
        s,
        Request::MoveProject,
        json!({"projectId":id,"beforeProjectId":before}),
    );
}

pub(super) fn section_members<'a>(s: &'a State, section: &str) -> Vec<&'a String> {
    let positions = &s.nav.catalog.positions;
    let mut members: Vec<_> = s
        .sessions
        .iter()
        .filter(|c| !c.meta.archived && !c.meta.deleted && c.workspace.section["id"] == section)
        .filter_map(|c| c.meta.thread.as_ref())
        .filter(|key| positions.contains_key(*key))
        .collect();
    members.sort_unstable_by_key(|key| positions[*key]);
    members
}

pub(super) fn move_thread(
    s: &mut State,
    id: ChatId,
    section: Option<String>,
    before: Option<String>,
) {
    if s.nav.catalog.moving.contains_key(&id) {
        s.toast("正在移动对话");
        return;
    }
    let params =
        json!({"threadId":s.sessions[id].meta.thread,"sectionId":section,"beforeThreadId":before});
    s.nav.catalog.moving.insert(id, section);
    send(s, Request::MoveThread(id), params);
}
pub(super) fn set_section(s: &mut State, id: ChatId, section: Option<&str>) {
    s.sessions[id].workspace.section = match section {
        Some(key) => s
            .nav
            .catalog
            .section(key)
            .map(|sec| json!(sec))
            .unwrap_or_else(|| json!({"id":key})),
        None => Value::Null,
    };
}
pub(super) fn project_changed(s: &mut State, p: &Value) {
    if p["changeType"] == "deleted"
        && let Some(key) = p["projectId"].as_str()
    {
        s.nav.catalog.projects.retain(|project| project.id != key);
        s.nav.catalog.disambiguate();
        for chat in s.sessions.iter_mut() {
            if chat.workspace.server_project.as_deref() == Some(key) {
                chat.workspace.server_project = None;
            }
            s.nav.catalog.resolve(chat, &s.prefs.detached_threads);
        }
    }
    projects(s);
}

pub(super) fn response(s: &mut State, req: Request, r: &Value) -> Result<(), String> {
    s.nav.invalidate();
    match req {
        Request::Projects(epoch) => projects_loaded(s, epoch, r)?,
        Request::Sections(epoch) => sections_loaded(s, epoch, r)?,
        Request::Members(epoch, index) => members_loaded(s, epoch, index, r)?,
        Request::Create | Request::Import | Request::UpdateProject => {
            let project: Project = serde_json::from_value(r["project"].clone())
                .map_err(|e| format!("无法解析项目，{e}"))?;
            let catalog = &mut s.nav.catalog;
            if let Some(old) = catalog.projects.iter_mut().find(|old| old.id == project.id) {
                *old = project;
            } else {
                catalog.projects.push(project);
            }
            catalog.disambiguate();
            for chat in s.sessions.iter_mut() {
                catalog.resolve(chat, &s.prefs.detached_threads);
            }
            if matches!(req, Request::Create) {
                s.nav.open_dir = catalog.creating.take();
            }
            if matches!(req, Request::Import) {
                let dir = catalog.importing.take().unwrap();
                s.prefs.folders.retain(|root| root != &dir);
                s.save_prefs();
                s.toast("已导入旧版项目");
                if let Some(dir) = s.nav.catalog.pending_open.take() {
                    s.nav.open_dir = Some(dir);
                }
            }
            projects(s);
        }
        Request::MoveProject | Request::DeleteProject => projects(s),
        Request::CreateSection(target) => {
            let id = r["section"]["id"].as_str().ok_or("分组缺少 ID")?;
            sections(s);
            if let Some(chat) = target
                && !s.sessions[chat].meta.deleted
            {
                move_thread(s, chat, Some(id.into()), None);
            }
        }
        Request::UpdateSection | Request::DeleteSection => sections(s),
        Request::MoveThread(id) => {
            let key = s.nav.catalog.moving.remove(&id).unwrap();
            set_section(s, id, key.as_deref());
            sections(s);
        }
        _ => unreachable!(),
    }
    Ok(())
}
pub(super) fn failed(s: &mut State, req: Request) {
    match req {
        Request::Import => {
            s.nav.catalog.importing = None;
            s.nav.catalog.pending_open = None;
        }
        Request::Create => s.nav.catalog.creating = None,
        Request::MoveThread(id) => {
            s.nav.catalog.moving.remove(&id);
        }
        Request::Projects(epoch) if epoch == s.nav.catalog.project_epoch => {
            s.nav.catalog.pending_open = None
        }
        _ => (),
    }
}

#[test]
fn matching_project_names_only_use_shortest_unique_parent() {
    let projects = serde_json::from_value(json!([
        {"id":"a","name":"web","roots":[{"path":"D:/demo/web"}]},
        {"id":"b","name":"web","roots":[{"path":"E:/work/web"}]},
        {"id":"c","name":"api","roots":[{"path":"E:/work/api"}]}
    ]))
    .unwrap();
    let mut c = Catalog {
        projects,
        ..Default::default()
    };
    c.disambiguate();
    assert_eq!(c.qualifiers["a"], "demo/");
    assert_eq!(c.qualifiers["b"], "work/");
    assert!(!c.qualifiers.contains_key("c"));
    c.projects.remove(0);
    c.disambiguate();
    assert!(c.qualifiers.is_empty());
}
