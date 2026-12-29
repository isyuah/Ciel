use crate::wallpaper::Appearance;
use rune::Tx;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, io, path::PathBuf};

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize, Debug)]
pub enum Shortcut {
    #[default]
    Queue,
    Steer,
    Newline,
}
impl Shortcut {
    pub fn label(self) -> &'static str {
        match self {
            Self::Queue => "排队",
            Self::Steer => "插队",
            Self::Newline => "换行",
        }
    }
}
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug, Hash)]
pub enum Generative {
    Off,
    Codex,
    #[default]
    Ciel,
}
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub generative: Generative,
    pub nickname: String,
    pub codex: String,
    pub avatar: String,
    pub fonts: [String; 4],
    pub pinned: HashSet<String>,
    pub loose: HashSet<String>,
    pub folders: Vec<PathBuf>,
    pub compact_meter: bool,
    pub enter: Shortcut,
    pub ctrl_enter: Shortcut,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            generative: Generative::Ciel,
            nickname: String::new(),
            codex: "codex".into(),
            avatar: String::new(),
            fonts: Default::default(),
            pinned: HashSet::new(),
            loose: HashSet::new(),
            folders: vec![],
            compact_meter: false,
            enter: Shortcut::Queue,
            ctrl_enter: Shortcut::Steer,
        }
    }
}
impl Preferences {
    fn file() -> io::Result<PathBuf> {
        Ok(Appearance::file()?.with_file_name("interface.json"))
    }
    pub fn read() -> io::Result<Self> {
        let file = Self::file()?;
        if !file.try_exists()? {
            return Ok(Self::default());
        }
        Ok(serde_json::from_slice(&fs::read(file)?)?)
    }
    pub fn save(&self) -> io::Result<()> {
        if rune::is_headless() {
            return Ok(());
        }
        let path = Self::file()?;
        fs::create_dir_all(path.parent().unwrap())?;
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temp, path)
    }
    pub fn name(&self) -> &str {
        if self.nickname.is_empty() {
            "Ciel"
        } else {
            &self.nickname
        }
    }
    pub fn apply(&self, tx: &mut Tx) {
        let stack = |pair: &[String], default: &str| {
            let mut names = pair
                .iter()
                .filter(|name| !name.is_empty())
                .map(|name| format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\"")))
                .collect::<Vec<_>>();
            names.push(default.into());
            names.join(", ")
        };
        tx.set_font_families(
            stack(&self.fonts[..2], "Inter, Microsoft YaHei UI, sans-serif"),
            stack(&self.fonts[2..], "ui-monospace, Microsoft YaHei UI"),
        );
    }
}
