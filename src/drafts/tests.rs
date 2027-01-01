use super::*;

#[test]
fn unopened_drafts_and_queues_report_the_same_counts_after_loading() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unopened.sqlite3");
    let open = || Store::open(&path, std::sync::Arc::new(|| {})).unwrap();
    let mut s = State::new();
    s.drafts = Some(open());
    for name in ["queue", "attachment", "quote", "text"] {
        s.register(&serde_json::json!({"id":name,"cwd":"D:/Ciel"}));
        let id = s.sessions.threads[name];
        let c = &mut s.sessions[id];
        match name {
            "attachment" => c.input.draft.files.push(Attachment::File("file.md".into())),
            "quote" => c.input.draft.quotes.push("引用".into()),
            "text" => {
                c.input.draft.text.insert("文字");
            }
            _ => {}
        }
        for id in 1..=2 {
            c.outbox.queue.push_back(Outgoing {
                id,
                draft: Draft {
                    text: TextEdit::new("待发送"),
                    ..Default::default()
                },
                options: Default::default(),
                mode: crate::chat::SendMode::Queue,
            });
        }
        s.save_draft(id);
    }
    s.close_drafts();
    let mut s = State::new();
    s.drafts = Some(open());
    assert_eq!(s.drafts.as_ref().unwrap().pending_threads().count(), 4);
    for name in ["queue", "attachment", "quote", "text"] {
        s.register(&serde_json::json!({"id":name,"cwd":"D:/Ciel"}));
        let id = s.sessions.threads[name];
        let before = s.pending_content(&s.sessions[id]);
        assert_eq!(before.queued, 2);
        assert_eq!(before.drafts, usize::from(name != "queue"));
        assert!(s.sessions[id].outbox.queue.is_empty());
        s.load_draft(id).unwrap();
        assert_eq!(s.pending_content(&s.sessions[id]), before);
        assert!(s.sessions[id].outbox.state.paused());
    }
    s.close_drafts();
}

#[test]
fn workspace_survives_an_empty_draft_thread_binding_and_restart_until_deleted() {
    use crate::workbench::{self, reader};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("workspace.sqlite3");
    let open = || Store::open(&file, std::sync::Arc::new(|| {})).unwrap();
    let mut tx = Tx::default();
    let mut s = State::new();
    s.drafts = Some(open());
    let chat = s.sessions.active;
    let source = dir.path().join("文件.rs");
    fs::write(&source, "fn main() {}").unwrap();
    reader::open(&mut s, source, None, &mut tx);
    workbench::flush(&mut s);
    let project = s.sessions[chat].scope();
    let snapshot = s.workbench.snapshot(chat).unwrap().unwrap();
    s.new_chat(&mut tx);
    let other = s.sessions.active;
    workbench::browser::new_tab(&mut s, &mut tx);
    let other_snapshot = s.workbench.snapshot(other).unwrap().unwrap();
    s.bind_thread(chat, "saved".into());
    s.save_draft(chat);
    s.close_drafts();

    let mut s = State::new();
    let store = open();
    assert!(store.unloaded.is_empty());
    assert!(!store.unloaded_workspaces.contains(&project));
    assert_eq!(store.read_workspace("thread:saved").unwrap(), snapshot);
    s.drafts = Some(store);
    let chat = s.sessions.active;
    s.sessions[chat].meta.thread = Some("saved".into());
    s.load_draft(chat).unwrap();
    s.new_chat(&mut tx);
    assert_eq!(
        s.workbench.snapshot(s.sessions.active).unwrap().unwrap(),
        other_snapshot
    );
    s.select(chat, &mut tx);
    assert_eq!(s.workbench.snapshot(chat).unwrap().unwrap(), snapshot);
    reader::toggle(&mut s, &mut tx);
    workbench::discard(&mut s, chat);
    s.close_drafts();
    let store = open();
    assert_eq!(store.unloaded_workspaces, HashSet::from(["loose".into()]));
    store.finish().unwrap();
}

#[test]
fn web_and_terminal_references_round_trip_in_drafts_and_queue() {
    use crate::references::{WebContent, WebReference};
    use base64::{Engine, engine::general_purpose::STANDARD};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("references.sqlite3");
    let open = || Store::open(&path, std::sync::Arc::new(|| {})).unwrap();
    let mut s = State::new();
    s.drafts = Some(open());
    let chat = s.sessions.current_mut();
    let key = chat.scope();
    let web = WebReference {
        title: "预览".into(),
        url: "http://localhost:5173/".into(),
        content: WebContent::Element {
            selector: "button".into(),
            tag: "button".into(),
            text: "保存".into(),
            size: [120, 36],
            styles: Some("color: red".into()),
            screenshot: Some(format!(
                "data:image/png;base64,{}",
                STANDARD.encode(crate::ui::LOGO)
            )),
        },
    };
    web.insert(&mut chat.input.draft.text, 0..0);
    crate::workbench::quote(&mut s, "line 1\nline 2".into(), &mut Tx::default());
    let chat = s.sessions.current_mut();
    chat.outbox.queue.push_back(Outgoing {
        id: 1,
        draft: chat.input.draft.clone(),
        options: Options::default(),
        mode: crate::chat::SendMode::Queue,
    });
    s.save_draft(s.sessions.active);
    s.close_drafts();
    let mut store = open();
    let (draft, queue) = store.read(&key).unwrap();
    for draft in [&draft, &queue[0].draft] {
        assert_eq!(draft.text.pills().count(), 2);
        assert_eq!(
            draft.display_text(),
            format!("{}\nline 1\nline 2", web.prompt())
        );
        assert!(
            matches!(draft.user_parts().as_slice(), [crate::items::UserPart::ImageData(bytes)] if &**bytes == crate::ui::LOGO)
        );
    }
    store.finish().unwrap();
}

#[test]
fn editable_images_restore_with_their_original_and_delivery_choice() {
    use std::sync::Arc;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("images.sqlite3");
    let open = || Store::open(&path, Arc::new(|| {})).unwrap();
    let mut s = State::new();
    s.drafts = Some(open());
    let image = Attachment::Annotated(Arc::new(crate::attachments::Annotated {
        name: "示例.png".into(),
        drawing: serde_json::from_value(serde_json::json!({
            "edits": [{"Crop":{"x":10,"y":15,"width":60,"height":80}}],
            "include_original": true
        }))
        .unwrap(),
        original: vec![1, 2, 3].into(),
        output: vec![4, 5].into(),
    }));
    let chat = s.sessions.current_mut();
    let key = chat.scope();
    chat.input.draft.files.push(image);
    chat.outbox.queue.push_back(Outgoing {
        id: 1,
        draft: chat.input.draft.clone(),
        options: Options::default(),
        mode: crate::chat::SendMode::Queue,
    });
    s.save_draft(s.sessions.active);
    s.close_drafts();
    let mut store = open();
    let (draft, queue) = store.read(&key).unwrap();
    for saved in [&draft, &queue[0].draft] {
        let Attachment::Annotated(image) = &saved.files[0] else {
            panic!()
        };
        assert_eq!(&*image.output, &[4, 5]);
        assert_eq!(&*image.original, &[1, 2, 3]);
        assert_eq!(image.drawing.region().unwrap().width, 60);
        assert_eq!(saved.user_parts().len(), 2);
    }
    store.finish().unwrap();
}

#[test]
fn independent_drafts_follow_new_threads_and_restore_attachments() {
    use std::sync::Arc;
    let file = std::env::temp_dir().join(format!("ciel-{}-drafts.sqlite3", std::process::id()));
    let open = || Store::open(&file, Arc::new(|| {})).unwrap();
    let mut s = State::new();
    s.drafts = Some(open());
    let mut tx = Tx::default();
    s.new_chat(&mut tx);
    let global = s.sessions.active;
    s.sessions[global].input.draft.text.insert("loose");
    s.draft_edited(&mut tx);
    s.new_in("work".into(), crate::chat::WorkspaceKind::Project, &mut tx);
    let project = s.sessions.active;
    s.sessions[project].input.draft.files = vec![
        Attachment::screenshot(vec![1, 2, 3].into()),
        Attachment::Audio("a.wav".into()),
        Attachment::File("manual.md".into()),
    ];
    s.sessions[project]
        .input
        .draft
        .quotes
        .push("一段引用".into());
    s.sessions[project].outbox.queue.push_back(Outgoing {
        id: 1,
        draft: Draft {
            quotes: vec!["排队引用".into()],
            ..Default::default()
        },
        options: Options::default(),
        mode: crate::chat::SendMode::Queue,
    });
    s.save_draft(project);
    let edit = &mut s.sessions[project].input.draft.text;
    edit.insert("检查 ");
    let end = edit.focus;
    crate::references::Reference::file(Path::new("src/中文 文件.rs")).insert(edit, end..end);
    s.draft_edited(&mut tx);
    s.new_chat(&mut tx);
    assert_eq!(s.sessions.active, global);
    s.new_in("work".into(), crate::chat::WorkspaceKind::Project, &mut tx);
    assert_eq!(s.sessions.active, project);
    s.bind_thread(project, "abc".into());
    s.new_in("work".into(), crate::chat::WorkspaceKind::Project, &mut tx);
    let new = s.sessions.active;
    s.sessions[new].input.draft.text.insert("next");
    s.draft_edited(&mut tx);
    s.close_drafts();
    let mut db = open();
    assert_eq!(db.read("loose").unwrap().0.text.text, "loose");
    assert_eq!(db.read("project:work").unwrap().0.text.text, "next");
    let (restored, queue) = db.read("thread:abc").unwrap();
    assert_eq!(restored.quotes, ["一段引用"]);
    assert_eq!(queue[0].draft.quotes, ["排队引用"]);
    assert_eq!(restored.text.text, "检查 @中文 文件.rs");
    let (range, id) = restored.text.pills().next().unwrap();
    assert_eq!(&restored.text.text[range], "@中文 文件.rs");
    assert_eq!(crate::references::copy(id).unwrap(), "@src/中文 文件.rs");
    assert!(
        matches!(&restored.files[0],Attachment::Clipboard{bytes:b,name} if **b==[1,2,3] && name.starts_with("剪贴板图片-"))
    );
    assert_eq!(restored.files[1].name(), "a.wav");
    assert_eq!(restored.files[2].name(), "manual.md");
    db.finish().unwrap();
    fs::remove_file(file).unwrap();
}
