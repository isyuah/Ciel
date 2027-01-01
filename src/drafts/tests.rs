use super::*;

#[test]
fn unopened_drafts_and_queues_report_the_same_counts_after_loading() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unopened.sqlite3");
    let open = || Store::open(&path, std::sync::Arc::new(|| {})).unwrap().0;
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
    let open = || Store::open(&file, std::sync::Arc::new(|| {})).unwrap().0;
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
    let other_key = s.current().scope();
    let other_snapshot = s.workbench.snapshot(other).unwrap().unwrap();
    s.bind_thread(chat, "saved".into());
    s.save_draft(chat);
    s.close_drafts();

    let mut s = State::new();
    let (store, _, locals) = Store::open(&file, std::sync::Arc::new(|| {})).unwrap();
    assert!(store.unloaded.is_empty());
    assert!(!store.unloaded_workspaces.contains(&project));
    assert_eq!(store.read_workspace("thread:saved").unwrap(), snapshot);
    s.drafts = Some(store);
    let chat = s.sessions.active;
    s.sessions[chat].meta.thread = Some("saved".into());
    s.load_draft(chat).unwrap();
    let restored = s
        .sessions
        .push(locals.into_iter().find(|c| c.scope() == other_key).unwrap());
    s.select(restored, &mut tx);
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
    assert_eq!(store.unloaded_workspaces, HashSet::from([other_key]));
    store.finish().unwrap();
}

#[test]
fn web_and_terminal_references_round_trip_in_drafts_and_queue() {
    use crate::references::{WebContent, WebReference};
    use base64::{Engine, engine::general_purpose::STANDARD};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("references.sqlite3");
    let open = || Store::open(&path, std::sync::Arc::new(|| {})).unwrap().0;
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
    let open = || Store::open(&path, Arc::new(|| {})).unwrap().0;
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
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("drafts.sqlite3");
    let open = || Store::open(&file, Arc::new(|| {})).unwrap().0;
    let mut s = State::new();
    s.drafts = Some(open());
    let mut tx = Tx::default();
    s.new_chat(&mut tx);
    let global = s.sessions.active;
    let global_scope = s.current().scope();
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
    assert_ne!(s.sessions.active, global);
    s.new_in("work".into(), crate::chat::WorkspaceKind::Project, &mut tx);
    assert_ne!(s.sessions.active, project);
    s.bind_thread(project, "abc".into());
    s.new_in("work".into(), crate::chat::WorkspaceKind::Project, &mut tx);
    let new = s.sessions.active;
    let new_scope = s.current().scope();
    s.sessions[new].input.draft.text.insert("next");
    s.draft_edited(&mut tx);
    s.close_drafts();
    let mut db = open();
    assert_eq!(db.read(&global_scope).unwrap().0.text.text, "loose");
    assert_eq!(db.read(&new_scope).unwrap().0.text.text, "next");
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

#[test]
fn project_drafts_restore_independently_and_binding_is_atomic() {
    use crate::chat::WorkspaceKind;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("drafts.sqlite3");
    let open = || {
        let mut s = State::new();
        s.open_store(&file, std::sync::Arc::new(|| {})).unwrap();
        s
    };
    let mut s = open();
    let mut tx = Tx::default();
    let path = dir.path().join("main.rs");
    fs::write(&path, "fn main() {}").unwrap();
    s.new_in(dir.path().into(), WorkspaceKind::Project, &mut tx);
    let first = s.sessions.active;
    let key = s.current().scope();
    s.sessions[first].input.draft.text.insert("第一份");
    s.sessions[first]
        .input
        .draft
        .files
        .push(Attachment::File(path.clone()));
    s.sessions[first].outbox.queue.push_back(Outgoing {
        id: 7,
        draft: Draft {
            text: TextEdit::new("待发送"),
            files: vec![Attachment::File(path.clone())],
            ..Default::default()
        },
        options: Options::default(),
        mode: crate::chat::SendMode::Queue,
    });
    s.save_draft(first);
    crate::workbench::reader::open(&mut s, path, None, &mut tx);
    let tasks = serde_json::json!({
        "enabled":true, "sequence":1, "groups":{"1":"工作"}, "members":{(key.clone()):1}
    });
    s.prefs.tasks =
        crate::sidebar::TaskPreferences::decode(&serde_json::to_vec(&tasks).unwrap()).unwrap();
    s.save_tasks();
    s.new_here(&mut tx);
    let other = s.sessions.active;
    let other_key = s.current().scope();
    assert_ne!(key, other_key);
    assert!(s.current().input.draft.empty());
    s.sessions[other].input.draft.text.insert("第二份");
    s.draft_edited(&mut tx);
    s.close_drafts();
    let find = |s: &State, scope: &str| {
        s.sessions
            .indexed()
            .find(|(_, c)| c.scope() == scope)
            .unwrap()
            .0
    };
    let mut s = open();
    let first = find(&s, &key);
    let other = find(&s, &other_key);
    assert_eq!(
        s.sessions[first].workspace.project,
        s.sessions[other].workspace.project
    );
    assert_eq!(s.local_title(first), "第一份");
    assert_eq!(s.local_title(other), "第二份");
    s.select(first, &mut tx);
    let workspace = s.workbench.snapshot(first).unwrap().unwrap();
    let db = Connection::open(&file).unwrap();
    db.execute_batch("CREATE TRIGGER interrupt_bind BEFORE UPDATE ON task_sidebar BEGIN SELECT RAISE(ABORT,'stop'); END;").unwrap();
    s.bind_thread(first, "bound".into());
    assert!(s.drafts.take().unwrap().finish().is_err());
    db.execute_batch("DROP TRIGGER interrupt_bind").unwrap();
    let mut s = open();
    let first = find(&s, &key);
    assert_eq!(s.prefs.tasks.group(&key), Some(1));
    assert_eq!(s.prefs.tasks.group("thread:bound"), None);
    assert!(
        !s.drafts
            .as_ref()
            .unwrap()
            .unloaded
            .contains_key("thread:bound")
    );
    assert_eq!(s.pending_content(&s.sessions[first]).queued, 1);
    assert!(s.local_workspace(first));
    s.bind_thread(first, "bound".into());
    s.load_draft(first).unwrap();
    assert_eq!(s.sessions[first].input.draft.text.text, "第一份");
    assert_eq!(s.sessions[first].outbox.queue.len(), 1);
    assert_eq!(s.workbench.snapshot(first).unwrap().unwrap(), workspace);
    s.close_drafts();
    let mut s = open();
    assert!(!s.sessions.iter().any(|c| c.scope() == key));
    assert_eq!(s.prefs.tasks.group("thread:bound"), Some(1));
    assert_eq!(s.prefs.tasks.group(&key), None);
    s.register(&serde_json::json!({"id":"bound"}));
    let bound = s.sessions.threads["bound"];
    s.load_draft(bound).unwrap();
    assert_eq!(s.sessions[bound].input.draft.text.text, "第一份");
    assert_eq!(s.sessions[bound].input.draft.files.len(), 1);
    assert_eq!(s.sessions[bound].outbox.queue[0].draft.files.len(), 1);
    assert_eq!(s.sessions[bound].outbox.queue[0].draft.text.text, "待发送");
    assert_eq!(
        s.workbench.snapshot(bound).unwrap().as_deref(),
        Some(workspace.as_str())
    );
    let other = find(&s, &other_key);
    s.load_draft(other).unwrap();
    assert_eq!(s.sessions[other].input.draft.text.text, "第二份");
    s.close_drafts();
}

#[test]
fn upgrades_workspace_keys_and_task_file_only_once() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("drafts.sqlite3");
    let json = dir.path().join("task-sidebar.json");
    let db = Connection::open(&file).unwrap();
    db.execute_batch("CREATE TABLE drafts(scope TEXT PRIMARY KEY, body TEXT NOT NULL);
        INSERT INTO drafts VALUES('project:D:/App','旧草稿'),('loose','无项目'),('thread:a','已有会话');
        CREATE TABLE workspaces(scope TEXT PRIMARY KEY, body TEXT NOT NULL);
        INSERT INTO workspaces VALUES('project:D:/App','snapshot');
        CREATE TABLE attachments(scope TEXT NOT NULL REFERENCES drafts(scope) ON DELETE CASCADE,
            position INTEGER NOT NULL, kind TEXT NOT NULL, path TEXT, png BLOB, PRIMARY KEY(scope,position));
        INSERT INTO attachments VALUES('project:D:/App',0,'file','notes.md',NULL);").unwrap();
    fs::write(&json, "{").unwrap();
    let open = || Store::open(&file, std::sync::Arc::new(|| {}));
    assert!(open().is_err());
    fs::write(&json, r#"{"enabled":true,"sequence":1,"groups":{"1":"开发"},"members":{"project:D:/App":1,"project:D:/Empty":1,"thread:a":1},"items":{"loose":{"pinned":true}}}"#).unwrap();
    let (mut store, tasks, locals) = open().unwrap();
    assert_eq!(locals.len(), 3);
    let project = locals
        .iter()
        .find(|c| c.workspace.project == Path::new("D:/App"))
        .unwrap()
        .scope();
    assert!(project.starts_with("draft:"));
    assert_eq!(tasks.group(&project), Some(1));
    assert_eq!(tasks.group("thread:a"), Some(1));
    assert_eq!(store.read_workspace(&project).unwrap(), "snapshot");
    let (draft, _) = store.read(&project).unwrap();
    assert_eq!(draft.text.text, "旧草稿");
    assert_eq!(draft.files[0].name(), "notes.md");
    let loose = locals.iter().find(|c| c.workspace.loose).unwrap().scope();
    assert!(tasks.contains(&loose));
    assert_eq!(store.read(&loose).unwrap().0.text.text, "无项目");
    assert_eq!(store.read("thread:a").unwrap().0.text.text, "已有会话");
    store.finish().unwrap();
    fs::write(&json, "{}").unwrap();
    let (store, tasks, locals) = open().unwrap();
    assert_eq!(locals.len(), 3);
    assert_eq!(tasks.group(&project), Some(1));
    store.finish().unwrap();
}
