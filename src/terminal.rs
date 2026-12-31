mod directory;
mod find;
mod input;
mod render;
mod screen;
mod shell;
pub use shell::{Profile, Shell, profiles};
mod view;

use crate::{State, workbench};
pub use input::{ime, key};
use rune::Tx;
pub use screen::{Screen, Size};
use std::path::PathBuf;
pub use view::view;

pub const FOCUS: &str = "terminal-screen";

pub enum Status {
    New,
    Starting,
    Running,
    Closing(crate::ChatId),
    Reaping {
        retry_at: Option<std::time::Instant>,
        delay: std::time::Duration,
    },
    Finished(String),
}

pub struct Terminal {
    pub start_dir: PathBuf,
    pub profile: &'static Profile,
    pub title: Option<String>,
    pub status: Status,
    pub screen: Screen,
    pub sent_size: Size,
    pub resizing: bool,
    pub writing: bool,
    pub pending: String,
    focused: bool,
    preedit: String,
    wheel: f32,
}

impl Terminal {
    pub fn new(start_dir: PathBuf, profile: &'static Profile) -> Self {
        Self {
            start_dir,
            profile,
            title: None,
            status: Status::New,
            screen: Screen::new(),
            sent_size: Size::default(),
            resizing: false,
            writing: false,
            pending: String::new(),
            focused: false,
            preedit: String::new(),
            wheel: 0.,
        }
    }
    pub fn cwd(&self) -> &std::path::Path {
        self.screen.directory().unwrap_or(&self.start_dir)
    }
    pub fn caption(&self, id: u64) -> String {
        self.title
            .clone()
            .unwrap_or_else(|| format!("{} {id}", self.profile.name))
    }
    pub fn finish(&mut self, message: String) {
        self.pending = String::new();
        self.preedit.clear();
        self.writing = false;
        self.resizing = false;
        self.status = Status::Finished(message);
    }
    pub fn disconnect(&mut self) {
        if matches!(self.status, Status::Finished(_)) {
            return;
        }
        self.finish("Codex 连接已断开".into());
    }
}
