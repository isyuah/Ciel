use crate::wallpaper::Appearance;
use chrono::Local;
use std::{
    backtrace::Backtrace,
    fmt::Write as _,
    fs::{self, OpenOptions},
    io::{self, Write as _},
    panic::{self, PanicHookInfo},
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
static WRITE_LOCK: Mutex<()> = Mutex::new(());

pub fn log_path() -> io::Result<PathBuf> {
    Ok(Appearance::file()?.with_file_name("crash.log"))
}

pub fn install() {
    let prev = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let backtrace = Backtrace::force_capture();
        if let Ok(path) = log_path() {
            let report = format_report(info, &backtrace);
            let _ = append_report(&path, &report);
        }
        prev(info);
    }));
}

fn payload_message<'a>(info: &'a PanicHookInfo<'_>) -> &'a str {
    let payload = info.payload();
    if let Some(s) = payload.downcast_ref::<&str>() {
        s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.as_str()
    } else {
        "<non-string panic payload>"
    }
}

fn format_report(info: &PanicHookInfo<'_>, backtrace: &Backtrace) -> String {
    let now = Local::now().format("%Y-%m-%d %H:%M:%S%.3f %:z");
    let current = thread::current();
    let thread_name = current.name().unwrap_or("<unnamed>");
    let location = info.location().map_or_else(
        || "<unknown>".to_owned(),
        |loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()),
    );
    let message = payload_message(info);
    let mut out = String::new();
    let _ = writeln!(out, "=== Ciel panic @ {now} ===");
    let _ = writeln!(
        out,
        "version: {}  pid: {}  thread: {thread_name} ({:?})",
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        current.id()
    );
    let _ = writeln!(out, "location: {location}");
    let _ = writeln!(out, "message: {message}");
    let _ = writeln!(out, "backtrace:\n{backtrace}");
    out
}

fn append_report(path: &Path, report: &str) -> io::Result<()> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::metadata(path).is_ok_and(|meta| meta.len() >= MAX_LOG_BYTES) {
        let prev = path.with_file_name("crash.prev.log");
        let _ = fs::remove_file(&prev);
        let _ = fs::rename(path, &prev);
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(report.as_bytes())?;
    file.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_report_creates_and_rotates_log_files() {
        let dir = std::env::temp_dir().join(format!("ciel-crash-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("crash.log");
        let prev = dir.join("crash.prev.log");

        append_report(&path, "first panic\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "first panic\n");
        assert!(!prev.exists());

        let oversized = "x".repeat(MAX_LOG_BYTES as usize);
        fs::write(&path, &oversized).unwrap();
        append_report(&path, "second panic\n").unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "second panic\n");
        assert_eq!(fs::metadata(&prev).unwrap().len(), MAX_LOG_BYTES);

        let _ = fs::remove_dir_all(&dir);
    }
}
