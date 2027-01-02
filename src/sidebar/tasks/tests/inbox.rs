use super::*;

#[test]
fn first_enable_settles_idle_history_across_pages_and_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("drafts.sqlite3");
    let open = || {
        let mut s = State::new();
        s.open_store(&file, std::sync::Arc::new(|| {})).unwrap();
        s
    };
    let mut s = open();
    let mut tx = Tx::default();
    let old = session(&mut s, "old");
    s.sessions.active = old;
    set_task_mode(&mut s, 1, &mut tx);
    let cutoff = s.prefs.tasks.first_enabled_at.unwrap();
    selected(&mut s, old);
    assert_eq!(layout(&s).tasks["thread:old"].lane, Lane::Settled);
    assert_eq!(layout(&s).visible_chats().count(), 0);
    s.close_drafts();

    let mut s = open();
    set_task_mode(&mut s, 0, &mut tx);
    set_task_mode(&mut s, 1, &mut tx);
    assert_eq!(s.prefs.tasks.first_enabled_at, Some(cutoff));
    s.register(&json!({"id":"older-page", "updatedAt":cutoff}));
    s.register(&json!({"id":"new", "updatedAt":cutoff + 1}));
    let old = session(&mut s, "old");
    let entries = layout(&s);
    assert_eq!(entries.tasks["thread:older-page"].lane, Lane::Settled);
    assert_eq!(entries.tasks["thread:new"].lane, Lane::Inbox);
    assert!(s.prefs.tasks.items.is_empty());

    apply(
        &mut s,
        &["thread:older-page".into()],
        Disposition::Open,
        &mut tx,
    );
    s.sessions.active = old;
    s.sessions[old].turn_state.id = Some("busy".into());
    s.sessions[old].input.draft.text.insert("继续");
    s.submit(crate::chat::SendMode::Queue, &mut tx);
    s.close_drafts();

    let mut s = open();
    session(&mut s, "older-page");
    let old = session(&mut s, "old");
    s.load_draft(old).unwrap();
    assert_eq!(s.sessions[old].outbox.queue.len(), 1);
    s.remove_drafts(old);
    assert_eq!(layout(&s).tasks["thread:older-page"].lane, Lane::Inbox);
    assert_eq!(layout(&s).tasks["thread:old"].lane, Lane::Inbox);
    s.close_drafts();
}

#[test]
fn upgrade_records_the_cutoff_once_for_an_already_enabled_sidebar() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("drafts.sqlite3");
    let db = rusqlite::Connection::open(&file).unwrap();
    db.execute_batch("CREATE TABLE task_sidebar(id INTEGER PRIMARY KEY, body BLOB NOT NULL);")
        .unwrap();
    let prefs = json!({"enabled":true,"items":{"thread:pinned":{"pinned":true}}});
    db.execute(
        "INSERT INTO task_sidebar VALUES(1, ?1)",
        [serde_json::to_vec(&prefs).unwrap()],
    )
    .unwrap();
    let mut s = State::new();
    s.open_store(&file, std::sync::Arc::new(|| {})).unwrap();
    session(&mut s, "pinned");
    session(&mut s, "old");
    assert_eq!(layout(&s).tasks["thread:pinned"].lane, Lane::Pinned);
    assert_eq!(layout(&s).tasks["thread:old"].lane, Lane::Settled);
    s.close_drafts();

    let body: Vec<u8> = db
        .query_row("SELECT body FROM task_sidebar WHERE id=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    let stored = TaskPreferences::decode(&body).unwrap();
    assert!(stored.first_enabled_at.is_some());
    assert_eq!(stored.first_enabled_at, s.prefs.tasks.first_enabled_at);
}

#[test]
fn first_enable_preserves_work_and_pending_content_including_child_agents() {
    let mut s = State::new();
    let mut tx = Tx::default();
    let running = session(&mut s, "running");
    s.sessions[running].meta.status = "active".into();
    let draft = session(&mut s, "draft");
    s.sessions[draft].input.draft.text.insert("未发送");
    session(&mut s, "parent");
    s.register(&json!({"id":"child", "parentThreadId":"parent", "updatedAt":1}));
    let child = s.sessions.threads["child"];
    s.sessions[child].meta.status = "waitingOnApproval".into();
    set_task_mode(&mut s, 1, &mut tx);
    let entries = layout(&s);
    assert_eq!(entries.tasks["thread:running"].lane, Lane::Working);
    assert_eq!(entries.tasks["thread:draft"].lane, Lane::Inbox);
    assert_eq!(entries.tasks["thread:parent"].lane, Lane::Inbox);
    reminders::tick(&mut s, &mut tx, 1);
    s.sessions[running].meta.status.clear();
    s.nav.activity_changed();
    reminders::tick(&mut s, &mut tx, 2);
    assert_eq!(layout(&s).tasks["thread:running"].lane, Lane::Inbox);
}

#[test]
fn an_empty_group_can_be_completed_and_restored() {
    let mut s = State::new();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let local = s.sessions.active;
    create(&mut s, local, "空白事项".into());
    apply(&mut s, &[group_key(1)], Disposition::Settled(10), &mut tx);
    assert_eq!(layout(&s).tasks["group:1"].lane, Lane::Settled);
    assert!(layout(&s).tasks["group:1"].members.is_empty());
    undo_completion(&mut s, &mut tx);
    assert_eq!(s.prefs.tasks.groups[&1], "空白事项");
    assert_eq!(layout(&s).tasks["group:1"].members, [local]);
}

#[test]
fn completion_releases_only_empty_slots_and_undo_respects_reuse() {
    let mut s = State::new();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let a = session(&mut s, "root");
    create(&mut s, a, "工作".into());
    new_member(&mut s, 1, &mut tx);
    let draft = s.sessions.active;
    let keys = [group_key(1)];
    apply(&mut s, &keys, Disposition::Settled(10), &mut tx);
    assert_eq!(layout(&s).tasks[&keys[0]].members, [a]);
    undo_completion(&mut s, &mut tx);
    assert_eq!(key_for(&s, draft), keys[0]);
    apply(&mut s, &keys, Disposition::Settled(11), &mut tx);
    s.sessions[draft].input.draft.text.insert("其他工作");
    s.draft_edited(&mut tx);
    undo_completion(&mut s, &mut tx);
    assert_ne!(key_for(&s, draft), keys[0]);
    assign(&mut s, draft, Some(1));
    apply(&mut s, &keys, Disposition::Later(Some(90)), &mut tx);
    s.sessions[a].meta.status = "waitingOnUserInput".into();
    s.nav.activity_changed();
    reminders::tick(&mut s, &mut tx, 42);
    assert_eq!(layout(&s).tasks[&keys[0]].lane, Lane::Inbox);
    apply(&mut s, &keys, Disposition::Settled(43), &mut tx);
    assert_eq!(layout(&s).tasks[&keys[0]].lane, Lane::Inbox);
    assert_eq!(s.sessions[draft].input.draft.text.text, "其他工作");
}

#[test]
fn batch_selects_idle_conversations_in_the_current_results_and_allows_exceptions() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        new_session(s, "fix-a");
        new_session(s, "fix-b");
        new_session(s, "other");
        new_session(s, "fix-pinned");
        toggle_pin(s, "thread:fix-pinned".into());
        let draft = new_session(s, "fix-draft");
        s.sessions[draft].input.draft.text.insert("继续写");
        let group = new_session(s, "fix-group");
        create(s, group, "fix".into());
        s.nav.query = TextEdit::new("fix");
    });
    for key in ["task-batch", "task-select-idle"] {
        rt.frame(0.05);
        rt.click(key);
    }
    assert_eq!(
        rt.state.nav.tasks.selection,
        HashSet::from(["thread:fix-a".into(), "thread:fix-b".into()])
    );
    for key in ["choose-thread:fix-b", "task-batch-settle"] {
        rt.frame(0.05);
        rt.click(key);
    }
    let entries = layout(&rt.state);
    assert_eq!(entries.tasks["thread:fix-a"].lane, Lane::Settled);
    assert_eq!(entries.tasks["thread:fix-b"].lane, Lane::Inbox);
    rt.frame(0.05);
    rt.click("undo-completion");
    assert_eq!(layout(&rt.state).tasks["thread:fix-a"].lane, Lane::Inbox);
}

#[test]
fn batch_settlement_confirms_queued_messages_and_rechecks_activity() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        let parent = session(s, "parent");
        new_session(s, "other");
        s.register(&json!({"id":"agent","parentThreadId":"parent","updatedAt":1}));
        let agent = s.sessions.threads["agent"];
        s.sessions.active = agent;
        s.sessions[agent].turn_state.id = Some("busy".into());
        for text in ["检查登录", "验证配置"] {
            s.sessions[agent].input.draft.text.insert(text);
            s.submit(crate::chat::SendMode::Queue, tx);
        }
        s.sessions[agent].outbox.state.pause();
        s.sessions[agent].turn_state.id = None;
        s.sessions.active = parent;
        s.nav.activity_changed();
    });
    let click = |rt: &mut rune::Runtime<State>, key: &str| {
        rt.frame(0.05);
        rt.settle_all();
        rt.frame(0.05);
        assert!(rt.find(key).is_some(), "missing {key}");
        rt.click(key);
        rt.frame(0.05);
    };
    let agent = rt.state.sessions.threads["agent"];
    let other = rt.state.sessions.threads["other"];
    assert_eq!(layout(&rt.state).tasks["thread:parent"].pending.queued, 2);
    click(&mut rt, "finish-thread:parent");
    click(&mut rt, "task-queue-cancel");
    assert_eq!(layout(&rt.state).tasks["thread:parent"].lane, Lane::Inbox);
    for key in [
        "task-batch",
        "choose-thread:parent",
        "choose-thread:other",
        "task-batch-settle",
    ] {
        click(&mut rt, key);
    }
    rt.update(|s, _| {
        s.sessions[other].meta.status = "active".into();
        s.nav.activity_changed();
    });
    click(&mut rt, "task-queue-confirm");
    assert_eq!(layout(&rt.state).tasks["thread:parent"].lane, Lane::Inbox);
    rt.update(|s, _| {
        s.sessions[other].meta.status.clear();
        s.nav.activity_changed();
    });
    click(&mut rt, "task-batch-settle");
    click(&mut rt, "task-queue-confirm");
    for key in ["thread:parent", "thread:other"] {
        assert_eq!(layout(&rt.state).tasks[key].lane, Lane::Settled);
    }
    let outbox = &rt.state.sessions[agent].outbox;
    assert!(outbox.state.paused());
    assert_eq!(outbox.queue.len(), 2);
    assert_eq!(outbox.queue[0].draft.text.text, "检查登录");
    click(&mut rt, "undo-completion");
    assert_eq!(layout(&rt.state).tasks["thread:parent"].lane, Lane::Inbox);
}

#[test]
fn undo_batch_restores_reminders_and_respects_new_activity() {
    let mut s = State::new();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let a = session(&mut s, "a");
    let b = session(&mut s, "b");
    let keys = [key_for(&s, a), key_for(&s, b)];
    apply(&mut s, &keys, Disposition::Later(Some(100)), &mut tx);
    apply(&mut s, &keys, Disposition::Settled(50), &mut tx);
    resume(&mut s, a);
    undo_completion(&mut s, &mut tx);
    reminders::tick(&mut s, &mut tx, 60);
    assert_eq!(layout(&s).tasks[&keys[0]].lane, Lane::Inbox);
    assert_eq!(layout(&s).tasks[&keys[1]].lane, Lane::Later);
    assert_eq!(s.nav.tasks.deadline, Some(100));
}

#[test]
fn one_returning_task_moves_above_other_manually_sorted_tasks() {
    let mut s = State::new();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let a = new_session(&mut s, "a");
    let b = new_session(&mut s, "b");
    let c = session(&mut s, "c");
    layout(&s).reorder(&mut s, "thread:b", "thread:a");
    s.sessions[c].meta.status = "active".into();
    s.nav.activity_changed();
    reminders::tick(&mut s, &mut tx, 1);
    assert_eq!(layout(&s).visible_chats().collect::<Vec<_>>(), [b, a]);
    s.sessions[c].meta.status.clear();
    s.nav.activity_changed();
    reminders::tick(&mut s, &mut tx, 2);
    assert_eq!(layout(&s).visible_chats().collect::<Vec<_>>(), [c, b, a]);
}

#[test]
fn group_returns_to_inbox_on_approval_and_done_survives_reading() {
    let mut s = State::new();
    s.prefs.tasks.enabled = true;
    let mut tx = Tx::default();
    let a = session(&mut s, "a");
    let b = session(&mut s, "b");
    create(&mut s, a, "发行".into());
    assign(&mut s, b, Some(1));
    s.sessions[a].meta.status = "active".into();
    s.nav.activity_changed();
    reminders::tick(&mut s, &mut tx, 10);
    let key = key_for(&s, b);
    assert_eq!(layout(&s).tasks[&key].lane, Lane::Working);
    apply(
        &mut s,
        std::slice::from_ref(&key),
        Disposition::Later(None),
        &mut tx,
    );
    s.sessions[b].meta.status = "waitingOnApproval".into();
    s.nav.activity_changed();
    reminders::tick(&mut s, &mut tx, 12);
    assert_eq!(layout(&s).tasks[&key].lane, Lane::Inbox);
    assert_eq!(layout(&s).tasks[&key].target, Some(b));
    s.sessions[a].meta.status.clear();
    s.sessions[b].meta.status.clear();
    s.sessions[a].meta.unread = true;
    s.nav.activity_changed();
    reminders::tick(&mut s, &mut tx, 13);
    s.sessions[a].meta.unread = false;
    s.nav.activity_changed();
    assert_eq!(layout(&s).tasks[&key].lane, Lane::Inbox);
    apply(
        &mut s,
        std::slice::from_ref(&key),
        Disposition::Settled(14),
        &mut tx,
    );
    assert_eq!(layout(&s).tasks[&key].lane, Lane::Settled);
    resume(&mut s, b);
    assert_eq!(layout(&s).tasks[&key].lane, Lane::Inbox);
}
