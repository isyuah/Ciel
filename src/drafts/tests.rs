use super::*;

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
