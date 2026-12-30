mod memory;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::sync::Arc;
use std::{collections::HashMap, path::PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    User,
    Reply,
    Plan,
    Gallery,
    Notice,
    Work(Activity),
}

#[derive(Clone, Debug, PartialEq)]
pub enum UserPart {
    Image(PathBuf),
    ImageData(Arc<[u8]>),
    ImageUrl(String),
    Audio(String),
    File(String),
    Skill(String),
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Activity {
    Edit,
    Read,
    Command,
    Image,
    Search,
    Think,
    Agent,
    Tool,
}
impl Activity {
    fn command(v: &Value) -> Self {
        let mut actions = v["commandActions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| match a["type"].as_str() {
                Some("read" | "listFiles") => Self::Read,
                Some("search") => Self::Search,
                _ => Self::Command,
            });
        let first = actions.next().unwrap_or(Self::Command);
        if actions.all(|a| a == first) {
            first
        } else {
            Self::Command
        }
    }
    fn tool(name: &str) -> Self {
        match name.rsplit("__").next().unwrap() {
            "read_file" | "read_text_file" | "read_multiple_files" | "list_directory" => Self::Read,
            "apply_patch" | "edit_file" | "write_file" => Self::Edit,
            "view_image" | "imagegen" | "generate_image" => Self::Image,
            "exec_command" | "shell_command" => Self::Command,
            "web_search" | "search_files" => Self::Search,
            _ => Self::Tool,
        }
    }
}
#[derive(Default)]
pub struct History {
    pub items: Vec<Item>,
    pub turns: HashMap<String, crate::timing::TurnTime>,
    index: HashMap<String, usize>,
    older: Vec<memory::OlderPage>,
    first_visible: Option<usize>,
    pub rows: Vec<Row>,
    pub headers: Vec<(usize, u8)>,
    pub prompts: Vec<usize>,
    pub generation: u64,
    pub layout_version: u64,
    followed: Option<String>,
    last_group_row: usize,
    pub agent_events: HashMap<String, Vec<(usize, usize)>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Commentary,
    Partial,
    Final,
}

pub struct Agent {
    pub thread: String,
    pub path: String,
    pub status: String,
    pub message: String,
}

pub struct Search {
    pub action: String,
    pub url: String,
    pub results: Vec<Value>,
}

#[derive(Default)]
pub struct Command {
    pub cwd: String,
    pub interactions: Vec<(String, String)>,
    pub log: std::cell::OnceCell<Box<rune_kit::AnsiLog>>,
    pub show_all: bool,
}

pub enum Detail {
    Message,
    Reasoning {
        summary_start: usize,
        content: String,
        last_index: Option<u64>,
    },
    Command(Command),
    Patch,
    Tool {
        integration: Option<crate::hub::integrations::Call>,
        arguments: String,
        show_input: bool,
    },
    Search(Search),
    Agents {
        targets: Vec<Agent>,
        model: String,
        effort: String,
    },
    Image {
        generated: bool,
    },
    Compaction,
    Hook,
    Sleep,
    Review,
}

pub struct Item {
    pub key: String,
    pub kind: Kind,
    pub title: String,
    pub phase: Option<Phase>,
    pub questions: Vec<Value>,
    pub detail: Detail,
    pub status: String,
    pub duration_ms: Option<u64>,
    pub started_ms: Option<u64>,
    pub completed_ms: Option<u64>,
    pub references: Vec<(std::ops::Range<usize>, crate::references::Reference)>,
    pub remote_inputs: Vec<(usize, Value)>,
    pub skills: Vec<crate::references::Reference>,
    pub body: String,
    pub user_parts: Vec<UserPart>,
    pub changes: Vec<crate::output::Change>,
    pub exit_code: Option<i64>,
    live: Option<Progress>,
    pub revision: u64,
    pub expanded: bool,
    pub group_open: bool,
    manual_group: bool,
    manual_step: bool,
    pub long_prompt: bool,
}
enum Progress {
    Started,
    Summary { index: u64, start: usize },
    Tool(String),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Message(usize),
    Gallery(usize, usize),
    Group(usize, usize),
    Agents(usize, usize),
    Detail(usize),
    Output(usize),
    End(usize),
}
impl Row {
    pub fn first_item(self) -> usize {
        match self {
            Self::Message(i)
            | Self::Gallery(i, _)
            | Self::Group(i, _)
            | Self::Agents(i, _)
            | Self::Detail(i)
            | Self::Output(i)
            | Self::End(i) => i,
        }
    }
    pub fn key(self, history: &History) -> String {
        let (kind, i) = match self {
            Self::Message(i) => ("message", i),
            Self::Gallery(i, _) => ("gallery", i),
            Self::Group(i, _) => ("group", i),
            Self::Agents(i, _) => ("agents", i),
            Self::Detail(i) => ("detail", i),
            Self::Output(i) => ("output", i),
            Self::End(i) => ("end", i),
        };
        format!("{kind}-{}", history.items[i].key)
    }
}
fn strings(value: &Value) -> impl Iterator<Item = &str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn heading(text: &str) -> Option<&str> {
    let line = text.trim_start().lines().next()?;
    let line = line.trim_start_matches(['#', ' ', '*', '_']);
    let title = line
        .split_once("**")
        .map_or(line, |(title, _)| title)
        .trim_end_matches(['*', '_', ' ']);
    (!title.is_empty()).then_some(title)
}

fn without_heading<'a>(text: &'a str, title: &str) -> &'a str {
    let first = text.trim_start();
    let (line, rest) = first.split_once('\n').unwrap_or((first, ""));
    let plain = line
        .trim()
        .trim_start_matches(['#', ' ', '*', '_'])
        .trim_end_matches(['*', '_', ' ']);
    if plain == title {
        rest.trim_start_matches(['\r', '\n'])
    } else {
        text
    }
}
fn request_line_start(text: &str) -> Option<usize> {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim() == "## My request:" {
            return Some(offset);
        }
        offset += line.len();
    }
    None
}

fn clean_user_text(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let text = normalized.trim_start();
    let manifest = text.lines().next().is_some_and(|line| {
        matches!(
            line.trim(),
            "# Files mentioned by the user:" | "# Files pasted by the user:"
        )
    });
    if manifest && let Some(start) = request_line_start(text) {
        let request = text[start..]
            .split_once('\n')
            .map_or("", |(_, request)| request);
        return request.trim_start_matches('\n').to_owned();
    }
    normalized
}

fn absolute_path_start(value: &str) -> Option<usize> {
    let bytes = value.as_bytes();
    for start in 0..bytes.len().saturating_sub(2) {
        if bytes[start].is_ascii_alphabetic()
            && bytes[start + 1] == b':'
            && matches!(bytes[start + 2], b'/' | b'\\')
        {
            return Some(start);
        }
    }
    value.find("//").or_else(|| value.find("\\\\")).or_else(|| {
        value
            .starts_with('/')
            .then_some(0)
            .or_else(|| value.find(": /").map(|i| i + 2))
    })
}

fn is_image_path(path: &str) -> bool {
    matches!(
        path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()),
        Some(ext) if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "avif" | "svg" | "ico")
    )
}

fn file_part(path: &str) -> UserPart {
    if matches!(
        crate::attachments::Attachment::from(PathBuf::from(path)),
        crate::attachments::Attachment::Audio(_)
    ) {
        UserPart::Audio(path.into())
    } else {
        UserPart::File(path.into())
    }
}
fn manifest_parts(text: &str) -> Vec<UserPart> {
    let text = text.replace("\r\n", "\n");
    let text = text.trim_start();
    let manifest = text.lines().next().is_some_and(|line| {
        matches!(
            line.trim(),
            "# Files mentioned by the user:" | "# Files pasted by the user:"
        )
    });
    if !manifest {
        return vec![];
    }
    let manifest = request_line_start(text).map_or(text, |start| &text[..start]);
    let mut parts = Vec::new();
    let mut pending_name = None;
    for line in manifest.lines().map(str::trim) {
        if let Some(entry) = line.strip_prefix("## ") {
            let entry = entry.trim_end_matches(':').trim();
            let path_start = absolute_path_start(entry);
            let name =
                path_start.map_or(entry, |start| entry[..start].trim_end_matches(':').trim());
            if let Some(start) = path_start {
                let path = &entry[start..];
                if is_image_path(path) || is_image_path(name) {
                    parts.push(UserPart::Image(path.into()));
                } else {
                    parts.push(file_part(path));
                }
                pending_name = None;
            } else {
                pending_name = Some(name.to_owned());
            }
            continue;
        }
        let Some(name) = pending_name.take() else {
            continue;
        };
        if absolute_path_start(line) == Some(0) {
            if is_image_path(line) || is_image_path(&name) {
                parts.push(UserPart::Image(line.into()));
            } else {
                parts.push(file_part(line));
            }
        } else {
            pending_name = Some(name);
        }
    }
    parts
}

pub fn image_part(src: &str) -> Option<UserPart> {
    if let Some(data) = src.strip_prefix("data:image/") {
        let (meta, encoded) = data.split_once(',')?;
        return meta
            .ends_with(";base64")
            .then(|| STANDARD.decode(encoded).ok())
            .flatten()
            .filter(|bytes| !bytes.is_empty())
            .map(|bytes| UserPart::ImageData(bytes.into()));
    }
    if src.starts_with("http://") || src.starts_with("https://") {
        return Some(UserPart::ImageUrl(src.to_owned()));
    }
    if src.starts_with("file:") {
        return rune_url::Url::parse(src)
            .ok()?
            .to_file_path()
            .ok()
            .map(UserPart::Image);
    }
    if src.is_empty() || src.contains("://") || src.starts_with("data:") {
        return None;
    }
    let path = rune_url::percent_decode_str(src).decode_utf8().ok()?;
    let path = if cfg!(windows) && path.as_bytes().get(2..4) == Some(b":/") {
        path.strip_prefix('/').unwrap_or(&path)
    } else {
        &path
    };
    Some(UserPart::Image(path.into()))
}

fn user_content(v: &Value, item: &mut Item) {
    let content = v["content"].as_array().into_iter().flatten();
    let refs = content
        .clone()
        .filter_map(|p| {
            if !matches!(p["type"].as_str(), Some("mention" | "skill")) {
                return None;
            }
            let r: crate::references::Reference = serde_json::from_value(p.clone()).ok()?;
            let key = match r.kind {
                crate::references::Kind::Mention => format!("@{}", r.path),
                crate::references::Kind::Skill => format!("${}", r.name),
            };
            Some((key, r))
        })
        .collect::<HashMap<_, _>>();
    let mut inline = std::collections::HashSet::new();
    let mut raw = String::new();
    for (index, part) in content.clone().filter(|p| p["type"] == "text").enumerate() {
        if index > 0 {
            raw.push('\n');
        }
        let text = part["text"].as_str().unwrap_or_default();
        let mut offset = 0;
        for element in part["text_elements"].as_array().into_iter().flatten() {
            let range = &element["byteRange"];
            let (Some(start), Some(end), Some(label)) = (
                range["start"].as_u64(),
                range["end"].as_u64(),
                element["placeholder"].as_str(),
            ) else {
                continue;
            };
            let (start, end) = (start as usize, end as usize);
            let Some(value) = text.get(start..end) else {
                continue;
            };
            let Some(reference) = refs.get(value) else {
                continue;
            };
            if start < offset || label.is_empty() {
                continue;
            }
            inline.insert(value);
            raw.push_str(&text[offset..start].replace("\r\n", "\n"));
            let begin = raw.len();
            raw.push_str(label);
            item.references.push((begin..raw.len(), reference.clone()));
            offset = end;
        }
        raw.push_str(&text[offset..].replace("\r\n", "\n"));
    }
    item.body = clean_user_text(&raw);
    let removed = raw.len() - item.body.len();
    item.references.retain_mut(|(span, _)| {
        if span.start < removed {
            return false;
        }
        span.start -= removed;
        span.end -= removed;
        true
    });
    let parts = &mut item.user_parts;
    let mut attachments = Vec::new();
    for part in content {
        let path = part["path"].as_str();
        let input = match part["type"].as_str() {
            Some("localImage") => path.map(|p| UserPart::Image(p.into())),
            Some("localAudio") => path.map(|p| UserPart::Audio(p.to_owned())),
            Some("image" | "audio") => {
                let image = part["type"] == "image";
                let alt = if image { "image_url" } else { "audio_url" };
                let url = part["url"]
                    .as_str()
                    .or_else(|| part[alt].as_str())
                    .or_else(|| part[alt]["url"].as_str());
                let Some(address) = url.or_else(|| part["fileId"].as_str()) else {
                    continue;
                };
                let input = if !image {
                    UserPart::Audio(address.into())
                } else if url.is_none() {
                    UserPart::File(address.into())
                } else {
                    image_part(address).unwrap_or_else(|| UserPart::ImageUrl(address.into()))
                };
                if !matches!(input, UserPart::ImageData(_)) {
                    item.remote_inputs.push((parts.len(), part.clone()));
                }
                Some(input)
            }
            Some("mention" | "skill") => {
                let Some(path) = path else { continue };
                let name = part["name"].as_str().unwrap_or(path);
                if part["type"] == "skill" {
                    if inline.contains(format!("${name}").as_str()) {
                        continue;
                    }
                    item.skills.push(crate::references::Reference {
                        kind: crate::references::Kind::Skill,
                        name: name.into(),
                        path: path.into(),
                    });
                    Some(UserPart::Skill(path.into()))
                } else {
                    if inline.contains(format!("@{path}").as_str()) {
                        continue;
                    }
                    attachments.push(path);
                    Some(file_part(path))
                }
            }
            _ => None,
        };
        parts.extend(input);
    }
    // Draft::input appends a plaintext @path for each separate file mention.
    for path in attachments.into_iter().rev() {
        if let Some(prefix) = item.body.strip_suffix(&format!("\n@{path}")) {
            item.body.truncate(prefix.len());
        } else {
            break;
        }
    }
    // A pasted image can be present both inline and in the file manifest.
    let mut embedded = parts
        .iter()
        .filter(|p| matches!(p, UserPart::ImageData(_) | UserPart::ImageUrl(_)))
        .count();
    for part in manifest_parts(&raw) {
        if parts.contains(&part) {
            continue;
        }
        if matches!(part, UserPart::Image(_)) && embedded > 0 {
            embedded -= 1;
            continue;
        }
        parts.push(part);
    }
}

fn text_list(v: &Value, field: &str) -> String {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| part[field].as_str())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn output_parts(item: &mut Item, parts: &Value) {
    let mut text = Vec::new();
    for part in parts.as_array().into_iter().flatten() {
        match part["type"].as_str() {
            Some("inputImage" | "input_image") => {
                if let Some(image) = part["imageUrl"]
                    .as_str()
                    .or_else(|| part["image_url"].as_str())
                    .and_then(image_part)
                {
                    item.user_parts.push(image);
                } else {
                    text.push(
                        part["file_id"]
                            .as_str()
                            .unwrap_or("图片数据不可用")
                            .to_owned(),
                    );
                }
            }
            Some("inputAudio" | "input_audio") => {
                if let Some(url) = part["audioUrl"]
                    .as_str()
                    .or_else(|| part["audio_url"].as_str())
                {
                    item.user_parts.push(UserPart::Audio(url.into()));
                } else if let Some(id) = part["file_id"].as_str() {
                    text.push(id.into());
                }
            }
            Some("image") if part["data"].is_string() => {
                match STANDARD.decode(part["data"].as_str().unwrap()) {
                    Ok(bytes) => item.user_parts.push(UserPart::ImageData(bytes.into())),
                    Err(_) => text.push("图片数据解码失败".to_owned()),
                }
            }
            Some("encrypted_content") => text.push("已加密的输出".into()),
            _ => text.push(
                part["text"]
                    .as_str()
                    .map_or_else(|| format!("{part:#}"), str::to_owned),
            ),
        }
    }
    item.body = text.join("\n\n");
}
impl Item {
    pub fn live(&self) -> bool {
        self.live.is_some()
    }
    pub fn activity_text(&self) -> &str {
        if let Some(Progress::Tool(message)) = &self.live {
            return message;
        }
        if self.kind != Kind::Work(Activity::Think) {
            return &self.title;
        }
        self.thought_title().unwrap_or(if self.live() {
            "正在思考…"
        } else {
            &self.title
        })
    }
    pub fn thought_title(&self) -> Option<&str> {
        let Detail::Reasoning {
            summary_start,
            content,
            ..
        } = &self.detail
        else {
            return None;
        };
        heading(&self.body[*summary_start..]).or_else(|| heading(content))
    }
    pub fn reasoning_sections(&self) -> impl Iterator<Item = &str> {
        let Detail::Reasoning {
            summary_start,
            content,
            ..
        } = &self.detail
        else {
            unreachable!()
        };
        let (earlier, current) = self.body.split_at(*summary_start);
        let title = self.activity_text();
        let content = if *content == self.body { "" } else { content };
        [
            earlier,
            without_heading(current, title),
            without_heading(content, title),
        ]
        .into_iter()
        .filter(|text| !text.trim().is_empty())
    }
    pub fn turn(&self) -> &str {
        self.key.split_once('/').unwrap().0
    }
    pub fn failed(&self) -> bool {
        self.exit_code.is_some_and(|n| n != 0)
            || matches!(
                self.status.as_str(),
                "failed"
                    | "declined"
                    | "blocked"
                    | "interrupted"
                    | "errored"
                    | "stopped"
                    | "cancelled"
                    | "canceled"
            )
    }
    pub fn timing(&mut self, v: &Value) {
        self.started_ms = self.started_ms.or(v["startedAtMs"].as_u64());
        self.completed_ms = self.completed_ms.or(v["completedAtMs"].as_u64());
        self.duration_ms = self
            .duration_ms
            .or_else(|| v["durationMs"].as_u64())
            .or_else(|| v["completedAtMs"].as_u64()?.checked_sub(self.started_ms?));
    }
    fn new(key: String, live: bool) -> Self {
        Self {
            key,
            kind: Kind::Notice,
            title: String::new(),
            body: String::new(),
            phase: None,
            questions: vec![],
            detail: Detail::Message,
            status: String::new(),
            duration_ms: None,
            started_ms: None,
            completed_ms: None,
            references: vec![],
            skills: vec![],
            remote_inputs: vec![],
            user_parts: vec![],
            changes: vec![],
            exit_code: None,
            live: live.then_some(Progress::Started),
            revision: 0,
            expanded: false,
            group_open: false,
            manual_group: false,
            manual_step: false,
            long_prompt: false,
        }
    }
    pub fn parse(turn: &str, v: &Value, live: bool) -> Option<Self> {
        let mut item = Self::new(format!("{turn}/{}", v["id"].as_str()?), live);
        let get = |k: &str| v[k].as_str().unwrap_or_default();
        item.status = get("status").into();
        item.timing(v);
        match get("type") {
            "userMessage" => {
                item.kind = Kind::User;
                user_content(v, &mut item);
            }
            "agentMessage" => {
                item.kind = Kind::Reply;
                item.body = get("text").into();
                item.phase = match get("phase") {
                    "commentary" => Some(Phase::Commentary),
                    "partial_answer" => Some(Phase::Partial),
                    "final_answer" => Some(Phase::Final),
                    _ => None,
                };
                item.questions = v["questions"].as_array().cloned().unwrap_or_default();
            }
            "plan" => {
                item.kind = Kind::Plan;
                item.body = get("text").into();
            }
            "reasoning" => {
                item.kind = Kind::Work(Activity::Think);
                item.title = "思考摘要".into();
                let mut summary_start = 0;
                for (index, part) in strings(&v["summary"]).enumerate() {
                    if index > 0 {
                        item.body.push_str("\n\n");
                    }
                    if heading(part).is_some() {
                        summary_start = item.body.len();
                    }
                    item.body.push_str(part);
                }
                item.detail = Detail::Reasoning {
                    summary_start,
                    content: strings(&v["content"]).collect::<Vec<_>>().join("\n\n"),
                    last_index: v["content"]
                        .as_array()
                        .and_then(|a| a.len().checked_sub(1))
                        .map(|n| n as u64),
                };
            }
            "commandExecution" => {
                item.kind = Kind::Work(Activity::command(v));
                item.title = format!("运行  {}", get("command"));
                item.body = get("aggregatedOutput").into();
                item.exit_code = v["exitCode"].as_i64();
                item.detail = Detail::Command(Command {
                    cwd: get("cwd").into(),
                    ..Default::default()
                });
            }
            "fileChange" => {
                item.kind = Kind::Work(Activity::Edit);
                item.changes = crate::output::Change::list(&v["changes"]);
                item.title = crate::output::Change::title(&item.changes);
                item.detail = Detail::Patch;
            }
            "mcpToolCall" | "dynamicToolCall" => {
                let server = v["server"]
                    .as_str()
                    .or_else(|| v["namespace"].as_str())
                    .unwrap_or_default();
                let tool = get("tool");
                item.kind = Kind::Work(Activity::tool(tool));
                item.title = if server.is_empty() {
                    format!("调用  {tool}")
                } else {
                    format!("调用  {server} / {tool}")
                };
                item.detail = Detail::Tool {
                    integration: (get("type") == "mcpToolCall")
                        .then(|| crate::hub::integrations::Call::parse(v)),
                    arguments: format!("{:#}", v["arguments"]),
                    show_input: false,
                };
                if v["success"] == false || !v["error"].is_null() {
                    item.status = "failed".into();
                }
                if !v["error"].is_null() {
                    item.body = v["error"]["message"]
                        .as_str()
                        .map_or_else(|| format!("{:#}", v["error"]), str::to_owned);
                } else if get("type") == "dynamicToolCall" {
                    output_parts(&mut item, &v["contentItems"]);
                } else {
                    let result = &v["result"];
                    output_parts(&mut item, &result["content"]);
                    if !result["structuredContent"].is_null() {
                        item.body
                            .push_str(&format!("\n{:#}", result["structuredContent"]));
                    } else if !result.is_null() && result.get("content").is_none() {
                        item.body = format!("{result:#}");
                    }
                }
            }
            "functionCallOutput" => {
                item.kind = Kind::Work(Activity::tool(get("name")));
                item.title = format!("工具输出  {} {}", get("namespace"), get("name"));
                if let Some(body) = v["output"].as_str() {
                    item.body = body.into();
                } else {
                    output_parts(&mut item, &v["output"]);
                }
            }
            "webSearch" => {
                let a = &v["action"];
                let url = a["url"].as_str().unwrap_or_default();
                let action = match a["type"].as_str() {
                    Some("open_page") => "打开页面",
                    Some("find_in_page") => "页内查找",
                    _ => "搜索网页",
                };
                let mut queries = vec![];
                for q in [
                    a["pattern"].as_str(),
                    v["query"].as_str(),
                    a["query"].as_str(),
                ]
                .into_iter()
                .flatten()
                .chain(
                    a["queries"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str),
                ) {
                    if !q.is_empty() && !queries.contains(&q) {
                        queries.push(q);
                    }
                }
                item.kind = Kind::Work(Activity::Search);
                item.title = format!("{action}  {}", queries.first().copied().unwrap_or(url));
                item.body = queries.join("\n");
                item.detail = Detail::Search(Search {
                    action: action.into(),
                    url: url.into(),
                    results: v["results"].as_array().cloned().unwrap_or_default(),
                });
            }
            "collabAgentToolCall" | "subAgentActivity" => {
                item.kind = Kind::Work(Activity::Agent);
                item.body = get("prompt").into();
                let mut targets = Vec::new();
                if get("type") == "subAgentActivity" {
                    item.title = format!("子任务  {}", get("agentPath"));
                    item.status = get("kind").into();
                    targets.push(Agent {
                        thread: get("agentThreadId").into(),
                        path: get("agentPath").into(),
                        status: item.status.clone(),
                        message: String::new(),
                    });
                } else {
                    item.title = match get("tool") {
                        "spawnAgent" => "启动子任务",
                        "wait" => "等待子任务",
                        "sendInput" | "sendMessage" => "发送消息",
                        "closeAgent" => "关闭子任务",
                        "resumeAgent" => "恢复子任务",
                        "interruptAgent" => "中断子任务",
                        "listAgents" => "列出子任务",
                        "followupTask" => "追加任务",
                        _ => "协作",
                    }
                    .into();
                    let states = &v["agentsStates"];
                    let mut seen = std::collections::HashSet::new();
                    for thread in v["receiverThreadIds"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .chain(
                            states
                                .as_object()
                                .into_iter()
                                .flat_map(|map| map.keys().map(String::as_str)),
                        )
                    {
                        if !seen.insert(thread) {
                            continue;
                        }
                        targets.push(Agent {
                            thread: thread.into(),
                            path: String::new(),
                            status: states[thread]["status"].as_str().unwrap_or_default().into(),
                            message: states[thread]["message"]
                                .as_str()
                                .unwrap_or_default()
                                .into(),
                        });
                    }
                }
                item.detail = Detail::Agents {
                    targets,
                    model: get("model").into(),
                    effort: get("reasoningEffort").into(),
                };
            }
            "contextCompaction" => {
                item.title = "压缩上下文".into();
                item.detail = Detail::Compaction;
            }
            "imageGeneration" | "imageView" => {
                let generated = get("type") == "imageGeneration";
                item.kind = Kind::Gallery;
                item.detail = Detail::Image { generated };
                item.group_open = true;
                item.title = if generated {
                    "生成图像"
                } else {
                    "查看图像"
                }
                .into();
                item.body = get("revisedPrompt").into();
                let path = if generated {
                    get("savedPath")
                } else {
                    get("path")
                };
                if !path.is_empty() {
                    item.user_parts.push(UserPart::Image(path.into()));
                } else if !get("result").is_empty() {
                    let raw = get("result");
                    let part = if raw.starts_with("data:") {
                        image_part(raw)
                    } else {
                        STANDARD
                            .decode(raw)
                            .ok()
                            .map(|data| UserPart::ImageData(data.into()))
                    };
                    item.user_parts.extend(part);
                } else if !get("fileId").is_empty() {
                    item.body
                        .push_str(&format!("\n文件 ID · {}", get("fileId")));
                }
                if !v["failure"].is_null() {
                    item.status = "failed".into();
                    let failure = &v["failure"];
                    if failure["type"] == "usageLimitExceeded" {
                        item.body.push_str(&format!(
                            "\n图像生成额度已用尽 · {}",
                            failure["limitId"].as_str().unwrap_or_default()
                        ));
                        if let Some(t) = failure["resetsAt"].as_i64() {
                            item.body.push_str(&format!(" · 重置时间戳 {t}"));
                        }
                    } else {
                        item.body.push_str(&format!("\n{failure}"));
                    }
                }
            }
            "hookPrompt" => {
                item.title = "Hook 提示".into();
                item.detail = Detail::Hook;
                item.body = text_list(&v["fragments"], "text");
            }
            "sleep" => {
                item.title = "等待".into();
                item.detail = Detail::Sleep;
            }
            "enteredReviewMode" | "exitedReviewMode" => {
                item.title = if get("type") == "enteredReviewMode" {
                    "开始审查"
                } else {
                    "审查结束"
                }
                .into();
                item.body = get("review").into();
                item.detail = Detail::Review;
            }
            _ => return None,
        }
        Some(item)
    }
}
impl History {
    pub fn index_of(&self, key: &str) -> Option<usize> {
        self.index.get(key).copied()
    }
    pub fn prepend(&mut self, mut before: Vec<Item>) {
        before.retain(|item| !self.index.contains_key(&item.key));
        before.append(&mut self.items);
        self.items = before;
        self.reindex();
    }
    fn reindex(&mut self) {
        self.index = self
            .items
            .iter()
            .enumerate()
            .map(|(i, m)| (m.key.clone(), i))
            .collect();
        self.generation += 1;
        self.layout();
    }
    pub fn snapshot(&mut self, mut item: Item) {
        if matches!(item.detail, Detail::Compaction)
            && let Some(index) = self.index.remove(&format!("{}/compacted", item.turn()))
        {
            self.rename_boundary(&format!("{}/compacted", item.turn()), &item.key);
            self.index.insert(item.key.clone(), index);
        }
        if let Some(&index) = self.index.get(&item.key) {
            let old = &mut self.items[index];
            item.revision = old.revision + 1;
            item.expanded = old.expanded;
            item.group_open = old.group_open;
            item.manual_group = old.manual_group;
            item.manual_step = old.manual_step;
            item.long_prompt = old.long_prompt;
            let reuse_body = item.body.is_empty();
            if reuse_body {
                item.body = std::mem::take(&mut old.body);
            }
            if item.changes.is_empty() {
                item.changes = std::mem::take(&mut old.changes);
                if matches!(item.detail, Detail::Patch) {
                    item.title = crate::output::Change::title(&item.changes);
                }
            }
            if item.user_parts.is_empty() {
                item.user_parts = std::mem::take(&mut old.user_parts);
            }
            item.phase = item.phase.or(old.phase);
            item.started_ms = item.started_ms.or(old.started_ms);
            item.completed_ms = item.completed_ms.or(old.completed_ms);
            item.duration_ms = item.duration_ms.or(old.duration_ms);
            if item.questions.is_empty() {
                item.questions = std::mem::take(&mut old.questions);
            }
            if item.kind == Kind::User && item.references.is_empty() && old.body.is_empty() {
                item.references = std::mem::take(&mut old.references);
                item.remote_inputs = std::mem::take(&mut old.remote_inputs);
                item.skills = std::mem::take(&mut old.skills);
            }
            match (&mut item.detail, &mut old.detail) {
                (
                    Detail::Reasoning {
                        summary_start,
                        content,
                        ..
                    },
                    Detail::Reasoning {
                        summary_start: previous_start,
                        content: previous,
                        ..
                    },
                ) => {
                    if reuse_body {
                        *summary_start = *previous_start;
                    }
                    if content.is_empty() {
                        *content = std::mem::take(previous);
                    }
                }
                (Detail::Command(next), Detail::Command(previous)) => {
                    next.interactions = std::mem::take(&mut previous.interactions);
                    next.show_all = previous.show_all;
                    if next.cwd.is_empty() {
                        next.cwd = std::mem::take(&mut previous.cwd);
                    }
                }
                (
                    Detail::Tool { show_input, .. },
                    Detail::Tool {
                        show_input: old, ..
                    },
                ) => *show_input = *old,
                _ => (),
            }
            let relayout = item.kind != old.kind;
            if let Detail::Agents { targets, .. } = &old.detail {
                for target in targets {
                    self.agent_events
                        .get_mut(&target.thread)
                        .unwrap()
                        .retain(|&(i, _)| i != index);
                }
            }
            *old = item;
            self.index_agents(index);
            if relayout {
                self.layout();
            }
        } else {
            self.index.insert(item.key.clone(), self.items.len());
            let i = self.items.len();
            self.items.push(item);
            self.index_item(i);
            self.append_row(i);
            self.layout_version += 1;
        }
    }
    pub fn patch_updated(&mut self, turn: &str, id: &str, changes: &Value) {
        if let Some(&i) = self.index.get(&format!("{turn}/{id}"))
            && self.items[i].live()
        {
            self.items[i].changes = crate::output::Change::list(changes);
            self.items[i].title = crate::output::Change::title(&self.items[i].changes);
            self.items[i].revision += 1;
        }
    }
    pub fn delta(&mut self, turn: &str, id: &str, text: &str) {
        if let Some(&i) = self.index.get(&format!("{turn}/{id}"))
            && self.items[i].live()
        {
            let item = &mut self.items[i];
            if let Detail::Command(cmd) = &mut item.detail
                && let Some(log) = cmd.log.get_mut()
            {
                log.push(text);
            }
            item.body.push_str(text);
            item.revision += 1;
        }
    }
    pub fn progress(&mut self, turn: &str, id: &str, event: &Value) {
        let Some(&i) = self.index.get(&format!("{turn}/{id}")) else {
            return;
        };
        let item = &mut self.items[i];
        let Some(progress) = &mut item.live else {
            return;
        };
        item.revision += 1;
        if let Some(message) = event["message"]
            .as_str()
            .map(str::trim)
            .filter(|m| !m.is_empty())
        {
            *progress = Progress::Tool(message.to_owned());
        } else if let Some(index) = event["summaryIndex"].as_u64() {
            let current = match progress {
                Progress::Summary { index, .. } => Some(*index),
                _ => None,
            };
            if current.is_some_and(|previous| index < previous) {
                return;
            }
            if current != Some(index) {
                if !item.body.is_empty() && index > 0 {
                    item.body.push_str("\n\n");
                }
                *progress = Progress::Summary {
                    index,
                    start: if index == 0 { 0 } else { item.body.len() },
                };
            }
            if let Some(delta) = event["delta"].as_str() {
                item.body.push_str(delta);
                // Keep the previous section's title until the new one has visible text.
                if let Progress::Summary { start, .. } = progress
                    && let Detail::Reasoning { summary_start, .. } = &mut item.detail
                    && *summary_start != *start
                    && heading(&item.body[*start..]).is_some()
                {
                    *summary_start = *start;
                }
            }
        }
    }
    pub fn finish_turn(&mut self, turn: &str) {
        if self
            .followed
            .as_ref()
            .and_then(|key| self.index.get(key))
            .is_some_and(|&i| self.items[i].turn() == turn)
        {
            self.follow(None);
        }
        for item in self
            .items
            .iter_mut()
            .rev()
            .filter(|item| item.live() && item.turn() == turn)
        {
            item.live = None;
            if item.body.capacity() - item.body.len() > 64 * 1024 {
                item.body.shrink_to_fit();
            }
            if matches!(item.status.as_str(), "inProgress" | "running") {
                item.status = "interrupted".into();
            }
            item.revision += 1;
        }
    }
    pub fn event(&mut self, method: &str, p: &Value, auto_expand: bool) {
        let turn = p["turnId"].as_str().unwrap_or_default();
        match method {
            "thread/compacted" => {
                if !self
                    .items
                    .iter()
                    .rev()
                    .any(|item| item.turn() == turn && matches!(item.detail, Detail::Compaction))
                {
                    let mut item = Item::new(format!("{turn}/compacted"), false);
                    item.detail = Detail::Compaction;
                    item.title = "压缩上下文".into();
                    self.snapshot(item);
                }
            }
            "hook/started" | "hook/completed" => {
                let run = &p["run"];
                let Some(id) = run["id"].as_str() else { return };
                let mut item = Item::new(format!("{turn}/hook-{id}"), method == "hook/started");
                item.title = format!("Hook · {}", run["eventName"].as_str().unwrap_or_default());
                item.detail = Detail::Hook;
                item.status = run["status"].as_str().unwrap_or_default().into();
                item.duration_ms = run["durationMs"].as_u64();
                let entries = text_list(&run["entries"], "text");
                item.body = [run["statusMessage"].as_str().unwrap_or_default(), &entries]
                    .into_iter()
                    .filter(|x| !x.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                let key = item.key.clone();
                self.snapshot(item);
                if auto_expand && method == "hook/started" {
                    let i = self.index[&key];
                    if matches!(self.items[i].kind, Kind::Work(_)) {
                        self.follow(Some(i));
                    }
                }
            }
            "item/started" | "item/completed" => {
                let Some(id) = p["item"]["id"].as_str() else {
                    return;
                };
                let Some(&i) = self.index.get(&format!("{turn}/{id}")) else {
                    return;
                };
                self.items[i].timing(p);
                self.turns
                    .entry(turn.to_owned())
                    .or_default()
                    .observe(&self.items[i]);
                if auto_expand && method == "item/started" {
                    self.follow(matches!(self.items[i].kind, Kind::Work(_)).then_some(i));
                }
            }
            "item/commandExecution/terminalInteraction" | "item/reasoning/textDelta" => {
                let Some(id) = p["itemId"].as_str() else {
                    return;
                };
                let Some(&i) = self.index.get(&format!("{turn}/{id}")) else {
                    return;
                };
                let item = &mut self.items[i];
                if !item.live() {
                    return;
                }
                match &mut item.detail {
                    Detail::Command(cmd) => {
                        if let (Some(pid), Some(input)) =
                            (p["processId"].as_str(), p["stdin"].as_str())
                        {
                            cmd.interactions.push((pid.into(), input.into()));
                        }
                    }
                    Detail::Reasoning {
                        content,
                        last_index,
                        ..
                    } => {
                        let (Some(index), Some(text)) =
                            (p["contentIndex"].as_u64(), p["delta"].as_str())
                        else {
                            return;
                        };
                        if last_index.is_some_and(|prev| index < prev) {
                            return;
                        }
                        if *last_index != Some(index) && !content.is_empty() {
                            content.push_str("\n\n");
                        }
                        content.push_str(text);
                        *last_index = Some(index);
                    }
                    _ => return,
                }
                item.revision += 1;
            }
            _ => (),
        }
    }
    pub fn is_final(&self, i: usize, active: Option<&str>) -> bool {
        let item = &self.items[i];
        if item.kind != Kind::Reply
            || item.live()
            || matches!(item.phase, Some(Phase::Commentary | Phase::Partial))
        {
            return false;
        }
        if item.phase.is_none() && active == Some(item.turn()) {
            return false;
        }
        !self.items[i + 1..]
            .iter()
            .take_while(|m| m.turn() == item.turn())
            .any(|m| m.kind != Kind::Notice)
    }
    fn joins_group(&self, i: usize) -> bool {
        if i == 0 {
            return false;
        }
        let prev = &self.items[i - 1];
        let item = &self.items[i];
        prev.turn() == item.turn()
            && matches!((prev.kind,item.kind), (Kind::Work(a), Kind::Work(b)) if (a == Activity::Agent) == (b == Activity::Agent))
    }
    pub fn group_start(&self, i: usize) -> usize {
        let mut start = i;
        while self.joins_group(start) {
            start -= 1;
        }
        start
    }
    pub fn set_follow(&mut self, enabled: bool) {
        let target = if enabled {
            self.items
                .iter()
                .rposition(|m| m.live() && matches!(m.kind, Kind::Work(_)))
        } else {
            None
        };
        self.follow(target);
    }
    fn follow(&mut self, target: Option<usize>) {
        let previous = self
            .followed
            .take()
            .and_then(|key| self.index.get(&key).copied());
        let mut start = self.items.len();
        for (index, open) in [(previous, false), (target, true)] {
            let Some(i) = index else {
                continue;
            };
            if !matches!(self.items[i].kind, Kind::Work(_)) {
                continue;
            }
            let first = self.group_start(i);
            if !self.items[first].manual_group {
                self.items[first].group_open = open;
            }
            if !self.items[i].manual_step {
                self.items[i].expanded = open;
            }
            start = start.min(first);
        }
        self.followed = target.map(|i| self.items[i].key.clone());
        if start < self.items.len() {
            self.rebuild_from(start);
        }
    }
    pub fn toggle_work(&mut self, i: usize, group: bool) {
        let item = &mut self.items[i];
        if group {
            item.manual_group = true;
            item.group_open = !item.group_open;
        } else {
            item.manual_step = true;
            item.expanded = !item.expanded;
        }
        self.rebuild_from(self.group_start(i));
    }
    pub fn expand(&mut self, i: usize) {
        let first = self.group_start(i);
        self.items[first].manual_group = true;
        self.items[first].group_open = true;
        self.items[i].manual_step = true;
        self.items[i].expanded = true;
        self.rebuild_from(first);
    }
    // Folding only changes presentation. Keep prompt and agent indexes intact.
    fn rebuild_from(&mut self, first: usize) {
        self.first_visible = None;
        let row = self
            .rows
            .iter()
            .rposition(|r| matches!(r,Row::Group(start,_) if *start==first))
            .unwrap();
        self.rows.truncate(row);
        self.headers
            .truncate(self.headers.partition_point(|&(i, _)| i < row));
        for i in first..self.items.len() {
            self.append_row(i);
        }
        self.layout_version += 1;
    }
    pub fn layout(&mut self) {
        self.first_visible = None;
        self.layout_version += 1;
        self.rows.clear();
        self.headers.clear();
        self.prompts.clear();
        self.agent_events.clear();
        for i in 0..self.items.len() {
            self.index_item(i);
            self.append_row(i);
        }
    }
    fn index_item(&mut self, i: usize) {
        if self.items[i].kind == Kind::User {
            self.prompts.push(i);
        }
        self.index_agents(i);
    }
    fn index_agents(&mut self, i: usize) {
        if let Detail::Agents { targets, .. } = &self.items[i].detail {
            for (slot, target) in targets.iter().enumerate() {
                let events = self.agent_events.entry(target.thread.clone()).or_default();
                let at = events.partition_point(|&(event, _)| event < i);
                events.insert(at, (i, slot));
            }
        }
    }
    fn append_row(&mut self, i: usize) {
        let item = &self.items[i];
        let same_turn = i > 0 && self.items[i - 1].turn() == item.turn();
        if item.kind == Kind::Gallery {
            if let Some(Row::Gallery(_, end)) = self.rows.last_mut()
                && same_turn
            {
                *end = i + 1;
            } else {
                self.rows.push(Row::Gallery(i, i + 1));
            }
            return;
        }
        if !matches!(item.kind, Kind::Work(_)) {
            self.rows.push(Row::Message(i));
            return;
        }
        let joins = self.joins_group(i);
        if item.kind == Kind::Work(Activity::Agent) {
            if !joins {
                self.last_group_row = self.rows.len();
                self.rows.push(Row::Group(i, i + 1));
                if item.group_open {
                    self.headers.push((self.last_group_row, 0));
                    self.headers.push((self.rows.len(), 1));
                    self.rows.push(Row::Agents(i, i + 1));
                    self.headers.push((self.rows.len(), 0));
                    self.rows.push(Row::End(i));
                }
            } else if let Row::Group(start, end) = &mut self.rows[self.last_group_row] {
                *end = i + 1;
                let start = *start;
                if self.items[start].group_open {
                    self.rows[self.last_group_row + 1] = Row::Agents(start, i + 1);
                }
            }
            return;
        }
        // Keep the header index so appending an expanded step only replaces the end marker.
        let start = match self.rows.last_mut() {
            Some(Row::Group(_, end)) if joins => {
                *end = i + 1;
                return;
            }
            Some(Row::End(start)) if joins => {
                let start = *start;
                self.rows.pop();
                self.headers.pop();
                self.rows[self.last_group_row] = Row::Group(start, i + 1);
                start
            }
            _ => {
                if item.group_open {
                    self.headers.push((self.rows.len(), 0));
                }
                self.last_group_row = self.rows.len();
                self.rows.push(Row::Group(i, i + 1));
                if !item.group_open {
                    return;
                }
                i
            }
        };
        self.headers.push((self.rows.len(), 1));
        self.rows.push(Row::Detail(i));
        if item.expanded {
            self.headers.push((self.rows.len(), 2));
            self.rows.push(Row::Output(i));
        }
        self.headers.push((self.rows.len(), 0));
        self.rows.push(Row::End(start));
    }
}
#[test]
fn nested_headers_stop_before_the_answer() {
    use serde_json::json;
    let mut h = History::default();
    for (i, t) in [
        "userMessage",
        "reasoning",
        "commandExecution",
        "agentMessage",
    ]
    .iter()
    .enumerate()
    {
        h.snapshot(Item::parse("turn", &json!({"id":i.to_string(),"type":t}), true).unwrap());
    }
    h.items[1].group_open = true;
    h.items[1].expanded = true;
    h.layout();
    assert_eq!(h.headers, [(1, 0), (2, 1), (3, 2), (4, 1), (5, 0)]);
    assert_eq!(h.rows[6], Row::Message(3));
    h.delta("turn", "3", "hello");
    h.snapshot(
        Item::parse(
            "turn",
            &json!({"id":"3","type":"agentMessage","text":"hello!"}),
            false,
        )
        .unwrap(),
    );
    assert_eq!(h.items[3].body, "hello!");
}

#[test]
fn user_message_keeps_markdown_and_separates_manifest_attachments() {
    use serde_json::json;

    let item = Item::parse(
        "turn",
        &json!({
            "id": "user",
            "type": "userMessage",
            "content": [{"type": "text", "text": "\r\n# Files mentioned by the user:\r\n\r\n## first.png: E:\\Temp\\first.png\r\nImage attachment: true\r\n\r\n## second.png:\r\nE:\\Temp\\second.png\r\nImage attachment: true\r\n\r\n## My request:\r\n\r\n    保留这个缩进\r\n正文"}]
        }),
        false,
    )
    .unwrap();

    assert_eq!(item.body, "    保留这个缩进\n正文");
    assert_eq!(
        item.user_parts,
        vec![
            UserPart::Image("E:\\Temp\\first.png".into()),
            UserPart::Image("E:\\Temp\\second.png".into()),
        ]
    );
}

#[test]
fn user_message_accepts_structured_image_and_audio_urls() {
    use serde_json::json;

    let item = Item::parse(
        "turn",
        &json!({
            "id": "user",
            "type": "userMessage",
            "content": [
                {"type": "text", "text": "普通 Markdown"},
                {"type": "image", "image_url": {"url": "data:image/png;base64,aGVsbG8="}},
                {"type": "audio", "audio_url": {"url": "C:/Temp/voice.wav"}}
            ]
        }),
        false,
    )
    .unwrap();

    assert_eq!(item.body, "普通 Markdown");
    assert!(
        matches!(item.user_parts[0], UserPart::ImageData(ref bytes) if bytes.as_ref() == b"hello")
    );
    assert_eq!(
        item.user_parts[1],
        UserPart::Audio("C:/Temp/voice.wav".into())
    );
}

#[test]
fn embedded_image_replaces_its_manifest_entry() {
    let item = Item::parse("turn",&serde_json::json!({"type":"userMessage","id":"u","content":[
        {"type":"image","url":"data:image/png;base64,aGVsbG8="},
        {"type":"text","text":"# Files mentioned by the user:\n## pic.png: E:/Temp/pic.png\nImage attachment: true\n## My request:\n这张图"}
    ]}),false).unwrap();
    assert_eq!(item.body, "这张图");
    assert!(matches!(
        item.user_parts.as_slice(),
        [UserPart::ImageData(_)]
    ));
}
#[test]
fn reasoning_titles_survive_empty_sections_and_sparse_completion() {
    use serde_json::json;
    let mut h = History::default();
    let data = json!({"id":"r","type":"reasoning"});
    h.snapshot(Item::parse("t", &data, true).unwrap());
    assert_eq!(h.items[0].activity_text(), "正在思考…");
    h.event(
        "item/reasoning/textDelta",
        &json!({"turnId":"t","itemId":"r","contentIndex":0,"delta":"# 检查请求\n原始内容"}),
        false,
    );
    assert_eq!(h.items[0].activity_text(), "检查请求");
    assert_eq!(
        h.items[0].reasoning_sections().collect::<Vec<_>>(),
        ["原始内容"]
    );
    h.progress(
        "t",
        "r",
        &json!({"summaryIndex":0,"delta":"**分析请求**\n\n第一段正文"}),
    );
    h.progress("t", "r", &json!({"summaryIndex":1}));
    assert_eq!(h.items[0].activity_text(), "分析请求");
    h.progress("t", "r", &json!({"summaryIndex":1,"delta":"**"}));
    assert_eq!(h.items[0].activity_text(), "分析请求");
    h.progress(
        "t",
        "r",
        &json!({"summaryIndex":1,"delta":"验证结果**\n第二段正文"}),
    );
    h.snapshot(Item::parse("t", &data, false).unwrap());
    assert_eq!(h.items[0].activity_text(), "验证结果");
    assert_eq!(
        h.items[0]
            .reasoning_sections()
            .map(str::trim)
            .collect::<Vec<_>>(),
        [
            "**分析请求**\n\n第一段正文",
            "第二段正文",
            "# 检查请求\n原始内容"
        ]
    );

    let title_only = Item::parse(
        "t",
        &json!({"id":"r","type":"reasoning","summary":["**检查**"],"content":["**检查**"]}),
        false,
    )
    .unwrap();
    assert_eq!(title_only.reasoning_sections().count(), 0);
    let inline = Item::parse(
        "t",
        &json!({"id":"r","type":"reasoning","summary":["**检查** 同行正文"]}),
        false,
    )
    .unwrap();
    assert_eq!(
        inline.reasoning_sections().next(),
        Some("**检查** 同行正文")
    );
}

#[test]
fn starts_of_replies_and_plans_fold_only_automatic_work() {
    use serde_json::json;
    for kind in ["agentMessage", "plan", "imageView"] {
        for manual in [false, true] {
            let mut h = History::default();
            let work = json!({"turnId":"t","item":{"id":"work","type":"commandExecution"}});
            h.snapshot(Item::parse("t", &work["item"], true).unwrap());
            h.event("item/started", &work, true);
            if manual {
                h.expand(0);
            }
            h.snapshot(Item::parse("t", &work["item"], false).unwrap());
            h.event("item/completed", &work, true);
            assert!(h.items[0].expanded && h.items[0].group_open);
            let next = json!({"turnId":"t","item":{"id":"next","type":kind,"path":"a.png"}});
            h.snapshot(Item::parse("t", &next["item"], true).unwrap());
            h.event("item/started", &next, true);
            assert_eq!(h.items[0].group_open, manual);
            assert_eq!(h.items[0].expanded, manual);
        }
    }
}

#[test]
fn follow_tracks_new_work_without_overwriting_manual_choices() {
    use serde_json::json;
    let mut h = History::default();
    let start = |h: &mut History, id: &str, kind: &str| {
        let item = json!({"id":id,"type":kind});
        h.snapshot(Item::parse("t", &item, true).unwrap());
        h.event("item/started", &json!({"turnId":"t","item":item}), true);
    };
    start(&mut h, "a", "commandExecution");
    assert!(h.items[0].expanded && h.items[0].group_open);
    start(&mut h, "b", "commandExecution");
    assert!(!h.items[0].expanded && h.items[1].expanded);
    h.toggle_work(0, false);
    h.toggle_work(0, true);
    start(&mut h, "c", "commandExecution");
    assert!(h.items[0].expanded && !h.items[0].group_open && !h.items[1].expanded);
    start(&mut h, "d", "agentMessage");
    start(&mut h, "e", "commandExecution");
    assert!(h.items[4].group_open && h.items[4].expanded);
    h.toggle_work(4, false);
    h.toggle_work(4, false);
    h.toggle_work(4, true);
    h.toggle_work(4, true);
    h.finish_turn("t");
    assert!(h.items[4].group_open && h.items[4].expanded);
    let rows = h.rows.clone();
    let headers = h.headers.clone();
    h.layout();
    assert_eq!(h.rows, rows);
    assert_eq!(h.headers, headers);
}
#[test]
fn patch_title_survives_sparse_completion() {
    use serde_json::json;
    let mut h = History::default();
    let p = json!({"id":"f","type":"fileChange"});
    h.snapshot(Item::parse("t", &p, true).unwrap());
    assert_eq!(h.items[0].title, "正在修改文件…");
    let add = json!({"path":"src/app.rs","kind":{"type":"add"},"diff":"x\ny\n"});
    h.patch_updated("t", "f", &json!([add]));
    assert_eq!(h.items[0].title, "新建 app.rs +2 −0");
    h.patch_updated(
        "t",
        "f",
        &json!([add,{"path":"a","kind":{"type":"delete"},"diff":"z"}]),
    );
    h.snapshot(Item::parse("t", &p, false).unwrap());
    assert_eq!(h.items[0].activity_text(), "修改 app.rs 等 2 个文件 +2 −1");
}
