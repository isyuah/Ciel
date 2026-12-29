use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::sync::Arc;
use std::{collections::HashMap, path::PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    User,
    Reply,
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
    Compact,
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
    index: HashMap<String, usize>,
    pub rows: Vec<Row>,
    pub headers: Vec<(usize, u8)>,
    pub prompts: Vec<usize>,
    pub generation: u64,
    pub layout_version: u64,
}
pub struct Item {
    pub key: String,
    pub kind: Kind,
    pub title: String,
    pub body: String,
    pub user_parts: Vec<UserPart>,
    pub changes: Vec<crate::output::Change>,
    pub exit_code: Option<i64>,
    live: Option<Progress>,
    pub revision: u64,
    pub expanded: bool,
    pub group_open: bool,
}
enum Progress {
    Started,
    Summary { index: u64, start: usize },
    Tool(String),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Message(usize),
    Group(usize, usize),
    Detail(usize),
    Output(usize),
    End(usize),
}
impl Row {
    pub fn key(self, history: &History) -> String {
        let (kind, i) = match self {
            Self::Message(i) => ("message", i),
            Self::Group(i, _) => ("group", i),
            Self::Detail(i) => ("detail", i),
            Self::Output(i) => ("output", i),
            Self::End(i) => ("end", i),
        };
        format!("{kind}-{}", history.items[i].key)
    }
}
fn strings(value: &Value) -> String {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("\n\n")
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
    value.find("//").or_else(|| value.find("\\\\"))
}

fn is_image_path(path: &str) -> bool {
    matches!(
        path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()),
        Some(ext) if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "avif" | "svg" | "ico")
    )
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
                    parts.push(UserPart::File(name.to_owned()));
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
                parts.push(UserPart::File(name));
            }
        } else {
            pending_name = Some(name);
        }
    }
    parts
}

fn message_text<'a>(part: &'a Value, inline: &mut std::collections::HashSet<&'a str>) -> String {
    let text = part["text"].as_str().unwrap_or_default();
    let mut result = String::new();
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
        if start < offset
            || !(value.starts_with('@') && label.starts_with('@')
                || value.starts_with('$') && label == value)
        {
            continue;
        }
        inline.insert(value);
        result.push_str(&text[offset..start]);
        result.push_str(label);
        offset = end;
    }
    result.push_str(&text[offset..]);
    result
}

fn user_content(v: &Value) -> (String, Vec<UserPart>) {
    let content = v["content"].as_array().into_iter().flatten();
    let mut inline = std::collections::HashSet::new();
    let raw_text = content
        .clone()
        .filter(|part| part["type"] == "text")
        .map(|part| message_text(part, &mut inline))
        .collect::<Vec<_>>()
        .join("\n");
    let mut parts = vec![];
    for part in content {
        match part["type"].as_str().unwrap_or_default() {
            "localImage" => {
                if let Some(path) = part["path"].as_str() {
                    parts.push(UserPart::Image(path.into()));
                }
            }
            "image" => {
                if let Some(url) = part["url"]
                    .as_str()
                    .or_else(|| part["image_url"].as_str())
                    .or_else(|| part["image_url"]["url"].as_str())
                {
                    if let Some(encoded) = url.strip_prefix("data:image/").and_then(|value| {
                        value
                            .split_once(",")
                            .filter(|(meta, _)| meta.ends_with(";base64"))
                            .map(|(_, data)| data)
                    }) && let Ok(bytes) = STANDARD.decode(encoded)
                    {
                        parts.push(UserPart::ImageData(bytes.into()));
                    } else {
                        parts.push(UserPart::ImageUrl(url.to_owned()));
                    }
                } else if let Some(id) = part["fileId"].as_str() {
                    parts.push(UserPart::File(id.to_owned()));
                }
            }
            "localAudio" => {
                if let Some(path) = part["path"].as_str() {
                    parts.push(UserPart::Audio(path.to_owned()));
                }
            }
            "audio" => {
                let label = part["url"]
                    .as_str()
                    .or_else(|| part["audio_url"].as_str())
                    .or_else(|| part["audio_url"]["url"].as_str())
                    .or_else(|| part["fileId"].as_str())
                    .unwrap_or("音频附件");
                parts.push(UserPart::Audio(label.to_owned()));
            }
            "mention"
                if part["path"]
                    .as_str()
                    .is_some_and(|path| inline.contains(format!("@{path}").as_str())) =>
            {
                continue;
            }
            "skill"
                if part["name"]
                    .as_str()
                    .is_some_and(|name| inline.contains(format!("${name}").as_str())) =>
            {
                continue;
            }
            "mention" => parts.push(UserPart::File(
                part["name"]
                    .as_str()
                    .or_else(|| part["path"].as_str())
                    .unwrap_or("项目文件")
                    .to_owned(),
            )),
            "skill" => parts.push(UserPart::Skill(
                part["name"]
                    .as_str()
                    .or_else(|| part["path"].as_str())
                    .unwrap_or("Skill")
                    .to_owned(),
            )),
            _ => (),
        }
    }
    // Codex may include the same pasted image both inline and in its file manifest.
    let mut embedded = parts
        .iter()
        .filter(|p| matches!(p, UserPart::ImageData(_) | UserPart::ImageUrl(_)))
        .count();
    for part in manifest_parts(&raw_text) {
        if parts.contains(&part) {
            continue;
        }
        if matches!(part, UserPart::Image(_)) && embedded > 0 {
            embedded -= 1;
            continue;
        }
        parts.push(part);
    }
    (clean_user_text(&raw_text), parts)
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
        let start = match self.live {
            Some(Progress::Summary { start, .. }) => start,
            _ => 0,
        };
        let line = self.body[start..]
            .trim_start()
            .lines()
            .next()
            .unwrap_or_default();
        let heading = line.trim_start_matches(['#', ' ', '*', '_']);
        let heading = heading
            .split_once("**")
            .map_or(heading, |(title, _)| title)
            .trim_end_matches(['*', '_', ' ']);
        if !heading.is_empty() {
            heading
        } else if self.live() {
            "正在思考…"
        } else {
            &self.title
        }
    }
    pub fn turn(&self) -> &str {
        self.key.split_once('/').unwrap().0
    }
    pub fn parse(turn: &str, v: &Value, live: bool) -> Option<Self> {
        let key = format!("{turn}/{}", v["id"].as_str()?);
        let get = |k: &str| v[k].as_str().unwrap_or_default();
        let (kind, title, body, user_parts) = match get("type") {
            "userMessage" => {
                let (body, parts) = user_content(v);
                (Kind::User, String::new(), body, parts)
            }
            "agentMessage" | "plan" => (Kind::Reply, String::new(), get("text").into(), vec![]),
            "reasoning" => (
                Kind::Work(Activity::Think),
                "思考摘要".into(),
                strings(&v["summary"]),
                vec![],
            ),
            "commandExecution" => (
                Kind::Work(Activity::command(v)),
                format!("运行  {}", get("command")),
                get("aggregatedOutput").into(),
                vec![],
            ),
            "fileChange" => (
                Kind::Work(Activity::Edit),
                "文件更改".into(),
                String::new(),
                vec![],
            ),
            "mcpToolCall" | "dynamicToolCall" => (
                Kind::Work(Activity::tool(get("tool"))),
                format!("调用  {} {}", get("server"), get("tool")),
                format!(
                    "{:#}\n{:#}",
                    v["arguments"],
                    if v["error"].is_null() {
                        &v["result"]
                    } else {
                        &v["error"]
                    }
                ),
                vec![],
            ),
            "webSearch" => (
                Kind::Work(Activity::Search),
                "搜索网页".into(),
                get("query").into(),
                vec![],
            ),
            "collabAgentToolCall" => (
                Kind::Work(Activity::Agent),
                format!("协作  {}", get("tool")),
                get("prompt").into(),
                vec![],
            ),
            "contextCompaction" => (
                Kind::Work(Activity::Compact),
                "压缩上下文".into(),
                get("status").into(),
                vec![],
            ),
            "imageView" | "imageGeneration" => (
                Kind::Work(Activity::Image),
                "图片".into(),
                get("path").into(),
                vec![],
            ),
            _ => return None,
        };
        Some(Self {
            key,
            kind,
            title,
            body,
            user_parts,
            changes: crate::output::Change::list(&v["changes"]),
            exit_code: v["exitCode"].as_i64(),
            live: live.then_some(Progress::Started),
            revision: 0,
            expanded: false,
            group_open: false,
        })
    }
}
impl History {
    pub fn prepend(&mut self, mut before: Vec<Item>) {
        before.retain(|item| !self.index.contains_key(&item.key));
        before.append(&mut self.items);
        self.items = before;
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
        if let Some(&index) = self.index.get(&item.key) {
            let old = &mut self.items[index];
            item.revision = old.revision + 1;
            item.expanded = old.expanded;
            item.group_open = old.group_open;
            if item.body.is_empty() {
                item.body = std::mem::take(&mut old.body);
            }
            if item.changes.is_empty() {
                item.changes = std::mem::take(&mut old.changes);
            }
            if item.user_parts.is_empty() {
                item.user_parts = std::mem::take(&mut old.user_parts);
            }
            *old = item;
        } else {
            self.index.insert(item.key.clone(), self.items.len());
            self.items.push(item);
            self.layout();
        }
    }
    pub fn patch_updated(&mut self, turn: &str, id: &str, changes: &Value) {
        if let Some(&i) = self.index.get(&format!("{turn}/{id}"))
            && self.items[i].live()
        {
            self.items[i].changes = crate::output::Change::list(changes);
            self.items[i].revision += 1;
        }
    }
    pub fn delta(&mut self, turn: &str, id: &str, text: &str) {
        if let Some(&i) = self.index.get(&format!("{turn}/{id}"))
            && self.items[i].live()
        {
            let item = &mut self.items[i];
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
            }
        }
    }
    pub fn finish_turn(&mut self, turn: &str) {
        for item in self
            .items
            .iter_mut()
            .rev()
            .take_while(|item| item.turn() == turn)
        {
            if item.live.take().is_some() {
                item.revision += 1;
            }
        }
    }
    pub fn layout(&mut self) {
        self.layout_version += 1;
        self.rows.clear();
        self.headers.clear();
        self.prompts.clear();
        let mut i = 0;
        while i < self.items.len() {
            let item = &self.items[i];
            if !matches!(item.kind, Kind::Work(_)) {
                if item.kind == Kind::User {
                    self.prompts.push(i);
                }
                self.rows.push(Row::Message(i));
                i += 1;
                continue;
            }
            let start = i;
            while i < self.items.len() && matches!(self.items[i].kind, Kind::Work(_)) {
                i += 1;
            }
            if item.group_open {
                self.headers.push((self.rows.len(), 0));
            }
            self.rows.push(Row::Group(start, i));
            if item.group_open {
                for j in start..i {
                    self.headers.push((self.rows.len(), 1));
                    self.rows.push(Row::Detail(j));
                    if self.items[j].expanded {
                        // A leaf participates in both ancestor clips without pinning any text.
                        self.headers.push((self.rows.len(), 2));
                        self.rows.push(Row::Output(j));
                    }
                }
                self.headers.push((self.rows.len(), 0));
                self.rows.push(Row::End(start));
            }
        }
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
    let (text, parts) = user_content(&serde_json::json!({"content":[
        {"type":"image","url":"data:image/png;base64,aGVsbG8="},
        {"type":"text","text":"# Files mentioned by the user:\n## pic.png: E:/Temp/pic.png\nImage attachment: true\n## My request:\n这张图"}
    ]}));
    assert_eq!(text, "这张图");
    assert!(matches!(parts.as_slice(), [UserPart::ImageData(_)]));
}
