use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    User,
    Reply,
    Work(Activity),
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
fn user_text(v: &Value) -> String {
    v["content"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| match p["type"].as_str().unwrap_or_default() {
            "text" => p["text"].as_str().unwrap_or_default().to_owned(),
            "image" | "localImage" => "[图片]".into(),
            "localAudio" | "audio" => "[音频]".into(),
            _ => format!("@{}", p["name"].as_str().unwrap_or("文件")),
        })
        .collect::<Vec<_>>()
        .join("\n")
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
        let (kind, title, body) = match get("type") {
            "userMessage" => (Kind::User, String::new(), user_text(v)),
            "agentMessage" | "plan" => (Kind::Reply, String::new(), get("text").into()),
            "reasoning" => (
                Kind::Work(Activity::Think),
                "思考摘要".into(),
                strings(&v["summary"]),
            ),
            "commandExecution" => (
                Kind::Work(Activity::command(v)),
                format!("运行  {}", get("command")),
                get("aggregatedOutput").into(),
            ),
            "fileChange" => (
                Kind::Work(Activity::Edit),
                "文件更改".into(),
                v["changes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|f| {
                        format!(
                            "{}\n{}",
                            f["path"].as_str().unwrap_or_default(),
                            f["diff"].as_str().unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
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
            ),
            "webSearch" => (
                Kind::Work(Activity::Search),
                "搜索网页".into(),
                get("query").into(),
            ),
            "collabAgentToolCall" => (
                Kind::Work(Activity::Agent),
                format!("协作  {}", get("tool")),
                get("prompt").into(),
            ),
            "contextCompaction" => (
                Kind::Work(Activity::Compact),
                "压缩上下文".into(),
                get("status").into(),
            ),
            "imageView" | "imageGeneration" => (
                Kind::Work(Activity::Image),
                "图片".into(),
                get("path").into(),
            ),
            _ => return None,
        };
        Some(Self {
            key,
            kind,
            title,
            body,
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
            *old = item;
        } else {
            self.index.insert(item.key.clone(), self.items.len());
            self.items.push(item);
            self.layout();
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
