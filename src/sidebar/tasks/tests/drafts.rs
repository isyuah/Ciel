use super::*;

#[test]
fn drafts_follow_existing_threads_and_local_tasks_without_blocking_completion() {
    let mut s = State::new();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let a = session(&mut s, "first");
    let b = session(&mut s, "second");
    s.sessions.active = a;
    create(&mut s, a, "交付".into());
    assign(&mut s, b, Some(1));
    let key = group_key(1);
    assert!(layout(&s).tasks[&key].pending.empty());
    s.sessions[a].input.draft.text.insert("未发需求");
    s.draft_edited(&mut tx);
    assert_eq!(layout(&s).tasks[&key].pending.drafts, 1);
    s.sessions[b]
        .input
        .draft
        .files
        .push(crate::attachments::Attachment::File("design.md".into()));
    s.save_draft(b);
    assert_eq!(layout(&s).tasks[&key].pending.drafts, 2);
    apply(
        &mut s,
        std::slice::from_ref(&key),
        Disposition::Settled(5),
        &mut tx,
    );
    assert_eq!(layout(&s).tasks[&key].lane, Lane::Settled);
    assert_eq!(s.sessions[a].input.draft.text.text, "未发需求");
    assert_eq!(s.sessions[b].input.draft.files.len(), 1);
    s.sessions[a].input.draft.text = TextEdit::default();
    s.draft_edited(&mut tx);
    assert_eq!(layout(&s).tasks[&key].pending.drafts, 1);
    assert_eq!(layout(&s).tasks[&key].lane, Lane::Settled);

    s.new_chat(&mut tx);
    let local = s.sessions.active;
    let local_key = s.current().scope();
    s.sessions[local].input.draft.text.insert("继续写");
    s.draft_edited(&mut tx);
    apply(
        &mut s,
        std::slice::from_ref(&local_key),
        Disposition::Later(Some(80)),
        &mut tx,
    );
    s.switch_workspace(
        "D:/Other".into(),
        crate::chat::WorkspaceKind::Project,
        &mut tx,
    );
    let project = s.sessions.active;
    let scope = s.current().scope();
    assert_eq!(layout(&s).tasks[&scope].lane, Lane::Later);
    assert_eq!(scope, local_key);
    apply(
        &mut s,
        std::slice::from_ref(&scope),
        Disposition::Settled(10),
        &mut tx,
    );
    assert_eq!(layout(&s).tasks[&scope].lane, Lane::Settled);
    s.bind_thread(project, "sent".into());
    assert!(!s.prefs.tasks.items.contains_key(&scope));
    started(&mut s, project);
    assert_eq!(layout(&s).tasks["thread:sent"].lane, Lane::Inbox);
}

#[test]
fn grouped_draft_follows_workspace_and_becomes_a_real_thread() {
    let mut s = State::new();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let root = session(&mut s, "root");
    create(&mut s, root, "协作".into());
    new_member(&mut s, 1, &mut tx);
    let draft = s.sessions.active;
    assert_eq!(key_for(&s, draft), key_for(&s, root));
    s.sessions[draft].input.draft.text.insert("hello");
    s.switch_workspace(
        "D:/Other".into(),
        crate::chat::WorkspaceKind::Project,
        &mut tx,
    );
    let dest = s.sessions.active;
    assert_eq!(dest, draft);
    assert_eq!(key_for(&s, dest), key_for(&s, root));
    s.bind_thread(dest, "new-member".into());
    assert_eq!(layout(&s).tasks["group:1"].members.len(), 2);
    assert_eq!(s.prefs.tasks.group("thread:new-member"), Some(1));
    assert_eq!(s.prefs.tasks.members.len(), 2);
    crate::sidebar::notify(&mut s, "thread/deleted", &json!({"threadId":"root"}));
    assert_eq!(layout(&s).tasks["group:1"].members, vec![dest]);
    crate::sidebar::notify(&mut s, "thread/deleted", &json!({"threadId":"new-member"}));
    assert_eq!(s.prefs.tasks.groups[&1], "协作");
    assert!(layout(&s).tasks["group:1"].members.is_empty());
}

#[test]
fn choosing_a_project_before_typing_keeps_the_conversation_in_its_task() {
    let mut s = State::new();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let root = session(&mut s, "root");
    create(&mut s, root, "协作".into());
    new_member(&mut s, 1, &mut tx);
    let original = s.sessions.active;

    s.switch_workspace(
        "D:/Other".into(),
        crate::chat::WorkspaceKind::Project,
        &mut tx,
    );
    let dest = s.sessions.active;
    assert_eq!(dest, original);
    s.sessions[dest].input.draft.text.insert("检查配置");
    s.bind_thread(dest, "new-member".into());
    let key = key_for(&s, root);
    assert_eq!(layout(&s).tasks[&key].members, [root, dest]);
    apply(&mut s, &[key], Disposition::Settled(10), &mut tx);
    assert_eq!(layout(&s).visible_chats().count(), 0);
}

#[test]
fn switching_to_an_empty_draft_in_another_task_keeps_both_drafts_separate() {
    let mut s = State::new();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let first = session(&mut s, "first");
    s.register(&json!({"id":"second","cwd":"D:/Other","projectId":"other"}));
    let second = s.sessions.threads["second"];
    create(&mut s, first, "设计".into());
    create(&mut s, second, "验收".into());
    new_member(&mut s, 2, &mut tx);
    let target = s.sessions.active;
    new_member(&mut s, 1, &mut tx);
    let source = s.sessions.active;
    s.sessions[source].input.draft.text.insert("设计稿");

    s.switch_workspace(
        "D:/Other".into(),
        crate::chat::WorkspaceKind::Project,
        &mut tx,
    );
    assert_eq!(s.sessions.active, source);
    assert!(s.sessions[target].input.draft.empty());
    assert_eq!(s.sessions[source].input.draft.text.text, "设计稿");
    assert_eq!(key_for(&s, source), key_for(&s, first));
    assert_eq!(key_for(&s, target), key_for(&s, second));
}

#[test]
fn reopening_a_settled_thread_and_enqueuing_its_draft_commit_together() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("drafts.sqlite3");
    let open = || {
        let mut s = State::new();
        s.open_store(&file, std::sync::Arc::new(|| {})).unwrap();
        let id = session(&mut s, "existing");
        s.sessions.active = id;
        s.load_draft(id).unwrap();
        s
    };
    let mut tx = Tx::default();
    let mut s = open();
    set_task_mode(&mut s, 1, &mut tx);
    let key = s.current().scope();
    s.sessions.current_mut().input.draft.text.insert("跟进");
    s.draft_edited(&mut tx);
    apply(
        &mut s,
        std::slice::from_ref(&key),
        Disposition::Settled(10),
        &mut tx,
    );
    s.close_drafts();

    let db = rusqlite::Connection::open(&file).unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail_enqueue BEFORE INSERT ON queued_messages
         BEGIN SELECT RAISE(ABORT,'stop'); END;",
    )
    .unwrap();
    let mut s = open();
    assert_eq!(layout(&s).tasks[&key].lane, Lane::Settled);
    assert_eq!(s.current().input.draft.text.text, "跟进");
    s.sessions.current_mut().turn_state.id = Some("busy".into());
    s.submit(crate::chat::SendMode::Queue, &mut tx);
    s.close_drafts();
    assert!(s.notices.has_error());
    db.execute_batch("DROP TRIGGER fail_enqueue").unwrap();

    let mut s = open();
    assert_eq!(layout(&s).tasks[&key].lane, Lane::Settled);
    assert_eq!(s.current().input.draft.text.text, "跟进");
    assert!(s.current().outbox.queue.is_empty());
    s.sessions.current_mut().turn_state.id = Some("busy".into());
    s.submit(crate::chat::SendMode::Queue, &mut tx);
    s.close_drafts();
    let mut s = open();
    assert_eq!(layout(&s).tasks[&key].lane, Lane::Inbox);
    assert!(s.current().input.draft.empty());
    assert_eq!(s.current().outbox.queue[0].draft.text.text, "跟进");
    s.close_drafts();
}

#[test]
fn multiple_new_members_keep_separate_drafts_in_the_same_project_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("drafts.sqlite3");
    let mut s = State::new();
    s.open_store(&file, std::sync::Arc::new(|| {})).unwrap();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let a = session(&mut s, "root");
    create(&mut s, a, "工作".into());
    new_member(&mut s, 1, &mut tx);
    let first = s.sessions.active;
    s.sessions[first].input.draft.text.insert("设计稿");
    s.draft_edited(&mut tx);
    new_member(&mut s, 1, &mut tx);
    let second = s.sessions.active;
    assert_ne!(first, second);
    s.sessions[second].input.draft.text.insert("验证稿");
    s.draft_edited(&mut tx);
    new_member(&mut s, 1, &mut tx);
    let blank = s.current().scope();
    s.switch_workspace(
        "D:/Changed".into(),
        crate::chat::WorkspaceKind::Project,
        &mut tx,
    );
    s.close_drafts();
    let mut s = State::new();
    s.open_store(&file, std::sync::Arc::new(|| {})).unwrap();
    session(&mut s, "root");
    let tasks = layout(&s);
    let task = &tasks.tasks["group:1"];
    assert_eq!(task.members.len(), 4);
    assert_eq!(task.pending.drafts, 2);
    assert_eq!(s.prefs.tasks.group(&blank), Some(1));
    let empty = task
        .members
        .iter()
        .copied()
        .find(|&id| s.sessions[id].scope() == blank)
        .unwrap();
    assert_eq!(
        s.sessions[empty].workspace.project,
        std::path::Path::new("D:/Changed")
    );
    for title in ["设计稿", "验证稿"] {
        let id = task
            .members
            .iter()
            .copied()
            .find(|&id| s.local_title(id) == title)
            .unwrap();
        s.select(id, &mut tx);
        assert_eq!(s.current().input.draft.text.text, title);
    }
    s.close_drafts();
}
