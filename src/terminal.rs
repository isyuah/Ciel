mod directory;
mod input;
mod render;
mod screen;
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
    pub command: Vec<String>,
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
    pub fn new(start_dir: PathBuf) -> Self {
        Self {
            start_dir,
            command: shell(),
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
    pub fn name(&self) -> &str {
        std::path::Path::new(&self.command[0])
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap()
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

#[cfg(windows)]
fn shell() -> Vec<String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let pwsh = std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("pwsh.exe"))
        .find(|file| file.is_file());
    let program = pwsh.unwrap_or_else(|| {
        std::env::var_os("SystemRoot")
            .map(|root| PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe"))
            .unwrap_or_else(|| PathBuf::from("powershell.exe"))
    });
    vec![
        program.to_string_lossy().into_owned(),
        "-NoLogo".into(),
        "-NoExit".into(),
        "-Command".into(),
        directory::PROMPT.into(),
    ]
}
#[cfg(not(windows))]
fn shell() -> Vec<String> {
    vec![
        std::env::var("SHELL")
            .ok()
            .filter(|path| std::path::Path::new(path).is_file())
            .unwrap_or_else(|| "/bin/sh".into()),
        "-i".into(),
    ]
}
