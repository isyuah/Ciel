use rune::{Color, PillStyle, TextEdit};
use rune_theme_opencode::icons as ic;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{ops::Range, path::Path};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Mention,
    Skill,
}

// Each atomic mark owns its target, so undo and redo restore it together with its label.
#[derive(Serialize, Deserialize, Clone)]
pub struct Reference {
    #[serde(rename = "type")]
    pub kind: Kind,
    pub name: String,
    pub path: String,
}

impl Reference {
    pub fn file(path: &Path) -> Self {
        Self {
            kind: Kind::Mention,
            name: path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            path: path.to_string_lossy().into_owned(),
        }
    }
    pub fn decode(id: &str) -> Option<Self> {
        serde_json::from_str(id).ok()
    }
    pub(crate) fn plain(&self) -> String {
        match self.kind {
            Kind::Mention => format!("@{}", self.path),
            Kind::Skill => format!("${}", self.name),
        }
    }
    pub fn insert(&self, edit: &mut TextEdit, range: Range<usize>) {
        let prefix = if self.kind == Kind::Skill { '$' } else { '@' };
        edit.replace_with_pill(
            range,
            serde_json::to_string(self).unwrap(),
            &format!("{prefix}{}", self.name),
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    File,
    Before,
    After,
}

// The draft owns the quoted snapshot, including deleted lines from a diff.
#[derive(Clone, Serialize, Deserialize)]
pub struct Code {
    pub path: std::path::PathBuf,
    pub start: usize,
    pub end: usize,
    pub source: Source,
    pub text: String,
    pub comment: String,
}
impl Code {
    pub fn decode(id: &str) -> Option<Self> {
        let (_, body) = id.strip_prefix("code:")?.split_once(':')?;
        let code: Self = serde_json::from_str(body).ok()?;
        (code.start > 0 && code.end >= code.start && code.path.is_absolute()).then_some(code)
    }
    pub fn lines(&self) -> String {
        if self.start == self.end {
            format!("L{}", self.start)
        } else {
            format!("L{}-L{}", self.start, self.end)
        }
    }
    pub fn insert(&self, edit: &mut TextEdit, range: Range<usize>) {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let kind = if self.comment.is_empty() {
            "引用"
        } else {
            "批注"
        };
        let label = format!("{kind} {name} {}", self.lines()).replace(['\r', '\n'], " ");
        edit.replace_with_pill(
            range,
            format!("code:{}:{}", stamp(), serde_json::to_string(self).unwrap()),
            &label,
        );
    }
    fn plain(&self) -> String {
        let side = match self.source {
            Source::File => "引用时",
            Source::Before => "变更前",
            Source::After => "变更后",
        };
        let mut text = format!("\n{}#{}（{}）\n", self.path.display(), self.lines(), side);
        for line in self.text.split('\n') {
            text.push_str("> ");
            text.push_str(line);
            text.push('\n');
        }
        if !self.comment.is_empty() {
            text.push_str("批注：");
            text.push_str(&self.comment);
            text.push('\n');
        }
        text
    }
}

// These local marks expand to protocol text or media. Keep large pasted bodies unescaped
// in the mark: layout only inspects the prefix, even for multi-megabyte logs.
#[derive(Clone, Copy, PartialEq)]
pub enum Inline<'a> {
    Text(&'a str),
    Image(&'a str),
    Audio(&'a str),
}
impl<'a> Inline<'a> {
    pub fn decode(id: &'a str) -> Option<Self> {
        let (kind, rest) = id.split_once(':')?;
        let (_, body) = rest.split_once(':')?;
        match kind {
            "text" => Some(Self::Text(body)),
            "image" => Some(Self::Image(body)),
            "audio" => Some(Self::Audio(body)),
            _ => None,
        }
    }
    pub fn body(self) -> &'a str {
        match self {
            Self::Text(body) | Self::Image(body) | Self::Audio(body) => body,
        }
    }
    pub fn insert(self, edit: &mut TextEdit, range: Range<usize>, label: &str) {
        let kind = match self {
            Self::Text(_) => "text",
            Self::Image(_) => "image",
            Self::Audio(_) => "audio",
        };
        let stamp = stamp();
        edit.replace_with_pill(range, format!("{kind}:{stamp}:{}", self.body()), label);
    }
}

fn stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

pub fn valid(id: &str) -> bool {
    Inline::decode(id).is_some() || Reference::decode(id).is_some() || Code::decode(id).is_some()
}

pub fn copy(id: &str) -> Option<String> {
    if let Some(mark) = Inline::decode(id) {
        return Some(mark.body().to_owned());
    }
    Reference::decode(id)
        .map(|reference| reference.plain())
        .or_else(|| Code::decode(id).map(|code| code.plain()))
}

pub fn input(edit: &TextEdit, quotes: &[String]) -> (String, Vec<Value>, Vec<Value>) {
    let mut parts = vec![];
    let mut text = String::new();
    for quote in quotes {
        for line in quote.lines() {
            text.push_str("> ");
            text.push_str(line);
            text.push('\n');
        }
        text.push('\n');
    }
    let mut elements = vec![];
    let mut offset = 0;
    for (range, id) in edit.pills() {
        text.push_str(&edit.text[offset..range.start]);
        offset = range.end;
        match Inline::decode(id) {
            Some(Inline::Text(body)) => text.push_str(body),
            Some(Inline::Image(url)) => parts.push(json!({"type":"image","url":url})),
            Some(Inline::Audio(url)) => parts.push(json!({"type":"audio","url":url})),
            None if id.starts_with("code:") => text.push_str(&Code::decode(id).unwrap().plain()),
            None => {
                let reference = Reference::decode(id).unwrap();
                let start = text.len();
                text.push_str(&reference.plain());
                elements.push(json!({
                    "byteRange":{"start":start,"end":text.len()},
                    "placeholder":&edit.text[range]
                }));
                parts.push(json!(reference));
            }
        }
    }
    text.push_str(edit.text[offset..].trim_end());
    (text, elements, parts)
}

pub fn style(id: &str) -> PillStyle {
    let (ink, symbol) = match Inline::decode(id) {
        Some(Inline::Text(_)) => (Color::srgba(0xa6d8ffff), &ic::OUTLINE_TEXT),
        Some(Inline::Image(_)) => (Color::srgba(0x89dcd4ff), &ic::OUTLINE_PHOTO),
        Some(Inline::Audio(_)) => (Color::srgba(0x89dcd4ff), &ic::OUTLINE_WAVE_AUDIO),
        None if id.starts_with("code:") => (Color::srgba(0xf1ca87ff), &ic::CODE),
        None => match Reference::decode(id).unwrap().kind {
            Kind::Mention => (Color::srgba(0x89dcd4ff), &ic::FILE_DOCUMENT),
            Kind::Skill => (Color::srgba(0xd3b6ffff), &ic::POST_SKILL),
        },
    };
    PillStyle::new()
        .icon(symbol)
        .bg(ink.alpha(0.15))
        .fg(ink)
        .radius(6.)
        .pad_x(6.)
        .margin_x(2.)
}
