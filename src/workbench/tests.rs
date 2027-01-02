use super::*;
use crate::{
    terminal::{FOCUS, Screen, Size},
    test_support,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{Env, Ime, Key};
use serde_json::json;

fn output(id: u64, text: &str) -> Value {
    json!({"method":"process/outputDelta","params":{"processHandle":format!("ciel-{id}"),"deltaBase64":STANDARD.encode(text)}})
}

#[test]
fn output_find_routes_by_focus_and_scrolls_to_decoded_command_hits() {
    let mut rt = crate::app().headless_runtime((1120., 780.), Env::new(true, 1.));
    let _requests = test_support::connect(&mut rt.state);
    let chat = rt.state.sessions.active;
    let text = format!(
        "{}前\x1b[32m目标\x1b[0m\n{}后目标\n{}",
        "prefix\n".repeat(65),
        "middle\n".repeat(100),
        "last\n".repeat(60)
    );
    rt.state.sessions[chat].history.event("item/completed",&json!({"turnId":"turn","item":{"type":"commandExecution","id":"cmd","command":"cargo check","aggregatedOutput":text,"status":"completed"}}),false);
    rt.frame(0.);
    rt.update(new_terminal);
    rt.frame(0.02);
    rt.settle_all();
    rt.state
        .workbench
        .terminal(1)
        .unwrap()
        .screen
        .feed(text.as_bytes());
    rt.key(Key::Command('f').into());
    rt.frame(0.02);
    rt.paste("目标");
    rt.frame(0.02);
    let screen = &rt.state.workbench.terminals[&1].screen;
    assert_eq!(screen.find.as_ref().unwrap().query.count, 2);
    assert!(screen.scrolled());
    rt.key(Key::Escape.into());
    rt.frame(0.02);
    assert!(rt.state.workbench.terminals[&1].screen.find.is_none());
    rt.update(show_commands);
    rt.frame(0.02);
    rt.settle_all();
    rt.click("show-command-turn/cmd");
    rt.frame(0.02);
    rt.settle_all();
    rt.key(Key::Command('f').into());
    rt.frame(0.02);
    rt.paste("目标");
    for step in 0..2 {
        if step == 1 {
            rt.key(Key::Enter.into());
        }
        rt.frame(0.02);
        rt.settle_all();
        let query = &rt.state.workbench.panels[&chat]
            .jobs
            .find
            .as_ref()
            .unwrap()
            .query;
        assert_eq!((query.pos, query.count), (step, 2));
        assert_command_hit_visible(&rt);
    }
}

fn assert_command_hit_visible(rt: &rune::Runtime<State>) {
    let view = rt.presented("agent-output").unwrap().0;
    let hit = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("command-hit"))
        .expect("mounted command hit")
        .rect;
    assert!(
        hit[1] >= view[1] + 70. && hit[1] + hit[3] <= view[1] + view[3],
        "{hit:?} {view:?}"
    );
}

#[test]
fn command_records_find_decoded_output_and_follow_live_status() {
    fn wait_for(rt: &mut rune::Runtime<State>, key: &str) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
        loop {
            rt.update_if(poll);
            rt.frame(0.02);
            if rt.find(key).is_some() {
                rt.settle_all();
                return;
            }
            assert!(std::time::Instant::now() < until, "missing {key}");
            std::thread::yield_now();
        }
    }
    let mut rt = crate::app().headless_runtime((1120., 780.), Env::new(true, 1.));
    let _requests = test_support::connect(&mut rt.state);
    let chat = rt.state.sessions.active;
    let history = &mut rt.state.sessions[chat].history;
    let body = format!(
        "{}E\x1b[31mrror\x1b[0m: 缺少参数\n{}",
        "ok\n".repeat(90),
        "tail\n".repeat(70)
    );
    history.event(
        "item/completed",
        &json!({"turnId":"t", "item":{
            "type":"commandExecution", "id":"failed", "command":"cargo check",
            "aggregatedOutput":body, "exitCode":1, "status":"completed"
        }}),
        false,
    );
    // The matching output predates the first batch of command records.
    for i in 0..256 {
        history.event("item/completed", &json!({"turnId":"t", "item":{
            "type":"commandExecution", "id":format!("other-{i}"), "command":"pwd", "status":"completed"
        }}), false);
    }
    history.event(
        "item/completed",
        &json!({"turnId":"t", "item":{
            "type":"commandExecution", "id":"ok", "command":"rg Error", "status":"completed"
        }}),
        false,
    );
    history.event(
        "item/started",
        &json!({"turnId":"t", "item":{
            "type":"commandExecution", "id":"live", "command":"cargo test", "status":"inProgress"
        }}),
        false,
    );
    rt.frame(0.);
    rt.update(show_commands);
    rt.frame(0.02);
    rt.settle_all();
    rt.key(Key::Command('f').into());
    rt.frame(0.02);
    assert_eq!(rt.presented_focus_key(), Some("command-search"));
    rt.paste("error");
    wait_for(&mut rt, "output-excerpt");
    assert!(rt.find("show-command-t/ok").is_some());
    assert!(rt.find("show-command-t/live").is_none());
    rt.click("commands-failed");
    rt.frame(0.02);
    rt.settle_all();
    assert!(rt.find("show-command-t/ok").is_none());
    rt.click("show-command-t/failed");
    rt.frame(0.02);
    rt.settle_all();
    assert_eq!(rt.presented_focus_key(), Some("output-find"));
    assert_command_hit_visible(&rt);
    rt.click("back-to-commands");
    rt.frame(0.02);
    rt.settle_all();
    assert!(rt.find("output-excerpt").is_some());
    assert!(rt.find("show-command-t/ok").is_none());
    rt.click("commands-running");
    rt.frame(0.02);
    rt.settle_all();
    assert!(rt.find("show-command-t/live").is_none());
    rt.update(|s, _| {
        s.sessions[chat].history.event(
            "item/commandExecution/outputDelta",
            &json!({"turnId":"t","itemId":"live","delta":"new ERROR"}),
            false,
        );
    });
    wait_for(&mut rt, "show-command-t/live");
    rt.update(|s, _| {
        s.sessions[chat].history.event(
            "item/completed",
            &json!({"turnId":"t", "item":{
                "type":"commandExecution", "id":"live", "command":"cargo test", "status":"completed"
            }}),
            false,
        );
    });
    rt.frame(0.02);
    rt.settle_all();
    assert!(rt.find("show-command-t/live").is_none());
    rt.click("commands-success");
    wait_for(&mut rt, "show-command-t/live");
    assert!(rt.find("show-command-t/ok").is_some());
    assert!(rt.find("show-command-t/failed").is_none());
    rt.key(Key::Command('f').into());
    rt.frame(0.02);
    rt.key(Key::Escape.into());
    rt.frame(0.02);
    rt.settle_all();
    assert!(rt.find("show-command-t/other-255").is_some());
}

#[test]
fn rerun_preserves_the_original_command_and_directory_until_spawn_completes() {
    let mut rt = crate::app().headless_runtime((1120., 780.), Env::new(true, 1.));
    let requests = test_support::connect(&mut rt.state);
    let dir = tempfile::tempdir().unwrap();
    let command = "运行  demo --flag ";
    let chat = rt.state.sessions.active;
    let history = &mut rt.state.sessions[chat].history;
    history.event(
        "item/started",
        &json!({"turnId":"t","item":{
            "type":"commandExecution","id":"cmd","command":command,"cwd":dir.path()
        }}),
        false,
    );
    history.event(
        "item/completed",
        &json!({"turnId":"t","item":{
            "type":"commandExecution","id":"cmd","status":"completed","exitCode":0
        }}),
        false,
    );
    rt.update(show_commands);
    rt.frame(0.);
    rt.settle_all();
    rt.click("rerun-t/cmd");
    rt.frame(0.);
    rt.settle_all();
    let spawn = requests
        .try_iter()
        .find(|r| r["method"] == "process/spawn")
        .unwrap();
    assert_eq!(spawn["params"]["cwd"], json!(dir.path()));
    rt.state
        .receive(json!({"id":spawn["id"],"result":{}}))
        .unwrap();
    let input = requests
        .try_iter()
        .find(|r| r["method"] == "process/writeStdin")
        .unwrap();
    assert_eq!(
        input["params"]["processHandle"],
        spawn["params"]["processHandle"]
    );
    assert_eq!(
        input["params"]["deltaBase64"],
        STANDARD.encode(format!("{command}\r"))
    );
}

#[test]
fn command_card_opens_workspace_and_quotes_only_selected_lines() {
    let mut rt = crate::app().headless_runtime((1120., 780.), Env::new(true, 1.));
    let _requests = test_support::connect(&mut rt.state);
    let chat = rt.state.sessions.active;
    let history = &mut rt.state.sessions[chat].history;
    history.event(
        "item/completed",
        &json!({"turnId":"t", "item":{
            "type":"commandExecution", "id":"cmd", "command":"cargo check", "status":"completed",
            "aggregatedOutput":"skip \x1b[32mfirst\x1b[0m\nsecond skip\nlast"
        }}),
        false,
    );
    history.expand(0);
    rt.frame(0.);
    rt.settle_all();
    rt.click("open-command-t/cmd");
    rt.frame(0.02);
    rt.settle_all();
    assert!(rt.find("agent-output").is_some());
    let output_line = |line: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.path.contains("command-log") && e.text.as_deref() == Some(line))
            .expect("visible output line")
            .path
    };
    let first = output_line("skip first");
    let second = output_line("second skip");
    rt.update(|_, tx| tx.select_text_span(first, 5, second, 6));
    rt.frame(0.02);
    rt.settle_all();
    rt.update(|_, tx| assert_eq!(tx.text_selection().unwrap().text(), "first\nsecond"));
    rt.click("quote-command");
    rt.frame(0.02);
    assert_eq!(
        crate::references::input(&rt.state.current().input.draft.text, &[]).0,
        "first\nsecond"
    );
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
}

#[test]
fn palette_switches_workspace_tabs_and_global_shortcuts_win_over_embedded_input() {
    let mut rt = crate::app().headless_runtime((1320., 880.), Env::new(true, 1.));
    let _requests = test_support::connect(&mut rt.state);
    rt.state.prefs.browser.enabled = true;
    let chat = rt.state.sessions.active;
    let shortcut = |c| rune::KeyEvent {
        key: Key::Command(c),
        mods: rune::Mods::CTRL | rune::Mods::SHIFT,
    };
    rt.frame(0.);
    rt.update(new_terminal);
    rt.frame(0.02);
    let first = rt.state.workbench.active(chat).unwrap();
    rt.state.workbench.terminal(first).unwrap().title = Some("构建窗口".into());
    let profile = crate::terminal::profiles().last().unwrap();
    for command in [
        format!("新建 {} 终端", profile.name),
        "构建窗口".into(),
        "查找终端输出".into(),
    ] {
        rt.key(shortcut('p'));
        rt.frame(0.02);
        assert_eq!(rt.presented_focus_key(), Some("palette-query"));
        rt.paste(&command);
        rt.frame(0.02);
        rt.key(Key::Enter.into());
        rt.frame(0.02);
        if command.starts_with("新建") {
            let active = rt.state.workbench.active(chat).unwrap();
            assert_ne!(active, first);
            assert_eq!(
                rt.state.workbench.terminals[&active].profile.shell,
                profile.shell
            );
        }
    }
    assert_eq!(rt.state.workbench.active(chat), Some(first));
    assert_eq!(rt.presented_focus_key(), Some("output-find"));
    rt.key(shortcut('f'));
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(crate::Menu::GlobalSearch));
    rt.key(Key::Escape.into());
    rt.frame(0.02);

    let path = std::env::current_dir().unwrap().join("Cargo.toml");
    rt.update(|s, tx| reader::open(s, path.clone(), None, tx));
    let file = reader::active(&rt.state).unwrap();
    rt.update(|s, tx| reader::close(s, file, tx));
    rt.update(browser::new_tab);
    rt.frame(0.02);
    assert_eq!(rt.presented_focus_key(), Some("web-address"));
    rt.key(shortcut('t'));
    rt.frame(0.02);
    assert_eq!(rt.state.workbench.browser.tabs.len(), 1);
    let reopened = reader::active(&rt.state).unwrap();
    assert_eq!(rt.state.workbench.reader.path(reopened), path);
}

#[test]
fn selected_shell_and_renamed_tab_survive_workspace_restore() {
    let mut rt = crate::app().headless_runtime((1080., 720.), Env::new(true, 1.));
    let _requests = test_support::connect(&mut rt.state);
    rt.frame(0.);
    rt.update(new_terminal);
    rt.frame(0.02);
    rt.settle_all();
    rt.click("terminal-profiles");
    rt.frame(0.02);
    rt.settle_all();
    let profile = crate::terminal::profiles().last().unwrap();
    rt.click(&format!("shell-{:?}", profile.shell));
    rt.frame(0.02);
    rt.settle_all();
    let (x, y) = rt.find("terminal-select-2").unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(0.02);
    rt.settle_all();
    rt.click("terminal-rename");
    rt.frame(0.02);
    rt.settle_all();
    rt.key(Key::Command('a').into());
    rt.paste("构建");
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    let chat = rt.state.sessions.active;
    let saved = rt.state.workbench.snapshot(chat).unwrap().unwrap();
    let mut restored = Workbench::default();
    restored.restore(chat, &saved, true).unwrap();
    let term = &restored.terminals[&restored.active(chat).unwrap()];
    assert_eq!(term.title.as_deref(), Some("构建"));
    assert_eq!(term.profile.shell, profile.shell);
}

#[test]
fn screen_handles_split_utf8_cursor_queries_selection_and_alternate_buffer() {
    let mut screen = Screen::new();
    for byte in "\x1b[31m中文\x1b[0m abc".bytes() {
        screen.feed(&[byte]);
    }
    assert_eq!(screen.feed(b"\x1b[6n"), "\x1b[1;9R");
    screen.select(0., 0., Some(1));
    screen.select(3.9, 0., None);
    assert_eq!(screen.output(), "中文");
    screen.start_input();
    screen.feed(b"\x1b[?1049hALT\x1b[?1049l");
    assert_eq!(screen.output(), "中文 abc");
}

#[test]
fn shell_reports_change_the_base_for_relative_file_links() {
    let dir = tempfile::tempdir().unwrap();
    let web = dir.path().join("前 端");
    std::fs::create_dir(&web).unwrap();
    for base in [dir.path(), web.as_path()] {
        std::fs::write(base.join("main.rs"), "fn main() {}").unwrap();
    }
    let mut rt = crate::app().headless_runtime((1080., 720.), Env::new(true, 1.));
    let _rpc = test_support::connect(&mut rt.state);
    rt.state.sessions.current_mut().workspace.project = dir.path().to_owned();
    rt.frame(0.);
    rt.update(new_terminal);
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.08);
    let term = rt.state.workbench.terminal(1).unwrap();
    assert_eq!(term.cwd(), dir.path());
    let url = rune_url::Url::from_file_path(&web).unwrap();
    for byte in format!("\x1b]7;{url}\x1b\\").bytes() {
        term.screen.feed(&[byte]);
    }
    term.screen
        .feed(b"\x1b]7;file://remote.invalid/tmp\x07main.rs:1");
    assert_eq!(term.cwd(), web);
    term.screen.select(0., 0., Some(1));
    term.screen.select(8.9, 0., None);
    assert_eq!(term.screen.selection().as_deref(), Some("main.rs:1"));
    rt.update(|_, _| {});
    rt.frame(0.1);
    assert!(rt.state.workbench.terminals[&1].screen.term_selection());
    assert!(rt.find(FOCUS).is_some());
    rt.click("terminal-open-path");
    let file = reader::active(&rt.state).unwrap();
    assert_eq!(rt.state.workbench.reader.path(file), web.join("main.rs"));
}

#[test]
fn close_during_spawn_kills_only_that_shell_and_ignores_late_events() {
    let (mut s, requests) = test_support::connected();
    let mut tx = Tx::default();
    new_terminal(&mut s, &mut tx);
    resize(&mut s, 1, Size::default());
    let spawn = requests.try_recv().unwrap();
    close(&mut s, 1, &mut tx);
    new_terminal(&mut s, &mut tx);
    s.receive(json!({"id":spawn["id"],"result":{}})).unwrap();
    let kill = requests.try_recv().unwrap();
    assert_eq!(kill["method"], "process/kill");
    assert_eq!(
        kill["params"]["processHandle"],
        spawn["params"]["processHandle"]
    );
    s.receive(json!({"id":kill["id"],"result":{}})).unwrap();
    assert_eq!(s.workbench.panels[&s.sessions.active].term.tabs, [2]);
    assert!(!s.receive(output(1, "late")).unwrap());
    assert_eq!(s.workbench.active(s.sessions.active), Some(2));
    assert!(s.workbench.terminals[&2].screen.output().is_empty());
}

#[test]
fn failed_kill_keeps_the_terminal_available_for_retry() {
    let (mut s, requests) = test_support::connected();
    let mut tx = Tx::default();
    new_terminal(&mut s, &mut tx);
    resize(&mut s, 1, Size::default());
    let spawn = requests.try_recv().unwrap();
    s.receive(json!({"id":spawn["id"],"result":{}})).unwrap();
    close(&mut s, 1, &mut tx);
    let kill = requests.try_recv().unwrap();
    s.receive(json!({"id":kill["id"],"error":{"message":"进程仍在运行"}}))
        .unwrap();
    assert!(matches!(
        s.workbench.terminals[&1].status,
        crate::terminal::Status::Running
    ));
    assert_eq!(s.workbench.active(s.sessions.active), Some(1));
    close(&mut s, 1, &mut tx);
    let retry = requests.try_recv().unwrap();
    assert_eq!(retry["method"], "process/kill");
    assert_eq!(retry["params"], kill["params"]);
    s.receive(json!({"id":retry["id"],"result":{}})).unwrap();
    assert!(!s.workbench.running());
    assert!(!s.workbench.open(s.sessions.active));
}

#[test]
fn discarded_terminals_retry_without_a_panel_and_stop_on_exit_or_ack() {
    for exit_first in [true, false] {
        let (mut s, requests) = test_support::connected();
        let chat = s.sessions.active;
        let mut tx = Tx::default();
        new_terminal(&mut s, &mut tx);
        resize(&mut s, 1, Size::default());
        let spawn = requests.try_recv().unwrap();
        s.receive(json!({"id":spawn["id"],"result":{}})).unwrap();
        discard(&mut s, chat);
        let kill = requests.try_recv().unwrap();
        s.receive(json!({"id":kill["id"],"error":{"message":"busy"}}))
            .unwrap();
        assert!(s.workbench.running());
        assert!(!s.workbench.panels.contains_key(&chat));
        let now = std::time::Instant::now() + std::time::Duration::from_secs(2);
        process::retry_cleanup(&mut s, now, &mut tx);
        let retry = requests.try_recv().unwrap();
        assert_eq!(retry["params"], kill["params"]);
        process::retry_cleanup(&mut s, now, &mut tx);
        assert!(requests.try_recv().is_err());
        if exit_first {
            s.receive(json!({"method":"process/exited","params":retry["params"]}))
                .unwrap();
            s.receive(json!({"id":retry["id"],"error":{"message":"gone"}}))
                .unwrap();
        } else {
            s.receive(json!({"id":retry["id"],"result":{}})).unwrap();
        }
        assert!(!s.workbench.running());
        assert!(!s.notices.has_error());
    }
}

#[test]
fn adoption_preserves_commands_and_routes_pending_closes_to_the_new_chat() {
    let (mut s, requests) = test_support::connected();
    let mut tx = Tx::default();
    let dest = s.sessions.active;
    show_commands(&mut s, &mut tx);
    let old = s.sessions.push(crate::chat::Chat::new(
        std::env::current_dir().unwrap(),
        crate::chat::WorkspaceKind::Project,
    ));
    s.select(old, &mut tx);
    new_terminal(&mut s, &mut tx);
    resize(&mut s, 1, Size::default());
    let spawn = requests
        .try_iter()
        .find(|r| r["method"] == "process/spawn")
        .unwrap();
    s.receive(json!({"id":spawn["id"],"result":{}})).unwrap();
    close(&mut s, 1, &mut tx);
    let kill = requests.try_recv().unwrap();
    s.select(dest, &mut tx);
    s.workbench.adopt(old, dest);
    assert!(s.workbench.panel(dest).unwrap().activity);
    s.receive(json!({"id":kill["id"],"error":{"message":"busy"}}))
        .unwrap();
    assert!(s.workbench.panel(dest).unwrap().activity);
    assert_eq!(s.workbench.panel(dest).unwrap().term.tabs, [1]);
    assert!(!s.workbench.open(old));
}

#[test]
fn terminal_focus_routes_ime_and_control_keys_and_quote_returns_to_prompt() {
    let mut rt = crate::app().headless_runtime((1340., 840.), Env::new(true, 1.));
    let requests = test_support::connect(&mut rt.state);
    rt.frame(0.);
    rt.click("toggle-terminal");
    rt.frame(0.05);
    rt.frame(0.10);
    let spawn = requests
        .try_iter()
        .find(|e| e["method"] == "process/spawn")
        .unwrap();
    assert_eq!(spawn["params"]["tty"], true);
    assert_eq!(
        spawn["params"]["cwd"],
        json!(rt.state.current().workspace.project)
    );
    assert_eq!(rt.presented_focus_key(), Some(FOCUS));
    rt.ime(Ime::Preedit("ni".into(), None, vec![]));
    rt.ime(Ime::Commit("你".into()));
    rt.key(Key::Tab.into());
    rt.key(Key::Command('c').into());
    rt.key(Key::Escape.into());
    rt.frame(0.12);
    rt.state
        .receive(json!({"id":spawn["id"],"result":{}}))
        .unwrap();
    let write = requests
        .try_iter()
        .find(|e| e["method"] == "process/writeStdin")
        .unwrap();
    assert_eq!(
        write["params"]["deltaBase64"],
        STANDARD.encode("你\t\x03\x1b")
    );
    rt.state
        .receive(output(1, "\x1b[32m测试完成\x1b[0m"))
        .unwrap();
    rt.frame(0.15);
    rt.click("terminal-quote");
    rt.frame(0.2);
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
    let edit = &rt.state.current().input.draft.text;
    assert_eq!(edit.pills().count(), 1);
    assert_eq!(crate::references::input(edit, &[]).0, "测试完成");
    rt.key(Key::Command('\u{60}').into());
    rt.frame(0.25);
    assert!(rt.find(FOCUS).is_none());
    assert!(!rt.state.receive(output(1, "!")).unwrap());
    rt.key(Key::Command('\u{60}').into());
    rt.frame(0.3);
    assert_eq!(
        rt.state.workbench.terminals[&1].screen.output(),
        "测试完成!"
    );
    let (x, y) = rt.find("workbench-resize").unwrap();
    let before = rt.state.workbench.terminals[&1].screen.size.rows;
    rt.pointer_down(x, y);
    rt.pointer_move(x, y - 60.);
    rt.pointer_up(x, y - 60.);
    rt.frame(0.32);
    // Rune delivers the new viewport bounds on the frame after layout.
    rt.frame(0.33);
    assert!(rt.state.workbench.terminals[&1].screen.size.rows > before);
    rt.click("workbench-dock");
    rt.frame(0.35);
    assert!(rt.state.prefs.workbench.right);
    assert_eq!(rt.presented_focus_key(), Some(FOCUS));
    assert!(
        requests
            .try_iter()
            .any(|e| e["method"] == "process/resizePty")
    );
    rt.click("workbench-maximize");
    rt.frame(0.4);
    assert!(rt.find("prompt").is_none());
    rt.click("terminal-new");
    rt.frame(0.45);
    assert_eq!(rt.state.workbench.active(rt.state.sessions.active), Some(2));
    rt.click("terminal-close-2");
    rt.frame(0.5);
    assert_eq!(rt.state.workbench.active(rt.state.sessions.active), Some(1));
}

#[test]
fn background_commands_survive_turn_end_and_are_scoped_to_the_original_chat() {
    let mut rt = crate::app().headless_runtime((840., 590.), Env::new(true, 1.));
    let requests = test_support::connect(&mut rt.state);
    let chat = rt.state.sessions.active;
    rt.state.sessions[chat].meta.thread = Some("thread".into());
    rt.state.sessions[chat].history.event("item/completed",&json!({"turnId":"turn","item":{"type":"commandExecution","id":"cmd","command":"cargo check","aggregatedOutput":"\x1b[32mOK\x1b[0m","status":"completed"}}),false);
    rt.frame(0.);
    rt.update(show_commands);
    rt.frame(0.1);
    let list = requests
        .try_iter()
        .find(|e| e["method"] == "thread/backgroundTerminals/list")
        .unwrap();
    rt.state.receive(json!({"id":list["id"],"result":{"data":[{"processId":"42","itemId":"cmd","cwd":"dir","command":"cargo check"}],"nextCursor":"more"}})).unwrap();
    let more = requests.try_recv().unwrap();
    assert_eq!(more["params"]["cursor"], "more");
    rt.update(|s, _| {
        s.receive(json!({"id":more["id"],"result":{"data":[]}}))
            .unwrap();
    });
    rt.frame(0.2);
    assert!(rt.find("job-42").is_some());
    rt.click("terminate-42");
    rt.frame(0.21);
    rt.click("confirm-terminate-42");
    rt.frame(0.22);
    let stop = requests
        .try_iter()
        .find(|e| e["method"] == "thread/backgroundTerminals/terminate")
        .unwrap();
    assert_eq!(
        stop["params"],
        json!({"threadId":"thread","processId":"42"})
    );
    rt.update(|s, _| {
        s.receive(json!({"id":stop["id"],"result":{"terminated":true}}))
            .unwrap();
    });
    let refresh = requests.try_recv().unwrap();
    rt.update(|s, _| {
        s.receive(json!({"id":refresh["id"],"result":{"data":[]}}))
            .unwrap();
    });
    rt.frame(0.23);
    assert!(rt.find("job-42").is_none());
    rt.click("show-command-turn/cmd");
    rt.frame(0.3);
    rt.click("quote-command");
    rt.frame(0.4);
    assert_eq!(
        crate::references::input(&rt.state.current().input.draft.text, &[]).0,
        "OK"
    );
    assert!(rt.state.workbench.terminals.is_empty());
}

#[test]
fn switching_chats_preserves_shell_and_coalesces_resize_requests() {
    let (mut s, requests) = test_support::connected();
    let mut tx = Tx::default();
    let chat = s.sessions.active;
    new_terminal(&mut s, &mut tx);
    resize(&mut s, 1, Size::default());
    let spawn = requests.try_recv().unwrap();
    s.receive(json!({"id":spawn["id"],"result":{}})).unwrap();
    resize(
        &mut s,
        1,
        Size {
            cols: 100,
            rows: 30,
        },
    );
    resize(
        &mut s,
        1,
        Size {
            cols: 110,
            rows: 30,
        },
    );
    resize(
        &mut s,
        1,
        Size {
            cols: 120,
            rows: 30,
        },
    );
    let first = requests.try_recv().unwrap();
    assert!(requests.try_recv().is_err());
    let other = s.sessions.push(crate::chat::Chat::new(
        std::env::current_dir().unwrap(),
        crate::chat::WorkspaceKind::Project,
    ));
    s.select(other, &mut tx);
    assert!(!s.workbench.open(other));
    s.receive(json!({"id":first["id"],"result":{}})).unwrap();
    let last = requests
        .try_iter()
        .find(|r| r["method"] == "process/resizePty")
        .unwrap();
    assert_eq!(last["params"]["size"]["cols"], 120);
    assert!(!s.receive(output(1, "running")).unwrap());
    s.select(chat, &mut tx);
    assert_eq!(s.workbench.active(chat), Some(1));
    assert_eq!(s.workbench.terminals[&1].screen.output(), "running");
    discard(&mut s, chat);
    assert!(requests.try_iter().any(|r| r["method"] == "process/kill"));
    s.workbench.disconnect();
    assert!(!s.workbench.running());
}

#[test]
#[cfg_attr(windows, ignore = "Starts a local Windows PTY")]
fn local_terminal_survives_rpc_disconnect() {
    let (mut s, requests) = test_support::connected();
    let mut tx = Tx::default();
    s.prefs.workbench.local_pty = true;
    #[cfg(windows)]
    let (shell, command, expected) = (
        crate::terminal::Shell::Cmd,
        "echo CIEL_RESULT_%COMSPEC:~-3%\rexit 17\r",
        "ciel_result_exe",
    );
    #[cfg(not(windows))]
    let (shell, command, expected) = (
        crate::terminal::Shell::Sh,
        "echo CIEL_RESULT_$((21*2))\rexit 17\r",
        "ciel_result_42",
    );
    s.prefs.workbench.shell = Some(shell);
    new_terminal(&mut s, &mut tx);
    resize(&mut s, 1, Size::default());
    s.disconnect(std::io::Error::other("offline"));
    resize(&mut s, 1, Size { cols: 93, rows: 26 });
    write(&mut s, 1, command.into());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
    let term = s.workbench.terminal(1).unwrap();
    while !matches!(term.status, Status::Finished(_)) {
        assert!(std::time::Instant::now() < until);
        term.poll_local(&mut tx);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(matches!(&term.status, Status::Finished(message) if message.ends_with("退出码 17")));
    assert!(term.screen.output().to_lowercase().contains(expected));
    assert!(
        !requests
            .try_iter()
            .any(|r| r["method"].as_str().unwrap().starts_with("process/"))
    );
}

#[test]
#[cfg(windows)]
#[ignore = "Requires the installed Codex CLI and PowerShell"]
fn live_terminal() {
    use std::time::{Duration, Instant};
    let mut rt = crate::app().headless_runtime((1340., 840.), Env::new(true, 1.));
    let mut server = crate::codex::Server::start(
        std::sync::Arc::new(|| {}),
        &rt.state.prefs,
        Default::default(),
    )
    .unwrap();
    loop {
        let message = server
            .events
            .recv_timeout(Duration::from_secs(12))
            .unwrap()
            .unwrap();
        if message["id"] == "initialize" {
            assert!(message["result"].is_object());
            break;
        }
    }
    server.send(json!({"method":"initialized"})).unwrap();
    rt.state.rpc.server = Some(server);
    rt.state.rpc.ready = true;
    rt.frame(0.);
    rt.click("toggle-terminal");
    rt.frame(0.05);
    rt.frame(0.10);
    let deadline = Instant::now() + Duration::from_secs(18);
    let receive = |rt: &mut rune::Runtime<State>| {
        let message = rt
            .state
            .rpc
            .server
            .as_ref()
            .unwrap()
            .events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap()
            .unwrap();
        rt.update(|s, _| {
            s.receive(message).unwrap();
        });
    };
    while !matches!(
        rt.state.workbench.terminals[&1].status,
        crate::terminal::Status::Running
    ) {
        assert!(!matches!(
            rt.state.workbench.terminals[&1].status,
            crate::terminal::Status::Finished(_)
        ));
        receive(&mut rt);
    }
    let initial_cols = rt.state.workbench.terminals[&1].screen.size.cols;
    while rt.state.workbench.terminals[&1]
        .screen
        .directory()
        .is_none()
    {
        receive(&mut rt);
    }
    assert_eq!(rt.presented_focus_key(), Some(FOCUS));
    let nested = tempfile::tempdir().unwrap();
    let escaped = nested.path().display().to_string().replace('\'', "''");
    rt.key(Key::Text(format!("Set-Location -LiteralPath '{escaped}'")).into());
    rt.key(Key::Enter.into());
    rt.frame(0.12);
    while rt.state.workbench.terminals[&1].cwd() != nested.path() {
        receive(&mut rt);
    }
    rt.click("workbench-dock");
    rt.frame(0.15);
    rt.frame(0.16);
    while rt.state.workbench.terminals[&1].resizing {
        receive(&mut rt);
    }
    let cols = rt.state.workbench.terminals[&1].screen.size.cols;
    assert!(cols < initial_cols);
    assert_eq!(rt.presented_focus_key(), Some(FOCUS));
    let command = format!(
        "if ([Console]::WindowWidth -eq {cols}) {{ Write-Output (21*2); exit 7 }} else {{exit 8}}"
    );
    rt.key(Key::Text(command).into());
    rt.key(Key::Enter.into());
    rt.frame(0.2);
    loop {
        receive(&mut rt);
        if let crate::terminal::Status::Finished(message) = &rt.state.workbench.terminals[&1].status
        {
            assert_eq!(message, "已退出，退出码 7");
            assert!(
                rt.state.workbench.terminals[&1]
                    .screen
                    .output()
                    .contains("42")
            );
            break;
        }
    }
    rt.frame(0.25);
    rt.click("terminal-restart");
    rt.frame(0.3);
    while !matches!(
        rt.state.workbench.terminals[&2].status,
        crate::terminal::Status::Running
    ) {
        receive(&mut rt);
    }
    rt.click("terminal-close-2");
    rt.frame(0.35);
    while rt.state.workbench.running() {
        receive(&mut rt);
    }
    rt.state.rpc.server.as_mut().unwrap().shutdown().unwrap();
}

#[test]
fn closing_a_batch_confirms_only_the_selected_live_terminals() {
    let (mut s, requests) = test_support::connected();
    let mut tx = Tx::default();
    for id in 1..=2 {
        new_terminal(&mut s, &mut tx);
        resize(&mut s, id, Size::default());
        let spawn = requests.try_recv().unwrap();
        s.receive(json!({"id":spawn["id"],"result":{}})).unwrap();
    }
    crate::desktop::tray::close_terminals(&mut s, vec![2], &mut tx);
    assert!(requests.try_recv().is_err());
    let mut rt = rune::Runtime::new(
        s,
        |s, _| crate::desktop::tray::dialog(s).unwrap_or_else(rune::el),
        (840., 590.),
        rune::Env::new(true, 1.),
    );
    rt.click("confirm-exit");
    assert_eq!(requests.try_recv().unwrap()["method"], "process/kill");
    assert_eq!(
        rt.state.workbench.panels[&rt.state.sessions.active]
            .term
            .tabs,
        [1]
    );
}

#[test]
fn narrow_window_keeps_both_terminal_and_file_panels_visible() {
    let path = std::env::current_dir().unwrap().join("Cargo.toml");
    for (width, expected_side_by_side) in [(760., true), (520., false)] {
        let mut rt = crate::app().headless_runtime((width, 720.), Env::new(true, 1.));
        let _requests = test_support::connect(&mut rt.state);
        rt.frame(0.);
        rt.update(new_terminal);
        rt.update(|s, tx| reader::open(s, path.clone(), None, tx));
        rt.frame(0.02);
        rt.settle_all();

        let layout = Layout::new(&rt.state, (width, 720.));
        assert_eq!(
            layout.visible_kinds(),
            vec![tabs::Kind::Terminal, tabs::Kind::File]
        );
        assert_eq!(layout.bottom_side_by_side(), Some(expected_side_by_side));

        // Flipping dock preference keeps both panels visible and swaps their bottom order.
        rt.state.prefs.workbench.right = true;
        let flipped = Layout::new(&rt.state, (width, 720.));
        assert_eq!(
            flipped.visible_kinds(),
            vec![tabs::Kind::File, tabs::Kind::Terminal]
        );
        assert_eq!(flipped.bottom_side_by_side(), Some(expected_side_by_side));
        rt.state.prefs.workbench.right = false;

        let term_rect = rt.presented("workbench").expect("terminal panel mounted").0;
        let file_rect = rt.presented("reader").expect("file panel mounted").0;
        assert!(
            term_rect[2] > 0. && term_rect[3] > 0.,
            "terminal panel collapsed at width {width}: {term_rect:?}"
        );
        assert!(
            file_rect[2] > 0. && file_rect[3] > 0.,
            "file panel collapsed at width {width}: {file_rect:?}"
        );
        assert!(rt.find("prompt").is_some());
    }
}

#[test]
fn activity_filters_stack_when_narrow_and_terminal_exit_renders_semantic_badge() {
    let mut rt = crate::app().headless_runtime((860., 720.), Env::new(true, 1.));
    let _requests = test_support::connect(&mut rt.state);
    rt.state.sidebar = false;
    rt.state.prefs.workbench.right = true;
    rt.frame(0.);
    rt.update(show_commands);
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.05);
    let search = rt.presented("command-search").unwrap().0;
    let seg = rt.presented("commands-all").unwrap().0;
    // In a docked right pane narrower than 430px, segmented control stacks below search.
    assert!(
        seg[1] >= search[1] + search[3] - 1. && search[2] > 200.,
        "expected stacked filters when narrow: search={search:?} seg={seg:?}"
    );

    rt.update(new_terminal);
    rt.frame(0.05);
    let id = rt.state.workbench.active(rt.state.sessions.active).unwrap();
    rt.state
        .workbench
        .terminal(id)
        .unwrap()
        .finish("已退出，退出码 1".into());
    rt.frame(0.05);
    rt.settle_all();
    assert!(rt.find("exit-reason").is_some());
    assert!(rt.find("terminal-restart").is_some());
}
