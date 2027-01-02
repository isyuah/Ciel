use super::{Choice, Command, Rpc, context};
use crate::ChatId;
use crate::{
    State,
    references::{Kind, Reference},
    shell::Menu,
};
use serde_json::{Value, json};
use std::{
    ops::Range,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
pub enum Request {
    Start(u64),
    Update(u64, u64),
    Stop,
    Skills(u64),
    Thread(u64),
}
impl Request {
    pub fn method(self) -> &'static str {
        match self {
            Self::Start(_) => "fuzzyFileSearch/sessionStart",
            Self::Update(..) => "fuzzyFileSearch/sessionUpdate",
            Self::Stop => "fuzzyFileSearch/sessionStop",
            Self::Skills(_) => "skills/list",
            Self::Thread(_) => "thread/turns/list",
        }
    }
}

struct Session {
    id: u64,
    chat: ChatId,
    started: bool,
    revision: u64,
    loading: bool,
}
impl Session {
    fn name(&self) -> String {
        format!("ciel-{}", self.id)
    }
}

#[derive(Default)]
pub(super) struct Search {
    project: Option<PathBuf>,
    session: Option<Session>,
    files: Vec<Choice>,
    file_error: Option<String>,
    skills: Vec<Skill>,
    skill_request: Option<u64>,
    skill_error: Option<String>,
}
struct Skill {
    reference: Reference,
    source: String,
    description: String,
    keywords: String,
}
impl Skill {
    fn parse(skill: &Value) -> Option<Self> {
        if skill["enabled"] != true {
            return None;
        }
        let reference = Reference {
            kind: Kind::Skill,
            name: skill["name"].as_str()?.to_owned(),
            path: skill["path"].as_str()?.to_owned(),
        };
        let source = skill["pluginId"]
            .as_str()
            .unwrap_or_else(|| match skill["scope"].as_str() {
                Some("repo") => "项目",
                Some("user") => "用户",
                Some("admin") => "管理员",
                Some("system") => "系统",
                _ => "Skill",
            })
            .to_owned();
        let description = [
            &skill["interface"]["shortDescription"],
            &skill["shortDescription"],
            &skill["description"],
        ]
        .into_iter()
        .filter_map(Value::as_str)
        .find(|s| !s.is_empty())
        .unwrap_or_default()
        .to_owned();
        let keywords = format!("{} {} {}", reference.name, source, description).to_lowercase();
        Some(Self {
            reference,
            source,
            description,
            keywords,
        })
    }
}

// Prefer prefixes to substring matches and compact subsequences to scattered matches.
fn score(text: &str, query: &str) -> Option<(u8, usize)> {
    if let Some(index) = text.find(query) {
        return Some((u8::from(index > 0), index));
    }
    let mut text = text.char_indices();
    let mut end = 0;
    for ch in query.chars() {
        end = text.find(|(_, c)| *c == ch)?.0;
    }
    Some((2, end))
}

fn populate(s: &mut State) {
    use Command::*;
    let thread = s.current().meta.thread.is_some();
    let suggest = &mut s.suggest;
    let query = &suggest.query;
    let choices = &mut suggest.choices;
    choices.clear();
    suggest.picked = 0;
    if s.menu == Some(Menu::Commands) {
        let mut commands = [
            Attach,
            File,
            Skill,
            Model,
            Permissions,
            Compact,
            New,
            Plan,
            Review,
            Diff,
            Fork,
            Rename,
            Undo,
            Status,
            Mcp,
            Export,
            Clear,
        ]
        .into_iter()
        .filter(|command| thread || !matches!(command, Compact | Fork | Rename | Undo | Export))
        .filter_map(|command| {
            let (_, name, description) = command.info();
            let rank = score(name, query)
                .or_else(|| description.to_lowercase().contains(query).then_some((3, 0)))?;
            Some((rank, Choice::Command(command)))
        })
        .collect::<Vec<_>>();
        commands.sort_by_key(|entry| entry.0);
        choices.extend(commands.into_iter().map(|(_, cmd)| cmd));
    }
    if matches!(s.menu, Some(Menu::Commands | Menu::Skills)) {
        let mut skills = suggest
            .search
            .skills
            .iter()
            .filter_map(|skill| Some((score(&skill.keywords, query)?, skill)))
            .collect::<Vec<_>>();
        skills.sort_by_key(|entry| entry.0);
        choices.extend(skills.into_iter().map(|(_, skill)| Choice::Reference {
            reference: skill.reference.clone(),
            source: Some(skill.source.clone()),
            description: skill.description.clone(),
        }));
    }
    if s.menu == Some(Menu::QuickOpen) {
        let recent = s.workbench.reader.recent(s.sessions.active);
        if query.is_empty() {
            for path in recent {
                choices.push(Choice::Reference {
                    reference: Reference::file(path),
                    source: Some("最近访问".into()),
                    description: path.display().to_string(),
                });
            }
        }
        choices.extend(
            suggest
                .search
                .files
                .iter()
                .filter(|item| match item {
                    Choice::Reference { reference, .. } => {
                        !query.is_empty()
                            || !recent.iter().any(|path| path == Path::new(&reference.path))
                    }
                    _ => false,
                })
                .cloned(),
        );
    }
    if s.menu == Some(Menu::Files) {
        if "diff".starts_with(query) || "当前变更".contains(query) {
            choices.push(Choice::Diff);
        }
        if "clipboard".starts_with(query) || "剪贴板".contains(query) {
            choices.push(Choice::Clipboard);
        }
        choices.extend(suggest.search.files.iter().cloned());
        let mut threads = s
            .sessions
            .indexed()
            .filter(|(id, c)| {
                *id != s.sessions.active && c.meta.thread.is_some() && !c.meta.deleted
            })
            .filter_map(|(id, c)| {
                let rank = if query.is_empty() || matches!(query.as_str(), "thread" | "会话") {
                    (0, 0)
                } else {
                    score(&c.title().to_lowercase(), query)?
                };
                Some((rank, std::cmp::Reverse(c.meta.updated), id))
            })
            .collect::<Vec<_>>();
        threads.sort_unstable();
        choices.extend(threads.into_iter().map(|(_, _, id)| Choice::Thread(id)));
    }
}

fn reload_skills(s: &mut State, force: bool) {
    let project = s.current().workspace.project.clone();
    if s.suggest.search.project.as_ref() != Some(&project) {
        s.suggest.search.skills.clear();
    }
    let id = s.suggest.next_id();
    let params = json!({"cwds":[project],"forceReload":force});
    let search = &mut s.suggest.search;
    search.skill_request = Some(id);
    search.skill_error = None;
    search.project = Some(project);
    s.request(Rpc::Composer(Request::Skills(id)), params);
}

fn file_query(query: &str) -> &str {
    if query.is_empty() { "." } else { query }
}
fn update(s: &mut State) {
    let revision = s.suggest.next_id();
    let session = s.suggest.search.session.as_mut().unwrap();
    session.loading = true;
    if !session.started {
        return;
    }
    session.revision = revision;
    let params = json!({"sessionId":session.name(),"query":file_query(&s.suggest.query)});
    let req = Request::Update(session.id, revision);
    s.request(Rpc::Composer(req), params);
}
fn start(s: &mut State) {
    let id = s.suggest.next_id();
    let session = Session {
        id,
        chat: s.sessions.active,
        started: false,
        revision: 0,
        loading: true,
    };
    let params = json!({"sessionId":session.name(),"roots":[s.current().workspace.project]});
    s.suggest.search.session = Some(session);
    s.request(Rpc::Composer(Request::Start(id)), params);
}

pub(super) fn stop(s: &mut State) {
    s.suggest.search.files.clear();
    if let Some(session) = s.suggest.search.session.take()
        && s.rpc.ready
    {
        s.request(
            Rpc::Composer(Request::Stop),
            json!({"sessionId":session.name()}),
        );
    }
}
impl State {
    pub(super) fn suggestions(&mut self, menu: Menu, token: Option<Range<usize>>, query: String) {
        if !matches!(menu, Menu::Files | Menu::QuickOpen)
            || self
                .suggest
                .search
                .session
                .as_ref()
                .is_some_and(|v| v.chat != self.sessions.active)
        {
            stop(self);
        }
        if self.rpc.ready
            && self.suggest.search.project.as_ref() != Some(&self.current().workspace.project)
        {
            stop(self);
            reload_skills(self, false);
        }
        self.menu = Some(menu);
        self.suggest.query = query;
        self.suggest.token = token;
        if matches!(menu, Menu::Files | Menu::QuickOpen) {
            self.suggest.search.files.clear();
            self.suggest.search.file_error = None;
            if self.rpc.ready {
                if self.suggest.search.session.is_some() {
                    update(self)
                } else {
                    start(self)
                }
            }
        } else if menu == Menu::Skills
            && self.rpc.ready
            && self.suggest.search.skill_error.is_some()
        {
            reload_skills(self, true);
        }
        populate(self);
    }
}

pub fn ready(s: &mut State) {
    reload_skills(s, false);
    if matches!(s.menu, Some(Menu::Files | Menu::QuickOpen)) && s.rpc.ready {
        start(s);
    }
}
pub fn disconnect(s: &mut State) {
    s.suggest.search = Default::default();
    s.suggest.pending = None;
    if matches!(
        s.menu,
        Some(Menu::Commands | Menu::Files | Menu::QuickOpen | Menu::Skills)
    ) {
        populate(s);
    }
}
pub(super) fn poll(s: &mut State) -> bool {
    if s.suggest.search.session.as_ref().is_some_and(|v| {
        !matches!(s.menu, Some(Menu::Files | Menu::QuickOpen)) || v.chat != s.sessions.active
    }) {
        stop(s);
    }
    if s.rpc.ready && s.suggest.search.project.as_ref() != Some(&s.current().workspace.project) {
        stop(s);
        ready(s);
        if matches!(
            s.menu,
            Some(Menu::Commands | Menu::Files | Menu::QuickOpen | Menu::Skills)
        ) {
            populate(s);
        }
        return true;
    }
    false
}

pub fn response(s: &mut State, req: Request, r: &Value) {
    match req {
        Request::Skills(id) if s.suggest.search.skill_request == Some(id) => {
            let search = &mut s.suggest.search;
            search.skill_request = None;
            search.skills.clear();
            if let Some(groups) = r["data"].as_array() {
                for group in groups {
                    search.skills.extend(
                        group["skills"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Skill::parse),
                    );
                    if let Some(msg) = group["errors"][0]["message"].as_str() {
                        search.skill_error = Some(format!("部分 Skill 加载失败：{msg}"));
                    }
                }
            } else {
                search.skill_error = Some("Skill 列表格式错误".into());
            }
            if matches!(s.menu, Some(Menu::Commands | Menu::Skills)) {
                populate(s);
            }
        }
        Request::Start(id) => {
            if let Some(session) = &mut s.suggest.search.session
                && session.id == id
            {
                session.started = true;
                if session.chat == s.sessions.active
                    && matches!(s.menu, Some(Menu::Files | Menu::QuickOpen))
                {
                    update(s);
                } else {
                    stop(s);
                }
            }
        }
        Request::Thread(id) => context::response(s, id, r),
        _ => (),
    }
}

pub fn failed(s: &mut State, req: Request, error: &Value) {
    let message = error["message"].as_str().unwrap_or("请求失败");
    let search = &mut s.suggest.search;
    match req {
        Request::Skills(id) if search.skill_request == Some(id) => {
            search.skill_request = None;
            search.skill_error = Some(format!("无法读取 Skill：{message}"));
        }
        Request::Start(id) | Request::Update(id, _)
            if search.session.as_ref().is_some_and(|session| {
                session.id == id && !matches!(req,Request::Update(_,rev) if rev!=session.revision)
            }) =>
        {
            search.file_error = Some(format!("文件搜索失败：{message}"));
            if matches!(req, Request::Start(_)) {
                search.session = None;
            } else {
                stop(s);
            }
        }
        Request::Thread(id) => context::finish(s, id, Err(message.to_owned())),
        Request::Stop => s.toast(format!("结束文件搜索失败：{message}")),
        _ => (),
    }
}

pub fn notify(s: &mut State, method: &str, p: &Value) {
    match method {
        "skills/changed" if s.rpc.ready => reload_skills(s, true),
        // sessionCompleted lacks a query and can precede the final sessionUpdated.
        "fuzzyFileSearch/sessionUpdated"
            if matches!(s.menu, Some(Menu::Files | Menu::QuickOpen)) =>
        {
            let search = &mut s.suggest.search;
            let Some(session) = search.session.as_mut() else {
                return;
            };
            if session.chat != s.sessions.active
                || p["sessionId"] != session.name()
                || p["query"] != file_query(&s.suggest.query)
            {
                return;
            }
            session.loading = false;
            let Some(files) = p["files"].as_array() else {
                search.file_error = Some("文件搜索结果格式错误".into());
                return;
            };
            search.files = files
                .iter()
                .filter_map(|file| {
                    let path = Path::new(file["path"].as_str()?);
                    let target = Path::new(file["root"].as_str()?).join(path);
                    let detail = path
                        .parent()
                        .filter(|path| !path.as_os_str().is_empty())
                        .unwrap_or_else(|| Path::new("."))
                        .display()
                        .to_string();
                    let reference = Reference::file(&target);
                    match file["match_type"].as_str()? {
                        "directory" => Some(Choice::Folder(reference, detail)),
                        "file" => Some(Choice::Reference {
                            reference,
                            source: None,
                            description: detail,
                        }),
                        _ => None,
                    }
                })
                .collect();
            populate(s);
        }
        _ => (),
    }
}

pub(super) fn hint(s: &State, menu: Menu) -> Option<&str> {
    let search = &s.suggest.search;
    let empty = s.suggest.choices.is_empty();
    match menu {
        Menu::Commands if !empty => None,
        Menu::Files | Menu::QuickOpen | Menu::Skills if !s.rpc.ready => Some("等待连接 Codex…"),
        Menu::Files | Menu::QuickOpen if search.file_error.is_some() => {
            search.file_error.as_deref()
        }
        Menu::Files | Menu::QuickOpen if search.session.as_ref().is_some_and(|v| v.loading) => {
            Some("正在搜索项目…")
        }
        Menu::QuickOpen if empty => Some("没有匹配的文件"),
        Menu::Files if empty => Some("没有匹配的文件、目录或会话"),
        Menu::Skills | Menu::Commands if search.skill_request.is_some() => Some("正在加载 Skill…"),
        Menu::Skills | Menu::Commands if search.skill_error.is_some() => {
            search.skill_error.as_deref()
        }
        Menu::Skills if empty => Some("没有匹配的 Skill"),
        Menu::Commands if empty => Some("没有匹配的命令或 Skill"),
        _ => None,
    }
}
