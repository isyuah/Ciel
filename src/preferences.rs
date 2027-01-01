use crate::wallpaper::Appearance;
use rune::Tx;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::PathBuf,
};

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
    pub project_root: Option<PathBuf>,
    pub browser: crate::workbench::browser::Preferences,
    pub workbench: crate::workbench::Preferences,
    pub desktop: crate::desktop::Preferences,
    pub updates: crate::update::Preferences,
    pub auto_title: crate::auto_title::Preferences,
    pub generative: Generative,
    pub nickname: String,
    pub codex: String,
    pub disable_plugin_suggestions: bool,
    pub avatar: String,
    pub fonts: [String; 4],
    pub detached_threads: HashSet<String>,
    pub pinned: HashSet<String>,
    pub sidebar_width: f32,
    pub detailed_sessions: bool,
    pub recent_by_visit: bool,
    pub project_view: bool,
    pub project_flyout: bool,
    pub last_thread: Option<String>,
    /// Last explicit visit in Unix microseconds, keyed by server thread ID.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub visits: HashMap<String, i64>,
    pub plan_threads: HashSet<String>,
    pub reading_width: usize,
    pub font_size: f32,
    pub code_size: f32,
    pub ui_size: f32,
    pub compact: bool,
    pub link_preview_local: bool,
    pub link_preview_web: bool,
    pub follow_latest: bool,
    pub double_esc: bool,
    pub editor: String,
    pub accent: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<PathBuf>,
    #[serde(skip_serializing_if = "HashSet::is_empty")]
    pub closed_groups: HashSet<String>,
    pub compact_meter: bool,
    pub enter: Shortcut,
    pub ctrl_enter: Shortcut,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            project_root: None,
            workbench: Default::default(),
            browser: Default::default(),
            desktop: Default::default(),
            updates: Default::default(),
            auto_title: Default::default(),
            generative: Generative::Ciel,
            nickname: String::new(),
            codex: "codex".into(),
            disable_plugin_suggestions: true,
            avatar: String::new(),
            fonts: Default::default(),
            detached_threads: HashSet::new(),
            pinned: HashSet::new(),
            sidebar_width: 268.,
            detailed_sessions: false,
            recent_by_visit: false,
            project_view: false,
            project_flyout: false,
            last_thread: None,
            visits: HashMap::new(),
            plan_threads: HashSet::new(),
            reading_width: 0,
            font_size: 15.,
            code_size: 13.,
            ui_size: 100.,
            compact: false,
            link_preview_local: true,
            link_preview_web: false,
            follow_latest: true,
            double_esc: true,
            editor: String::new(),
            accent: 0xffffffff,
            folders: vec![],
            closed_groups: HashSet::new(),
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
        if cfg!(test) || rune::is_headless() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_theme_preference_does_not_discard_user_settings() {
        let prefs: Preferences =
            serde_json::from_str(r#"{"color_scheme":1,"font_size":19.0,"compact":true}"#).unwrap();
        assert_eq!(prefs.font_size, 19.);
        assert!(prefs.compact);
        assert!(!prefs.project_view && !prefs.project_flyout);
        assert!(prefs.visits.is_empty());
        assert!(prefs.link_preview_local);
        assert!(!prefs.link_preview_web);
        assert!(prefs.disable_plugin_suggestions);
        assert!(
            serde_json::to_value(prefs)
                .unwrap()
                .get("color_scheme")
                .is_none()
        );
    }
}
