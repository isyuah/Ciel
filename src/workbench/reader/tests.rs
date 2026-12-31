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
