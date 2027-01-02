use rune::{Family, TextStyle, Tx};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::PathBuf,
};

pub const DEFAULT_CODE_SIZE: f32 = 13.;
pub const DEFAULT_ACCENT: u32 = 0xffffffff;
#[cfg(target_os = "linux")]
pub const UI_FONTS: &str = "Inter, Noto Sans CJK SC, sans-serif";
#[cfg(windows)]
pub const UI_FONTS: &str = "Inter, Microsoft YaHei UI, sans-serif";
#[cfg(target_os = "linux")]
const MONO_FALLBACK: &str = "Noto Sans Mono CJK SC, Noto Sans CJK SC";
#[cfg(windows)]
const MONO_FALLBACK: &str = "Microsoft YaHei UI";
#[cfg(target_os = "macos")]
pub const UI_FONTS: &str = "system-ui, PingFang SC, sans-serif";
#[cfg(target_os = "macos")]
const MONO_FALLBACK: &str = "Menlo, PingFang SC";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    System,
    Light,
    #[default]
    Dark,
}

impl ThemeMode {
    pub fn native(self) -> rune::ColorScheme {
        match self {
            Self::System => rune::ColorScheme::System,
            Self::Light => rune::ColorScheme::Light,
            Self::Dark => rune::ColorScheme::Dark,
        }
    }
}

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
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub token_prices: HashMap<String, [f64; 3]>,
    pub nickname: String,
    pub codex: String,
    #[serde(skip)]
    pub(crate) codex_input: rune::TextEdit,
    pub disable_plugin_suggestions: bool,
    pub expose_audio_tool: bool,
    pub avatar: String,
    pub fonts: [String; 4],
    pub terminal_fonts: [String; 2],
    pub terminal_size: Option<f32>,
    #[serde(skip)]
    pub(crate) terminal_family: std::cell::OnceCell<Family>,
    pub detached_threads: HashSet<String>,
    pub pinned: HashSet<String>,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub thread_order: HashMap<String, usize>,
    pub sidebar_width: f32,
    #[serde(default)]
    pub sidebar_sort: crate::sidebar::Sort,
    #[serde(skip)]
    pub tasks: crate::sidebar::TaskPreferences,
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
    pub theme: ThemeMode,
    pub accent: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<PathBuf>,
    #[serde(skip_serializing_if = "HashSet::is_empty")]
    pub closed_groups: HashSet<String>,
    pub compact_meter: bool,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub bindings: HashMap<String, String>,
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
            token_prices: Default::default(),
            nickname: String::new(),
            codex: "codex".into(),
            codex_input: rune::TextEdit::new("codex"),
            disable_plugin_suggestions: true,
            expose_audio_tool: true,
            avatar: String::new(),
            fonts: Default::default(),
            terminal_fonts: Default::default(),
            terminal_size: None,
            terminal_family: Default::default(),
            detached_threads: HashSet::new(),
            pinned: HashSet::new(),
            thread_order: Default::default(),
            sidebar_width: 268.,
            sidebar_sort: crate::sidebar::Sort::default(),
            tasks: Default::default(),
            detailed_sessions: false,
            recent_by_visit: false,
            project_view: false,
            project_flyout: false,
            last_thread: None,
            visits: HashMap::new(),
            plan_threads: HashSet::new(),
            reading_width: 0,
            font_size: 15.,
            code_size: DEFAULT_CODE_SIZE,
            ui_size: 100.,
            compact: false,
            link_preview_local: true,
            link_preview_web: false,
            follow_latest: true,
            double_esc: true,
            editor: String::new(),
            theme: ThemeMode::default(),
            accent: DEFAULT_ACCENT,
            folders: vec![],
            closed_groups: HashSet::new(),
            compact_meter: false,
            bindings: Default::default(),
            enter: Shortcut::Queue,
            ctrl_enter: Shortcut::Steer,
        }
    }
}
pub(crate) fn write_json(path: PathBuf, value: &impl Serialize) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(temp, path)
}

impl Preferences {
    fn file() -> io::Result<PathBuf> {
        Ok(crate::paths::data()?.join("interface.json"))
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
        write_json(Self::file()?, self)
    }
    pub fn name(&self) -> &str {
        if self.nickname.is_empty() {
            "Ciel"
        } else {
            &self.nickname
        }
    }
    pub fn set_codex_path(&mut self, value: impl Into<String>) {
        let raw = value.into();
        let trimmed = raw.trim();
        self.codex = if trimmed.is_empty() {
            "codex".into()
        } else {
            trimmed.to_owned()
        };
        self.codex_input = rune::TextEdit::new(&self.codex);
    }
    pub fn apply(&mut self, tx: &mut Tx) {
        self.terminal_family.take();
        let [ui, ui_fallback, code, code_fallback] = &self.fonts;
        tx.set_font_families(
            font_stack(&[ui, ui_fallback], UI_FONTS),
            font_stack(
                &[code, code_fallback],
                &format!("ui-monospace, {MONO_FALLBACK}"),
            ),
        );
    }
    pub fn terminal_font(&self) -> TextStyle {
        let family = self.terminal_family.get_or_init(|| {
            let [primary, fallback] = &self.terminal_fonts;
            if primary.is_empty() && fallback.is_empty() {
                return Family::Mono;
            }
            let [.., code, code_fallback] = &self.fonts;
            let primary = if primary.is_empty() { code } else { primary };
            let fallback = if fallback.is_empty() {
                code_fallback
            } else {
                fallback
            };
            // Keep ASCII on a fixed grid even if only the CJK fallback is set.
            let stack = format!(
                "{}, {}",
                font_stack(&[primary], "ui-monospace"),
                font_stack(&[fallback], MONO_FALLBACK),
            );
            Family::try_intern(&stack).unwrap_or_else(|| {
                tracing::warn!(
                    stage = "terminal_font",
                    "字体名称缓存已满，终端改用代码字体"
                );
                Family::Mono
            })
        });
        TextStyle::new(self.terminal_size.unwrap_or(self.code_size), 400.)
            .family(*family)
            .features("'liga' 0, 'calt' 0")
    }
}

fn font_stack(names: &[&str], default: &str) -> String {
    let mut stack = String::new();
    for name in names.iter().filter(|name| !name.is_empty()) {
        stack.push('"');
        stack.push_str(&name.replace('\\', "\\\\").replace('"', "\\\""));
        stack.push_str("\", ");
    }
    stack.push_str(default);
    stack
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_font_overrides_inherit_unset_fields_and_survive_reload() {
        let mut prefs: Preferences =
            serde_json::from_str(r#"{"fonts":["","","Consolas","SimSun"],"code_size":15.0}"#)
                .unwrap();
        assert_eq!(prefs.terminal_font().family, Family::Mono);
        assert_eq!(prefs.terminal_font().size, 15.);

        let mut tx = Tx::default();
        prefs.terminal_fonts[0] = "Cascadia Mono".into();
        prefs.apply(&mut tx);
        let custom = prefs.terminal_font().family;
        assert_ne!(custom, Family::Mono);
        prefs.fonts[2] = "Fira Code".into();
        prefs.apply(&mut tx);
        assert_eq!(prefs.terminal_font().family, custom);
        prefs.fonts[3] = "Microsoft YaHei UI".into();
        prefs.apply(&mut tx);
        assert_ne!(prefs.terminal_font().family, custom);

        prefs.terminal_size = Some(19.5);
        let saved = serde_json::to_vec(&prefs).unwrap();
        let restored: Preferences = serde_json::from_slice(&saved).unwrap();
        assert_eq!(restored.terminal_font(), prefs.terminal_font());
        assert_eq!(restored.terminal_font().size, 19.5);
        assert_eq!(restored.code_size, 15.);
    }

    #[test]
    fn old_theme_preference_does_not_discard_user_settings() {
        let prefs: Preferences =
            serde_json::from_str(r#"{"color_scheme":1,"font_size":19.0,"compact":true}"#).unwrap();
        assert_eq!(prefs.theme, ThemeMode::Dark);
        assert_eq!(prefs.font_size, 19.);
        assert!(prefs.compact);
        assert!(
            serde_json::to_value(prefs)
                .unwrap()
                .get("color_scheme")
                .is_none()
        );
    }

    #[test]
    fn sidebar_sort_and_codex_path_round_trip_with_defaults() {
        let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.sidebar_sort, crate::sidebar::Sort::Position);
        assert_eq!(prefs.codex, "codex");

        prefs.sidebar_sort = crate::sidebar::Sort::Recent;
        prefs.set_codex_path("  C:\\tools\\codex.exe  ");
        assert_eq!(prefs.codex, "C:\\tools\\codex.exe");
        assert_eq!(prefs.codex_input.text, "C:\\tools\\codex.exe");

        let saved = serde_json::to_vec(&prefs).unwrap();
        let restored: Preferences = serde_json::from_slice(&saved).unwrap();
        assert_eq!(restored.sidebar_sort, crate::sidebar::Sort::Recent);
        assert_eq!(restored.codex, "C:\\tools\\codex.exe");

        prefs.set_codex_path("   ");
        assert_eq!(prefs.codex, "codex");
        assert_eq!(prefs.codex_input.text, "codex");
    }
}
