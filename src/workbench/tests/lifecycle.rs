use super::*;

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
