mod record;
#[cfg(test)]
mod tests;
mod writer;

use crate::wallpaper::Appearance;
pub use record::Entry;
use std::{
    collections::VecDeque,
    io,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex, mpsc},
    thread,
};
use tracing::{Event, Metadata, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

const RECENT_LIMIT: usize = 512;
const QUEUE_LIMIT: usize = 512;
static HISTORY: LazyLock<Shared> = LazyLock::new(Shared::default);
type Shared = Arc<Mutex<History>>;

#[derive(Default)]
struct History {
    rows: VecDeque<Arc<Entry>>,
    error: Option<String>,
    dropped: u64,
    revision: u64,
    wake: Option<rune::Waker>,
}

impl History {
    fn push(&mut self, mut entry: Entry) {
        if self.rows.len() == RECENT_LIMIT {
            self.rows.pop_front();
        }
        self.revision += 1;
        entry.key = self.revision;
        self.rows.push_back(Arc::new(entry));
    }
}

pub struct Snapshot {
    pub entries: Vec<Arc<Entry>>,
    pub error: Option<String>,
    pub dropped: u64,
}

pub fn snapshot(waker: Option<&rune::Waker>) -> Snapshot {
    let mut history = HISTORY.lock().unwrap();
    history.wake = waker.cloned();
    Snapshot {
        entries: history.rows.iter().cloned().collect(),
        error: history.error.clone(),
        dropped: history.dropped,
    }
}

pub fn revision() -> u64 {
    HISTORY.lock().unwrap().revision
}

pub fn directory() -> io::Result<PathBuf> {
    Ok(Appearance::file()?.with_file_name("logs"))
}

pub fn ansi(raw: &str) -> rune_kit::AnsiLog {
    let mut parsed = rune_kit::AnsiLog::new().overwrite_cr(true);
    parsed.push(raw);
    parsed.finish();
    parsed
}

pub fn plain(raw: &str) -> String {
    ansi(raw)
        .lines()
        .map(|line| line.text())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn stderr(raw: &str) -> &str {
    // Read the level before hiding sensitive lines. Check both forms so that ANSI
    // formatting cannot split a marker in the terminal view or in the journal.
    let display = message(raw);
    let plain_text = plain(&raw[..raw.floor_char_boundary(MAX_CHARS * 4)]);
    let level = plain_text
        .split_whitespace()
        .take(2)
        .find(|s| matches!(*s, "ERROR" | "WARN" | "INFO" | "DEBUG" | "TRACE"));
    let line = if display == REDACTED {
        REDACTED
    } else {
        message(&plain_text)
    };
    match level {
        Some("ERROR") => tracing::error!(target: "ciel::codex::stderr", "{line}"),
        Some("INFO") => tracing::info!(target: "ciel::codex::stderr", "{line}"),
        Some("DEBUG" | "TRACE") => tracing::debug!(target: "ciel::codex::stderr", "{line}"),
        _ => tracing::warn!(target: "ciel::codex::stderr", "{line}"),
    }
    if line == REDACTED { REDACTED } else { display }
}

struct Journal {
    sender: mpsc::SyncSender<Option<Entry>>,
    history: Shared,
}

impl<S: Subscriber> Layer<S> for Journal {
    fn enabled(&self, meta: &Metadata<'_>, _: Context<'_, S>) -> bool {
        (meta.target() == "ciel" || meta.target().starts_with("ciel::"))
            && *meta.level() <= tracing::Level::DEBUG
    }

    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let entry = Entry::capture(event);
        if let Err(error) = self.sender.try_send(Some(entry)) {
            let mut history = self.history.lock().unwrap();
            history.dropped += 1;
            if let mpsc::TrySendError::Disconnected(_) = error {
                history.error = Some("日志写入线程已停止".into());
            }
            history.revision += 1;
            let wake = history.wake.take();
            drop(history);
            if let Some(wake) = wake {
                wake();
            }
        }
    }
}

pub struct Guard {
    sender: mpsc::SyncSender<Option<Entry>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        // Only shutdown waits for the writer. All earlier events precede this sentinel.
        let _ = self.sender.send(None);
        if self.worker.take().unwrap().join().is_err() {
            eprintln!("Ciel 日志写入线程异常退出");
        }
    }
}

fn journal(path: io::Result<PathBuf>, history: Shared) -> io::Result<(Journal, Guard)> {
    let (sender, receiver) = mpsc::sync_channel(QUEUE_LIMIT);
    let layer = Journal {
        sender: sender.clone(),
        history: history.clone(),
    };
    let worker = thread::Builder::new()
        .name("ciel-logs".into())
        .spawn(move || writer::run(path, receiver, history))?;
    Ok((
        layer,
        Guard {
            sender,
            worker: Some(worker),
        },
    ))
}

pub fn install() -> Option<Guard> {
    let result = journal(directory(), HISTORY.clone()).and_then(|(layer, guard)| {
        tracing::subscriber::set_global_default(tracing_subscriber::registry().with(layer))
            .map_err(io::Error::other)?;
        Ok(guard)
    });
    match result {
        Ok(guard) => Some(guard),
        Err(error) => {
            HISTORY.lock().unwrap().error = Some(message(&error.to_string()).into());
            None
        }
    }
}

const MAX_CHARS: usize = 4096;
const REDACTED: &str = "[已隐藏敏感日志]";
const SENSITIVE: &[&str] = &[
    "api_key",
    "api-key",
    "api key",
    "apikey",
    "sk-",
    "authorization",
    "bearer ",
    "bearer\t",
    "token=",
    "token =",
    "token:",
    "token\"",
    r#"token\""#,
    "token'",
    "password",
    "secret",
    "private key",
    "private_key",
    "cookie",
    "session_token",
    "id_token",
    "access_token",
    "refresh_token",
    "?code=",
    "&code=",
    "?key=",
    "&key=",
    "?sig=",
    "&sig=",
    "data:image/",
    "data:audio/",
    "input_text",
    "input_image",
    "\"input\"",
    "\"prompt\"",
    "\"params\"",
    "\"messages\"",
    "user_message",
    "developerinstructions",
    "baseinstructions",
    "requestuserinput",
    "answers",
];

// Scan the whole message before truncating, without copying a large panic payload.
pub fn message(text: &str) -> &str {
    let mut rest = text;
    loop {
        let end = rest.floor_char_boundary(16 * 1024);
        let lower = rest[..end].to_ascii_lowercase();
        if SENSITIVE.iter().any(|marker| lower.contains(marker)) {
            return REDACTED;
        }
        if end == rest.len() {
            break;
        }
        // A marker can straddle two chunks.
        let overlap = SENSITIVE.iter().map(|s| s.len()).max().unwrap_or_default();
        rest = &rest[rest.floor_char_boundary(end - overlap)..];
    }
    let end = text
        .char_indices()
        .nth(MAX_CHARS)
        .map_or(text.len(), |(i, _)| i);
    &text[..end]
}
