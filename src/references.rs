use rune::{PillStyle, TextEdit};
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
    Terminal(&'a str),
    Web(&'a str),
}
impl<'a> Inline<'a> {
    pub fn decode(id: &'a str) -> Option<Self> {
        let (kind, rest) = id.split_once(':')?;
        let (_, body) = rest.split_once(':')?;
        match kind {
            "text" => Some(Self::Text(body)),
            "image" => Some(Self::Image(body)),
            "audio" => Some(Self::Audio(body)),
            "terminal" => Some(Self::Terminal(body)),
            "web" => Some(Self::Web(body)),
            _ => None,
        }
    }
    pub fn body(self) -> &'a str {
        match self {
            Self::Text(body)
            | Self::Image(body)
            | Self::Audio(body)
            | Self::Terminal(body)
            | Self::Web(body) => body,
        }
    }
    pub fn insert(self, edit: &mut TextEdit, range: Range<usize>, label: &str) {
        let kind = match self {
            Self::Text(_) => "text",
            Self::Image(_) => "image",
            Self::Audio(_) => "audio",
            Self::Terminal(_) => "terminal",
            Self::Web(_) => "web",
        };
        let stamp = stamp();
        edit.replace_with_pill(range, format!("{kind}:{stamp}:{}", self.body()), label);
    }
}

#[derive(Serialize, Deserialize)]
pub struct WebReference {
    pub title: String,
    pub url: String,
    pub content: WebContent,
}

#[derive(Serialize, Deserialize)]
pub enum WebContent {
    Page,
    Error(String),
    Element {
        selector: String,
        tag: String,
        text: String,
        size: [u32; 2],
        styles: Option<String>,
        screenshot: Option<String>,
    },
}
impl WebReference {
    pub fn insert(&self, edit: &mut TextEdit, range: Range<usize>) {
        let (kind, name) = match &self.content {
            WebContent::Page => ("网页", &self.title),
            WebContent::Error(_) => ("网页错误", &self.title),
            WebContent::Element { text, tag, .. } => {
                ("网页元素", if text.trim().is_empty() { tag } else { text })
            }
        };
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let label = if name.is_empty() {
            kind.into()
        } else {
            format!("{kind}「{}」", name.chars().take(36).collect::<String>())
        };
        Inline::Web(&serde_json::to_string(self).unwrap()).insert(edit, range, &label);
    }
    pub fn prompt(&self) -> String {
        match &self.content {
            WebContent::Page => format!("网页 {}\n{}", self.title, self.url),
            WebContent::Error(message) => format!("网页 {}\n错误 {message}", self.url),
            WebContent::Element {
                selector,
                text,
                size,
                styles,
                ..
            } => {
                let mut prompt = format!(
                    "网页 {}\n元素 {selector}\n尺寸 {} × {}\n{text}",
                    self.url, size[0], size[1]
                );
                if let Some(styles) = styles {
                    prompt.push_str(&format!("\n样式 {styles}"));
                }
                prompt
            }
        }
    }
    pub fn decode(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }
    pub fn screenshot(&self) -> Option<&str> {
        match &self.content {
            WebContent::Element { screenshot, .. } => screenshot.as_deref(),
            _ => None,
        }
    }
}

fn stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

pub fn valid(id: &str) -> bool {
    match Inline::decode(id) {
        Some(Inline::Web(body)) => WebReference::decode(body).is_some_and(|web| {
            web.screenshot().is_none_or(|url| {
                url.starts_with("data:image/png;base64,")
                    && matches!(crate::items::image_part(url), Some(crate::items::UserPart::ImageData(bytes)) if bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
            })
        }),
        Some(_) => true,
        None => Reference::decode(id).is_some() || Code::decode(id).is_some(),
    }
}

pub fn copy(id: &str) -> Option<String> {
    if let Some(mark) = Inline::decode(id) {
        return Some(match mark {
            Inline::Web(body) => WebReference::decode(body)?.prompt(),
            _ => mark.body().to_owned(),
        });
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
            Some(mark @ (Inline::Terminal(_) | Inline::Web(_))) => {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                if let Inline::Web(body) = mark {
                    let web = WebReference::decode(body).unwrap();
                    text.push_str(&web.prompt());
                    if let Some(image) = web.screenshot() {
                        parts.push(json!({"type":"image","url":image}));
                    }
                } else {
                    text.push_str(mark.body());
                }
                if offset < edit.text.len() && !edit.text[offset..].starts_with('\n') {
                    text.push('\n');
                }
            }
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
        Some(Inline::Text(_)) => (crate::ui::pair(0xa6d8ffff, 0x114985ff), &ic::OUTLINE_TEXT),
        Some(Inline::Image(_)) => (crate::ui::pair(0x89dcd4ff, 0x00584fff), &ic::OUTLINE_PHOTO),
        Some(Inline::Audio(_)) => (
            crate::ui::pair(0x89dcd4ff, 0x00584fff),
            &ic::OUTLINE_WAVE_AUDIO,
        ),
        Some(Inline::Terminal(_)) => (crate::ui::pair(0xb4c7e7ff, 0x2e476aff), &ic::TERMINAL),
        Some(Inline::Web(_)) => (crate::ui::pair(0x89dcd4ff, 0x00584fff), &ic::GLOBE),
        None if id.starts_with("code:") => (crate::ui::pair(0xf1ca87ff, 0x754200ff), &ic::CODE),
        None => match Reference::decode(id).unwrap().kind {
            Kind::Mention => (crate::ui::pair(0x89dcd4ff, 0x00584fff), &ic::FILE_DOCUMENT),
            Kind::Skill => (crate::ui::pair(0xd3b6ffff, 0x59328aff), &ic::POST_SKILL),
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
