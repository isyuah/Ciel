use rune::{Color, PillStyle, TextEdit};
use rune_theme_opencode::icons as ic;
use serde::{Deserialize, Serialize};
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
    pub fn plain(&self) -> String {
        match self.kind {
            Kind::Mention => format!("@{}", self.path),
            Kind::Skill => format!("{}{}", '$', self.name),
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

pub fn copy(id: &str) -> Option<String> {
    Reference::decode(id).map(|reference| reference.plain())
}

pub fn style(id: &str) -> PillStyle {
    let (ink, symbol) = match Reference::decode(id).unwrap().kind {
        Kind::Mention => (Color::srgba(0x89dcd4ff), &ic::FILE_DOCUMENT),
        Kind::Skill => (Color::srgba(0xd3b6ffff), &ic::POST_SKILL),
    };
    PillStyle::new()
        .icon(symbol)
        .bg(ink.alpha(0.15))
        .fg(ink)
        .radius(6.)
        .pad_x(6.)
        .margin_x(2.)
}
