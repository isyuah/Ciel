use super::*;
use serde_json::{Value, json};
use std::{fs, path::Path};

fn capture(dir: &Path, work: impl FnOnce()) -> Shared {
    let history = Shared::default();
    let (layer, guard) = journal(Ok(dir.to_owned()), history.clone()).unwrap();
    tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), work);
    drop(guard);
    history
}

fn read(dir: &Path) -> Vec<Value> {
    fs::read_to_string(dir.join("ciel.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn traces_a_failed_title_request_without_recording_rpc_contents() {
    let folder = tempfile::tempdir().unwrap();
    capture(folder.path(), || {
        let (mut state, requests) = crate::test_support::connected();
        state.request(
            crate::rpc::Request::AutoTitle(crate::auto_title::Request::Start(1)),
            json!({"input":"private-input"}),
        );
        let request = requests.try_recv().unwrap();
        state
            .receive(json!({
                "id": request["id"],
                "error": {"code":-32602, "message":"invalid model", "data":"private-detail"}
            }))
            .unwrap();
        state
            .rpc
            .diagnostics
            .push_test("ERROR Authorization: private-header");
        tracing::info!(target: "ciel", count = 2_u64, active = true, prompt = "private-prompt", "应用事件");
        tracing::error!(target: "unrelated", "private-dependency");
    });
    let events = read(folder.path());
    let rpc = events
        .iter()
        .find(|e| e["fields"]["elapsed_ms"].is_number())
        .unwrap();
    assert_eq!(rpc["fields"]["method"], "thread/start");
    assert_eq!(rpc["fields"]["origin"], "auto_title");
    assert_eq!(rpc["fields"]["request_id"], 1);
    let failure = events
        .iter()
        .find(|e| e["module"] == "auto_title::generation")
        .unwrap();
    assert!(failure["fields"]["error"].is_null());
    assert_eq!(failure["fields"]["code"], -32602);
    let stderr = events
        .iter()
        .find(|e| e["module"] == "codex::stderr")
        .unwrap();
    assert_eq!(stderr["level"], "ERROR");
    assert_eq!(stderr["message"], REDACTED);
    let app = events.last().unwrap();
    assert_eq!(app["fields"]["count"], 2);
    assert_eq!(app["fields"]["active"], true);
    assert_eq!(app["fields"]["prompt"], REDACTED);
    assert!(!serde_json::to_string(&events).unwrap().contains("private-"));
}

#[test]
fn saturated_journal_counts_drops_and_accepts_new_events_after_drain() {
    let history = Shared::default();
    let (sender, receiver) = mpsc::sync_channel(1);
    let layer = Journal {
        sender,
        history: history.clone(),
    };
    tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
        tracing::info!("first");
        tracing::info!("overflow");
        assert_eq!(receiver.try_recv().unwrap().unwrap().message, "first");
        tracing::info!("recovered");
        assert_eq!(receiver.try_recv().unwrap().unwrap().message, "recovered");
    });
    assert_eq!(history.lock().unwrap().dropped, 1);
}

#[test]
fn rotation_restart_and_interrupted_writes_preserve_complete_records() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ciel.jsonl");
    capture(dir.path(), || tracing::info!("first"));
    let mut content = fs::read(&path).unwrap();
    content.extend_from_slice(b"{\"truncated\":");
    fs::write(&path, content).unwrap();
    let history = capture(dir.path(), || tracing::warn!("second"));
    assert_eq!(history.lock().unwrap().error, None);
    let entries = read(dir.path());
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1]["message"], "second");
    let previous = fs::read(&path).unwrap();
    let mut full = vec![b' '; 4 * 1024 * 1024 - previous.len() - 1];
    full.push(b'\n');
    full.extend_from_slice(&previous);
    fs::write(&path, full).unwrap();
    capture(dir.path(), || tracing::error!("third"));
    assert_eq!(read(dir.path()).len(), 1);
    let restored = capture(dir.path(), || {});
    let snapshot = restored.lock().unwrap();
    assert_eq!(snapshot.rows.len(), 3);
    assert_eq!(snapshot.rows.front().unwrap().message, "first");
    assert_eq!(snapshot.rows.back().unwrap().message, "third");
}

#[test]
fn storage_failure_keeps_redacted_events_available_in_memory() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let history = capture(file.path(), || {
        tracing::warn!(error = "password field is invalid", "failed")
    });
    let snapshot = history.lock().unwrap();
    assert!(snapshot.error.is_some());
    assert_eq!(snapshot.rows.len(), 1);
    assert_eq!(snapshot.rows[0].fields["error"], "[已隐藏敏感日志]");
}

#[test]
fn restoring_legacy_records_redacts_fields_under_the_current_policy() {
    let dir = tempfile::tempdir().unwrap();
    let legacy = json!({
        "timestamp":"2026-12-31T00:00:00Z",
        "pid":1,
        "level":"INFO",
        "module":"ciel::rpc",
        "message":"legacy message with Authorization header",
        "fields":{"chat":1,"prompt":"legacy prompt","details":{"text":"legacy content"}}
    });
    fs::write(dir.path().join("ciel.jsonl"), format!("{}\n", legacy)).unwrap();
    let history = capture(dir.path(), || {});
    let snapshot = history.lock().unwrap();
    let row = &snapshot.rows[0];
    assert_eq!(row.message, REDACTED);
    assert_eq!(row.fields["prompt"], REDACTED);
    assert_eq!(row.fields["details"], REDACTED);
    assert_eq!(row.fields["chat"], 1);
}

#[test]
fn repeated_outline_errors_report_the_line_without_the_source() {
    let dir = tempfile::tempdir().unwrap();
    capture(dir.path(), || {
        for _ in 0..2 {
            let _ = crate::parts::render(
                "screen\n  col\n    box\n      col\n        private-example 详情",
                600.,
                rune::el(),
            );
        }
    });
    let entries = read(dir.path());
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["fields"]["line"], 5);
    assert_eq!(entries[0]["fields"]["reason"], "unknown part");
    assert_eq!(entries[0]["fields"]["fallback"], false);
    assert!(!entries[0].to_string().contains("private-example"));
}

#[test]
fn diagnostics_copies_only_matching_records_across_threads() {
    // The process-global subscriber and application directory must be private to this test.
    const CHILD: &str = "CIEL_JOURNAL_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let root = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "logging::tests::diagnostics_copies_only_matching_records_across_threads",
                "--nocapture",
            ])
            .env("LOCALAPPDATA", root.path())
            .env("XDG_CONFIG_HOME", root.path())
            .env("HOME", root.path())
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        #[cfg(target_os = "macos")]
        let file = "Library/Logs/Ciel/ciel.jsonl";
        #[cfg(not(target_os = "macos"))]
        let file = "Ciel/logs/ciel.jsonl";
        assert!(root.path().join(file).is_file());
        return;
    }
    let guard = install().unwrap();
    tracing::error!(target: "ciel::rpc", "another subsystem");
    tracing::info!(target: "ciel::auto_title", "started");
    std::thread::spawn(|| tracing::error!(target: "ciel::auto_title", chat = 12, "failed"))
        .join()
        .unwrap();
    drop(guard);
    let mut rt = crate::app().headless_runtime((1100., 1300.), rune::Env::new(true, 1.));
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    rt.state.settings = true;
    rt.state.panel.tab = crate::config::Tab::Diagnostics;
    rt.frame(0.);
    rt.click("journal-errors");
    rt.click("journal-search");
    rt.paste("auto_title");
    rt.frame(0.02);
    rt.click("journal-copy");
    let result: Value = serde_json::from_str(&clip.text().unwrap()).unwrap();
    assert_eq!(result["module"], "auto_title");
    assert_eq!(result["fields"]["chat"], 12);
}
