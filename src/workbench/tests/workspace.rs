use super::*;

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
    // On macOS Command+C copies without sending input. Control+C interrupts the PTY.
    #[cfg(target_os = "macos")]
    rt.key(rune::KeyEvent {
        key: Key::Text("c".into()),
        mods: rune::Mods::CTRL,
    });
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

        for right in [false, true] {
            rt.state.prefs.workbench.right = right;
            rt.frame(0.02);
            rt.settle_all();
            let terminal = rt.presented("workbench").unwrap().0;
            let file = rt.presented("reader").unwrap().0;
            for [x, y, w, h] in [terminal, file] {
                assert!(w > 0. && h > 0. && x >= 0. && y >= 0.);
                assert!(x + w <= width + 1. && y + h <= 721.);
            }
            let (first, second) = if right {
                (file, terminal)
            } else {
                (terminal, file)
            };
            let axis = if expected_side_by_side { 0 } else { 1 };
            assert!(
                first[axis] + first[axis + 2] <= second[axis] + 1.,
                "{first:?} {second:?}"
            );
            assert!(rt.find("prompt").is_some());
        }
    }
}

#[test]
fn narrow_activity_filters_do_not_overlap_and_exited_terminal_can_restart() {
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
    assert!(search[2] > 0. && seg[2] > 0.);
    assert!(seg[1] >= search[1] + search[3] - 1. || seg[0] >= search[0] + search[2] - 1.);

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
    rt.click("terminal-restart");
    let restarted = rt.state.workbench.active(rt.state.sessions.active).unwrap();
    assert_ne!(restarted, id);
    assert!(rt.state.workbench.terminal(restarted).is_some());
}
