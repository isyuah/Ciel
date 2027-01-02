use super::*;
use std::{env, process::Command};

fn temp_dir(case: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = env::temp_dir().join(format!("ciel-crash-{case}-{}-{nonce}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn rotates_before_crossing_the_limit_and_replaces_the_previous_log() {
    let dir = temp_dir("rotate");
    let path = dir.join("Ciel").join("crash.log");
    let prev = path.with_file_name("crash.prev.log");
    append_report(&path, format_args!("first\n")).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "first\n");
    assert!(!prev.exists());

    fs::write(&prev, "older\n").unwrap();
    let almost_full = "x".repeat(MAX_LOG_BYTES as usize - 3);
    fs::write(&path, &almost_full).unwrap();
    append_report(&path, format_args!("好\n")).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "好\n");
    assert_eq!(fs::read_to_string(&prev).unwrap(), almost_full);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn oversized_report_stays_valid_utf8_and_leaves_room_for_the_next_panic() {
    let dir = temp_dir("size");
    let path = dir.join("crash.log");
    let huge = "界".repeat(MAX_LOG_BYTES as usize / 3 + 1);
    append_report(&path, format_args!("trace\n{huge}")).unwrap();
    let report = fs::read_to_string(&path).unwrap();
    assert!(report.len() <= MAX_REPORT_BYTES);
    assert!(report.starts_with("trace\n界"));
    assert!(report.ends_with(TRUNCATED));
    append_report(&path, format_args!("next\n")).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), report + "next\n");
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(windows)]
#[test]
fn failed_rotation_preserves_both_logs() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = temp_dir("locked");
    let path = dir.join("crash.log");
    let prev = dir.join("crash.prev.log");
    let full = "x".repeat(MAX_LOG_BYTES as usize);
    fs::write(&path, &full).unwrap();
    fs::write(&prev, "older\n").unwrap();
    let lock = OpenOptions::new()
        .read(true)
        .share_mode(3) // FILE_SHARE_READ | FILE_SHARE_WRITE, deny rename
        .open(&path)
        .unwrap();
    assert!(append_report(&path, format_args!("new\n")).is_err());
    assert_eq!(fs::read_to_string(&prev).unwrap(), "older\n");
    assert_eq!(fs::read_to_string(&path).unwrap(), full);
    drop(lock);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn panic_hook_writes_a_redacted_report_and_chains_on_io_failure() {
    const CHILD: &str = "CIEL_CRASH_TEST_CHILD";
    const PREVIOUS_HOOK: i32 = 42;
    if let Ok(case) = env::var(CHILD) {
        // One panic per process, independent of the target's unwinding support.
        panic::set_hook(Box::new(|_| std::process::exit(PREVIOUS_HOOK)));
        install();
        if case == "worker" {
            thread::Builder::new()
                .name("report-test".into())
                .spawn(|| {
                    register_thread();
                    panic!("{}", "界".repeat(4097));
                })
                .unwrap()
                .join()
                .unwrap();
        } else {
            panic!("request failed\n{{\"accessToken\":\"synthetic-marker\"}}");
        }
        return;
    }

    let run = |root: &Path, case: &str| {
        let output = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "crash::tests::panic_hook_writes_a_redacted_report_and_chains_on_io_failure",
                "--nocapture",
            ])
            .env(CHILD, case)
            .env("LOCALAPPDATA", root)
            .env("XDG_CONFIG_HOME", root)
            .env("HOME", root)
            .env("RUST_BACKTRACE", "0")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(PREVIOUS_HOOK), "{output:?}");
    };
    let dir = temp_dir("hook");
    run(&dir, "worker");
    run(&dir, "sensitive");
    #[cfg(target_os = "macos")]
    let path = dir.join("Library/Logs/Ciel/crash.log");
    #[cfg(not(target_os = "macos"))]
    let path = dir.join("Ciel/crash.log");
    let report = fs::read_to_string(&path).unwrap();
    assert!(report.contains(" UTC ==="));
    assert!(report.contains(concat!("version: ", env!("CARGO_PKG_VERSION"))));
    assert!(report.contains(concat!("revision: ", env!("CIEL_GIT_REVISION"))));
    assert!(report.contains("thread: report-test ("));
    assert!(report.contains(concat!("location: ", file!(), ":")));
    assert!(report.contains(&format!("message: {}\n", "界".repeat(4096))));
    assert!(report.contains("message: [已隐藏敏感日志]"));
    assert!(!report.contains("synthetic-marker"));
    let (_, trace) = report.split_once("backtrace:\n").unwrap();
    assert!(trace.contains("0x"));

    // A regular file in place of the config directory forces create_dir_all to fail.
    run(&path, "invalid-path");
    assert_eq!(fs::read_to_string(&path).unwrap(), report);
    fs::remove_dir_all(dir).unwrap();
}
