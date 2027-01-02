use crate::logging;
use chrono::DateTime;
use std::{
    backtrace::Backtrace,
    cell::OnceCell,
    fmt::{self, Write as _},
    fs::{self, OpenOptions},
    io::{self, Write as _},
    panic::{self, PanicHookInfo},
    path::{Path, PathBuf},
    sync::Mutex,
    thread::{self, Thread},
    time::{SystemTime, UNIX_EPOCH},
};
#[cfg(windows)]
use windows_threading::thread_id;

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
const MAX_REPORT_BYTES: usize = 256 * 1024;
const TRUNCATED: &str = "\n[report truncated]\n";
static WRITE_LOCK: Mutex<()> = Mutex::new(());

pub fn log_path() -> io::Result<PathBuf> {
    #[cfg(target_os = "macos")]
    let dir = crate::paths::logs()?;
    #[cfg(not(target_os = "macos"))]
    let dir = crate::paths::data()?;
    Ok(dir.join("crash.log"))
}

// Cache named threads at startup. Asking for thread::current() in the hook can
// panic during TLS teardown, while try_with can report that the cache is gone.
thread_local! {
    static NAMED_THREAD: OnceCell<Thread> = const { OnceCell::new() };
}

pub fn register_thread() {
    NAMED_THREAD.with(|slot| {
        slot.get_or_init(thread::current);
    });
}

#[cfg(not(windows))]
fn thread_id() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(1);
    thread_local! { static ID: u32 = NEXT.fetch_add(1, Ordering::Relaxed); }
    ID.try_with(|id| *id).unwrap_or(0)
}

fn timestamp() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|time| DateTime::from_timestamp(time.as_secs() as i64, time.subsec_nanos()))
        .map(|time| time.format("%Y-%m-%d %H:%M:%S%.3f UTC").to_string())
        .unwrap_or_else(|| "<unknown time>".into())
}

pub fn install() {
    register_thread();
    let path = log_path();
    let prev = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if let Ok(path) = &path
            && let Err(error) = write_report(path, info)
        {
            let _ = writeln!(io::stderr(), "Ciel crash.log: {error}");
        }
        // Keep the synchronous crash report independent of the asynchronous journal.
        if let Some(location) = info.location() {
            tracing::error!(%location, thread_id = thread_id(), "发生 panic，详见 crash.log");
        }
        prev(info);
    }));
}

fn write_report(path: &Path, info: &PanicHookInfo<'_>) -> io::Result<()> {
    let thread = NAMED_THREAD
        .try_with(|slot| slot.get().cloned())
        .ok()
        .flatten();
    let name = thread
        .as_ref()
        .and_then(Thread::name)
        .unwrap_or("<unnamed>");
    let location = info
        .location()
        .map_or_else(|| "<unknown>".into(), |loc| loc.to_string());
    let message = info
        .payload_as_str()
        .map_or("<non-string panic payload>", logging::message);
    append_report(
        path,
        format_args!(
            "=== Ciel panic @ {} ===\n\
             version: {}  revision: {}  pid: {}  thread: {name} ({})\n\
             location: {location}\nmessage: {message}\nbacktrace:\n{:#}\n",
            timestamp(),
            env!("CARGO_PKG_VERSION"),
            env!("CIEL_GIT_REVISION"),
            std::process::id(),
            thread_id(),
            Backtrace::force_capture(),
        ),
    )
}

struct Report(String);

impl fmt::Write for Report {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let remaining = MAX_REPORT_BYTES - TRUNCATED.len() - self.0.len();
        if text.len() > remaining {
            self.0
                .push_str(&text[..text.floor_char_boundary(remaining)]);
            return Err(fmt::Error);
        }
        self.0.push_str(text);
        Ok(())
    }
}

fn append_report(path: &Path, args: fmt::Arguments<'_>) -> io::Result<()> {
    // Resolve symbols before taking the file lock and bound the formatted output.
    let mut report = Report(String::new());
    if report.write_fmt(args).is_err() {
        report.0.push_str(TRUNCATED);
    }
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let open = || OpenOptions::new().create(true).append(true).open(path);
    let mut file = open()?;
    if file.metadata()?.len() > MAX_LOG_BYTES - report.0.len() as u64 {
        drop(file);
        fs::rename(path, path.with_file_name("crash.prev.log"))?;
        file = open()?;
    }
    file.write_all(report.0.as_bytes())?;
    file.flush()
}

#[cfg(test)]
mod tests;
