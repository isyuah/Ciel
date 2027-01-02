use super::*;
use rune::{Env, Runtime};
use std::{
    fs,
    time::{Duration, Instant},
};

fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.05);
}
fn load(rt: &mut Runtime<State>, address: &str) -> u64 {
    rt.update(|s, tx| crate::links::open(s, address, tx));
    wait_for_document(rt)
}
fn wait_for_document(rt: &mut Runtime<State>) -> u64 {
    let id = active(&rt.state).unwrap();
    let deadline = Instant::now() + Duration::from_secs(4);
    while rt.state.workbench.reader.docs[&id].document.is_none() {
        rt.update_if(poll);
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    settle(rt);
    id
}

#[test]
fn tab_list_and_context_actions_use_the_selected_file_and_focused_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("源码");
    fs::create_dir(&nested).unwrap();
    let mut rt = crate::app().headless_runtime((1240., 810.), Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    let chat = rt.state.sessions.active;
    rt.state.sessions[chat].workspace.project = dir.path().to_owned();
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    rt.frame(0.);
    for i in 0..8 {
        let path = nested.join(format!("demo{i}.rs"));
        fs::write(&path, "let n = 1;").unwrap();
        rt.update(|s, tx| open(s, path, None, tx));
    }
    settle(&mut rt);
    rt.click("file-list");
    settle(&mut rt);
    rt.click("file-pick-1");
    settle(&mut rt);
    assert_eq!(active(&rt.state), Some(1));
    let context = |rt: &mut Runtime<State>, key: &str, entry: &str| {
        let (x, y) = rt.find(key).unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        settle(rt);
        rt.click(entry);
        settle(rt);
    };
    context(&mut rt, "file-select-1", "copy-tab-relative");
    assert_eq!(
        clip.text().unwrap().as_str(),
        PathBuf::from("源码").join("demo0.rs").to_str().unwrap()
    );
    context(&mut rt, "file-select-1", "terminal-at-file");
    let spawn = requests
        .try_iter()
        .find(|r| r["method"] == "process/spawn")
        .unwrap();
    assert_eq!(spawn["params"]["cwd"], serde_json::json!(nested));
    context(&mut rt, "terminal-select-9", "copy-terminal-cwd");
    assert_eq!(clip.text().unwrap().as_str(), nested.to_str().unwrap());
    rt.click("terminal-select-9");
    settle(&mut rt);
    rt.key(rune::Key::Command('w').into());
    settle(&mut rt);
    assert!(!rt.state.workbench.open(chat));
    assert_eq!(active(&rt.state), Some(1));
    assert!(
        requests
            .try_iter()
            .all(|r| r["method"] != "process/writeStdin")
    );
}

#[test]
fn restored_workspace_preserves_the_reader_and_starts_only_the_visible_shell() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("demo.rs");
    let text = (1..=150)
        .map(|i| format!("let value = {i};\n"))
        .collect::<String>();
    fs::write(&path, text).unwrap();
    let runtime = || crate::app().headless_runtime((1340., 840.), Env::new(true, 1.));
    let mut rt = runtime();
    let _rpc = crate::test_support::connect(&mut rt.state);
    let chat = rt.state.sessions.active;
    rt.state.sessions[chat].workspace.project = dir.path().to_owned();
    rt.frame(0.);
    rt.click("toggle-terminal");
    settle(&mut rt);
    rt.click("terminal-new");
    settle(&mut rt);
    let nested = dir.path().join("前端");
    fs::create_dir(&nested).unwrap();
    let url = rune_url::Url::from_file_path(&nested).unwrap();
    let terminal = rt.state.workbench.active(chat).unwrap();
    rt.state
        .workbench
        .terminal(terminal)
        .unwrap()
        .screen
        .feed(format!("\x1b]7;{url}\x07").as_bytes());
    rt.click("workbench-hide");
    settle(&mut rt);
    rt.update(crate::workbench::browser::new_tab);
    settle(&mut rt);
    rt.click("web-device");
    let web = active(&rt.state).unwrap();
    let id = load(&mut rt, &format!("{}#L92", path.display()));
    rt.click(&format!("file-pin-{web}"));
    rt.click("file-wrap");
    settle(&mut rt);
    let offset = rt
        .scroll_offset_f64(&format!("source-scroll-{id}"))
        .unwrap()
        .1;
    assert!(offset > 1000.);
    let saved = rt.state.workbench.snapshot(chat).unwrap().unwrap();
    drop(rt);

    let mut rt = runtime();
    rt.state.workbench.restore(chat, &saved, true).unwrap();
    assert_eq!(rt.state.workbench.snapshot(chat).unwrap().unwrap(), saved);
    rt.frame(0.);
    let id = wait_for_document(&mut rt);
    let file = &rt.state.workbench.reader.docs[&id];
    assert_eq!(file.path, path);
    assert!(!file.wrap);
    let restored = rt
        .scroll_offset_f64(&format!("source-scroll-{id}"))
        .unwrap()
        .1;
    assert!((restored - offset).abs() < 2., "{restored} vs {offset}");
    rt.click("file-quote");
    settle(&mut rt);
    let quoted = rt.state.current().input.draft.display_text();
    assert!(quoted.contains("demo.rs#L92") && quoted.contains("> let value = 92;"));
    assert!(!rt.state.workbench.open(chat));
    assert!(!rt.state.workbench.running());
    let (_, full_height_center) = rt.find("reader-resize").unwrap();
    rt.click("toggle-terminal");
    settle(&mut rt);
    assert!(!rt.state.workbench.running());
    let requests = crate::test_support::connect(&mut rt.state);
    rt.update(|_, _| {});
    settle(&mut rt);
    let spawns = requests
        .try_iter()
        .filter(|m| m["method"] == "process/spawn")
        .collect::<Vec<_>>();
    assert_eq!(spawns.len(), 1);
    assert_eq!(spawns[0]["params"]["cwd"], serde_json::json!(nested));
    let first = rt.state.workbench.panels[&chat].term.tabs[0];
    rt.click(&format!("terminal-select-{first}"));
    settle(&mut rt);
    let spawn = requests
        .try_iter()
        .find(|m| m["method"] == "process/spawn")
        .unwrap();
    assert_eq!(spawn["params"]["cwd"], serde_json::json!(dir.path()));
    let (right, divider_y) = rt.find("reader-resize").unwrap();
    let (bottom, _) = rt.find("workbench-resize").unwrap();
    let (_, file_y) = rt.find("reader").unwrap();
    let (_, terminal_y) = rt.find("workbench").unwrap();
    assert!(bottom < right && file_y < terminal_y);
    assert!((divider_y - full_height_center).abs() < 1.);
    rt.click("reader-dock");
    settle(&mut rt);
    assert!(rt.find("reader-resize").unwrap().0 < rt.find("workbench-resize").unwrap().0);

    let mut disabled = crate::workbench::Workbench::default();
    disabled.restore(chat, &saved, false).unwrap();
    let group = &disabled.panels[&chat].files;
    assert_eq!(group.tabs.len(), 1);
    assert_eq!(group.pinned, 0);
    assert_eq!(disabled.reader.path(group.selected.unwrap()), path);
}

#[test]
fn source_selection_notes_and_terminal_coexist_across_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("示例.rs");
    let second = dir.path().join("other.rs");
    let body = (1..=150)
        .map(|n| format!("let 值 = {n};\r\n"))
        .collect::<String>();
    fs::write(&path, body).unwrap();
    fs::write(&second, "fn main() {}").unwrap();
    let mut rt = crate::app().headless_runtime((1420., 940.), Env::new(true, 1.));
    let _rpc = crate::test_support::connect(&mut rt.state);
    rt.frame(0.);
    rt.click("toggle-terminal");
    rt.frame(0.02);
    let id = load(&mut rt, &format!("{}#L88-L89", path.display()));
    assert!(rt.find(crate::terminal::FOCUS).is_some());
    assert_eq!(
        rt.state.workbench.reader.docs[&id]
            .document
            .as_ref()
            .unwrap()
            .edit
            .selected(),
        "let 值 = 88;\nlet 值 = 89;"
    );
    let key = format!("source-scroll-{id}");
    let offset = rt.scroll_offset_f64(&key).unwrap().1;
    assert!(offset > 1000., "{offset}");
    rt.click("file-comment");
    settle(&mut rt);
    rt.paste("请提取常量");
    settle(&mut rt);
    rt.click("file-note-save");
    settle(&mut rt);
    let sent = rt.state.current().input.draft.display_text();
    assert!(
        sent.contains("示例.rs#L88-L89") && sent.contains("请提取常量"),
        "{sent}"
    );
    let previous = rt
        .state
        .current()
        .input
        .draft
        .text
        .pills()
        .next()
        .unwrap()
        .1
        .to_owned();
    rt.update(|s, tx| revisit(s, Code::decode(&previous).unwrap(), &previous, tx));
    settle(&mut rt);
    rt.key(Key::Command('a').into());
    rt.paste("改为枚举");
    settle(&mut rt);
    rt.click("file-note-save");
    settle(&mut rt);
    assert!(
        rt.state
            .current()
            .input
            .draft
            .display_text()
            .contains("改为枚举")
    );
    let offset = rt.scroll_offset_f64(&key).unwrap().1;
    let other = load(&mut rt, second.to_str().unwrap());
    rt.click("file-mention");
    settle(&mut rt);
    rt.click(&format!("file-select-{id}"));
    settle(&mut rt);
    assert_eq!(active(&rt.state), Some(id));
    assert!((rt.scroll_offset_f64(&key).unwrap().1 - offset).abs() < 2.);
    rt.click("file-quote");
    settle(&mut rt);
    let draft = &rt.state.current().input.draft;
    assert_eq!(draft.text.pills().count(), 3);
    assert!(draft.display_text().contains("other.rs"));
    rt.click(&format!("file-close-{other}"));
    settle(&mut rt);
    rt.update(reopen);
    settle(&mut rt);
    assert_eq!(
        rt.state.workbench.reader.path(active(&rt.state).unwrap()),
        second
    );
    rt.click("reader-hide");
    settle(&mut rt);
    assert!(active(&rt.state).is_none());
    assert!(rt.find(crate::terminal::FOCUS).is_some());
}

#[test]
fn reload_anchors_exact_lines_and_never_guesses_between_duplicates() {
    let mut doc = Document::new(Loaded::new("开头\n中😀文\n结尾".into()));
    doc.jump(Location {
        start: 2,
        end: 2,
        column: Some(3),
    });
    assert_eq!(&doc.edit.text[doc.edit.focus..], "文\n结尾");
    let note = doc.snippet(std::env::current_dir().unwrap().join("x.rs"), true);
    let moved = Document::new(Loaded::new("\n开头\n中😀文\n结尾".into()));
    assert_eq!(moved.locate(&note).unwrap().start, 3);
    let ambiguous = Document::new(Loaded::new("中😀文\n开头\n中😀文".into()));
    assert!(ambiguous.locate(&note).is_none());
    let repeated = Document::new(Loaded::new("x\n}\n}\n}\ny".into()));
    let overlap = Code {
        start: 5,
        end: 6,
        text: "}\n}".into(),
        ..note
    };
    assert!(repeated.locate(&overlap).is_none());
}

fn finish_search(file: &mut Tab) {
    let deadline = Instant::now() + Duration::from_secs(4);
    let find = file.find.as_mut().unwrap();
    while !find.poll(file.document.as_mut().unwrap()) {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}

#[test]
fn reload_preserves_the_current_match_and_independent_note() {
    let mut file = Tab {
        find: Some(Find::new(std::sync::Arc::new(|| {}))),
        ..Default::default()
    };
    file.update(Ok(Loaded::new("a hit\nb hit\n三 hit".into())));
    let doc = file.document.as_ref().unwrap();
    let code = doc.snippet(std::env::current_dir().unwrap().join("x.rs"), true);
    file.note = Some(Note {
        location: doc.locate(&code),
        code,
        text: TextEdit::new("草稿"),
        previous: None,
    });
    file.find.as_mut().unwrap().query = TextEdit::new("hit");
    file.search();
    file.seek(-1);
    finish_search(&mut file);
    let doc = file.document.as_mut().unwrap();
    assert_eq!(doc.location().start, 3);
    doc.reveal = None;
    file.update(Ok(Loaded::new(
        "新增\na hit\nb hit\n三 hit\n末尾 hit".into(),
    )));
    finish_search(&mut file);
    let doc = file.document.as_ref().unwrap();
    assert_eq!(doc.edit.selected(), "hit");
    assert_eq!(doc.location().start, 4);
    assert_eq!(doc.reveal, None);
    assert_eq!(file.find.as_ref().unwrap().position(), (3, 4));
    let note = file.note.as_ref().unwrap();
    assert_eq!(note.location.unwrap().start, 2);
    assert_eq!(note.text.text, "草稿");
    file.seek(1);
    assert_eq!(file.document.as_ref().unwrap().location().start, 5);

    file.search();
    file.find.as_mut().unwrap().query = TextEdit::new("三");
    file.search();
    file.document.as_mut().unwrap().edit.set_caret(0);
    finish_search(&mut file);
    assert_eq!(file.find.as_ref().unwrap().position(), (1, 1));
    assert_eq!(file.document.as_ref().unwrap().edit.range(), (0, 0));
}

#[test]
fn replacing_a_comment_with_the_same_label_refreshes_its_text() {
    let doc = Document::new(Loaded::new("let a = 1;".into()));
    let mut code = doc.snippet(std::env::current_dir().unwrap().join("x.rs"), true);
    let mut draft = TextEdit::default();
    for text in ["第一条", "更新后"] {
        code.comment = text.into();
        let len = draft.text.len();
        code.insert(&mut draft, 0..len);
        let entries = doc.comments(&draft, &code.path);
        assert_eq!(entries[0].comment.as_ref().unwrap().0, text);
    }
}

#[test]
fn quick_open_routes_search_to_source_without_touching_the_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main.rs");
    fs::write(&path, "abc\n中文 ab\nabc").unwrap();
    let mut rt = crate::app().headless_runtime((840., 590.), Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    rt.state.sessions.current_mut().workspace.project = dir.path().to_owned();
    rt.frame(0.);
    rt.click("prompt");
    rt.paste("原来的草稿");
    rt.key(Key::Command('p').into());
    settle(&mut rt);
    assert_eq!(rt.state.menu, Some(crate::Menu::QuickOpen));
    let start = requests
        .try_iter()
        .find(|r| r["method"] == "fuzzyFileSearch/sessionStart")
        .unwrap();
    rt.update(|s, _| {
        s.receive(serde_json::json!({"id":start["id"],"result":{}}))
            .unwrap();
    });
    rt.paste("main.rs:2:2");
    settle(&mut rt);
    let search = requests
        .try_iter()
        .filter(|r| r["method"] == "fuzzyFileSearch/sessionUpdate")
        .last()
        .unwrap();
    assert_eq!(search["params"]["query"], "main.rs");
    rt.update(|s, _| {
        s.receive(serde_json::json!({
            "method":"fuzzyFileSearch/sessionUpdated",
            "params":{
                "sessionId":search["params"]["sessionId"],
                "query":"main.rs",
                "files":[{"root":dir.path(),"path":"main.rs","match_type":"file"}]
            }
        }))
        .unwrap();
    });
    settle(&mut rt);
    rt.key(Key::Enter.into());
    settle(&mut rt);
    assert!(active(&rt.state).is_some());
    let id = load(&mut rt, path.to_str().unwrap());
    let doc = rt.state.workbench.reader.docs[&id]
        .document
        .as_ref()
        .unwrap();
    assert_eq!(doc.edit.focus, 7);
    rt.key(Key::Command('f').into());
    settle(&mut rt);
    rt.paste("abc");
    settle(&mut rt);
    rt.key(Key::Enter.into());
    settle(&mut rt);
    let doc = rt.state.workbench.reader.docs[&id]
        .document
        .as_ref()
        .unwrap();
    assert_eq!(doc.location().start, 3);
    rt.click("file-wrap");
    settle(&mut rt);
    assert_eq!(rt.state.current().input.draft.display_text(), "原来的草稿");
    rt.click("toggle-terminal");
    settle(&mut rt);
    assert!(rt.find(crate::terminal::FOCUS).is_some());
    assert!(rt.find("reader").is_some());
    rt.click("toggle-sidebar");
    settle(&mut rt);
    assert!(rt.state.sidebar_visible());
    rt.click("toggle-sidebar");
    settle(&mut rt);
    assert!(!rt.state.sidebar_visible());
}

#[test]
fn watcher_reports_replacements_deletion_and_recreation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("example.txt");
    fs::write(&path, "before\r\n").unwrap();
    let watch = Watch::start(1, path.clone(), None).unwrap();
    let next = || watch.updates.recv_timeout(Duration::from_secs(4)).unwrap();
    assert_eq!(next().unwrap().text, "before\n");
    fs::write(&path, "after").unwrap();
    assert_eq!(next().unwrap().text, "after");
    fs::remove_file(&path).unwrap();
    assert!(next().is_err());
    fs::write(&path, "restored").unwrap();
    assert_eq!(next().unwrap().text, "restored");
}

#[test]
fn reader_copy_toasts_and_error_empty_state_offers_recovery_actions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.rs");
    fs::write(&path, "fn main() {}\n").unwrap();
    let mut rt = crate::app().headless_runtime((960., 720.), Env::new(true, 1.));
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    rt.frame(0.);
    let id = load(&mut rt, path.to_str().unwrap());
    rt.click("file-copy");
    settle(&mut rt);
    assert_eq!(std::path::Path::new(&clip.text().unwrap()), path);
    assert_eq!(
        rt.state.notices.toast.as_ref().map(|t| t.0.as_str()),
        Some("已复制文件路径")
    );

    rt.state.workbench.reader.docs.get_mut(&id).unwrap().error = Some("文件已被删除".into());
    settle(&mut rt);
    assert!(rt.find("file-reload").is_some());
    assert!(rt.find("file-error-external").is_some());
    assert!(rt.find("file-error-close").is_some());
    rt.click("file-error-close");
    settle(&mut rt);
    assert!(active(&rt.state).is_none());
}

#[test]
fn tree_to_editor_shortcuts_and_conflict_preserve_local_changes() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("src");
    fs::create_dir(&sub).unwrap();
    let path = sub.join("示例.rs");
    fs::write(&path, "one\r\ntwo\r\n").unwrap();
    let mut rt = crate::app().headless_runtime((1330., 850.), Env::new(true, 1.));
    let chat = rt.state.sessions.active;
    rt.state.sessions[chat].workspace.project = dir.path().to_owned();
    rt.state.sessions[chat].workspace.loose = false;
    rt.frame(0.);
    rt.click("project-tree");
    for index in [0, 1] {
        let until = Instant::now() + Duration::from_secs(4);
        let name = format!("tree-entry-{index}");
        while rt.find(&name).is_none() {
            rt.update_if(crate::workbench::poll);
            settle(&mut rt);
            assert!(
                Instant::now() < until,
                "{name} {:?} {:?} {:?}",
                rt.state.menu,
                rt.presented("tree-list"),
                rt.presented("tree-drawer")
            );
        }
        rt.click(&name);
    }
    let id = wait_for_document(&mut rt);
    assert_eq!(rt.state.workbench.reader.path(id), path);
    rt.click("file-edit");
    settle(&mut rt);
    rt.key(Key::Command('g').into());
    settle(&mut rt);
    rt.paste("2");
    rt.key(Key::Enter.into());
    settle(&mut rt);
    assert_eq!(
        rt.state.workbench.reader.docs[&id]
            .document
            .as_ref()
            .unwrap()
            .location()
            .start,
        2
    );
    rt.paste("改");
    settle(&mut rt);
    assert!(rt.state.workbench.reader.dirty(id));
    let save = |rt: &mut Runtime<State>| {
        rt.key(Key::Command('s').into());
        // Dispatch the queued shortcut before polling its asynchronous save.
        rt.frame(0.);
        let until = Instant::now() + Duration::from_secs(4);
        while rt.state.workbench.reader.docs[&id].saving.is_some() {
            rt.update_if(poll);
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
        settle(rt);
    };
    save(&mut rt);
    assert_eq!(fs::read_to_string(&path).unwrap(), "one\r\n改two\r\n");
    rt.paste("本地");
    rt.frame(0.);
    fs::write(&path, "外部").unwrap();
    save(&mut rt);
    let tab = &rt.state.workbench.reader.docs[&id];
    assert!(tab.conflict.is_some() && tab.dirty);
    assert!(tab.document.as_ref().unwrap().edit.text.contains("本地"));
    assert_eq!(fs::read_to_string(path).unwrap(), "外部");
    rt.update(|s, tx| close(s, id, tx));
    assert_eq!(active(&rt.state), Some(id));
}

#[test]
fn edited_utf16_preserves_byte_order_and_bom() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.txt");
    let encoded = |s: &str| {
        [0xff, 0xfe]
            .into_iter()
            .chain(s.encode_utf16().flat_map(u16::to_le_bytes))
            .collect::<Vec<_>>()
    };
    fs::write(&path, encoded("中\r\n")).unwrap();
    let watch = Watch::start(1, path.clone(), None).unwrap();
    let loaded = watch
        .updates
        .recv_timeout(Duration::from_secs(4))
        .unwrap()
        .unwrap();
    source::save(&path, loaded.version, "新😀\n").unwrap();
    assert_eq!(fs::read(path).unwrap(), encoded("新😀\r\n"));
}

#[test]
fn tree_file_actions_and_rendered_previews() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = crate::app().headless_runtime((1330., 850.), Env::new(true, 1.));
    let chat = rt.state.sessions.active;
    rt.state.sessions[chat].workspace.project = dir.path().to_owned();
    rt.state.sessions[chat].workspace.loose = false;
    rt.frame(0.);
    rt.click("project-tree");
    settle(&mut rt);
    rt.click("tree-create");
    settle(&mut rt);
    assert!(rt.find("tree-name").is_some(), "{:?}", rt.state.menu);
    rt.paste("demo.md");
    settle(&mut rt);
    rt.key(Key::Enter.into());
    settle(&mut rt);
    assert!(dir.path().join("demo.md").is_file(), "{:?}", rt.state.menu);
    let id = wait_for_document(&mut rt);
    assert!(rt.find(&format!("markdown-{id}")).is_some());
    let context = |rt: &mut Runtime<State>, button: &str| {
        rt.click("project-tree");
        let until = Instant::now() + Duration::from_secs(4);
        while rt.find("tree-entry-0").is_none() {
            rt.update_if(crate::workbench::poll);
            settle(rt);
            assert!(Instant::now() < until);
        }
        let (x, y) = rt.find("tree-entry-0").unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        settle(rt);
        rt.click(button);
        settle(rt);
    };
    context(&mut rt, "tree-rename");
    rt.key(Key::Command('a').into());
    rt.paste("readme.md");
    settle(&mut rt);
    rt.click("tree-submit");
    settle(&mut rt);
    assert_eq!(
        rt.state.workbench.reader.path(id),
        dir.path().join("readme.md")
    );
    rt.key(Key::Escape.into());
    settle(&mut rt);
    context(&mut rt, "tree-mention");
    assert!(
        rt.state
            .current()
            .input
            .draft
            .display_text()
            .contains("readme.md")
    );
    context(&mut rt, "tree-remove");
    rt.click("tree-delete");
    assert!(!dir.path().join("readme.md").exists());
    assert!(active(&rt.state).is_none());
    let svg = dir.path().join("test.svg");
    fs::write(&svg,r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><circle cx="8" cy="8" r="7"/></svg>"#).unwrap();
    rt.update(|s, tx| open(s, svg, None, tx));
    let id = wait_for_document(&mut rt);
    assert!(rt.find("image-preview").is_some());
    assert!(
        rt.state.workbench.reader.docs[&id]
            .image
            .as_ref()
            .unwrap()
            .handle
            .wait()
            .is_ok()
    );
}
