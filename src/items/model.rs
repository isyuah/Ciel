use super::*;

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
    pub(super) fn command(v: &Value) -> Self {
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
    pub(super) fn tool(name: &str) -> Self {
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
    pub service: std::cell::OnceCell<Option<String>>,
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
    pub changes: Vec<Change>,
    pub exit_code: Option<i64>,
    pub(super) live: Option<Progress>,
    pub(super) revision: u64,
    pub expanded: bool,
    pub group_open: bool,
    pub(super) manual_group: bool,
    pub(super) manual_step: bool,
    pub long_prompt: bool,
}
pub(super) enum Progress {
    Started,
    Summary { index: u64, start: usize },
    Tool(String),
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
    pub(super) fn new(key: String, live: bool) -> Self {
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
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn invalidate(&mut self) {
        self.revision += 1;
    }
}
