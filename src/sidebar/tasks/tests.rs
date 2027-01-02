use super::*;
use serde_json::json;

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
fn local_reminder_returns_to_the_draft_and_expires_when_cleared() {
    let mut s = State::new();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let original = s.sessions.active;
    s.new_chat(&mut tx);
    let local = s.sessions.active;
    let local_key = s.current().scope();
    s.sessions[local].input.draft.text.insert("留到明天");
    s.draft_edited(&mut tx);
    apply(
        &mut s,
        std::slice::from_ref(&local_key),
        Disposition::Later(Some(30)),
        &mut tx,
    );
    s.select(original, &mut tx);
    assert!(reminders::tick(&mut s, &mut tx, 30));
    let order = s.prefs.tasks.item(&local_key).order.unwrap();
    open_draft_reminder(&mut s, order, &mut tx);
    assert_eq!(s.sessions.active, local);
    assert_eq!(s.current().input.draft.text.text, "留到明天");
    apply(
        &mut s,
        std::slice::from_ref(&local_key),
        Disposition::Settled(31),
        &mut tx,
    );
    s.sessions[local].input.draft.text = TextEdit::default();
    s.draft_edited(&mut tx);
    assert!(!s.prefs.tasks.items.contains_key(&local_key));
    s.sessions[local].input.draft.text.insert("下一个需求");
    s.draft_edited(&mut tx);
    s.select(original, &mut tx);
    open_draft_reminder(&mut s, order, &mut tx);
    assert_eq!(s.sessions.active, original);
    assert_eq!(layout(&s).tasks[&local_key].lane, Lane::Inbox);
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
    super::super::notify(&mut s, "thread/deleted", &json!({"threadId":"root"}));
    assert_eq!(layout(&s).tasks["group:1"].members, vec![dest]);
    super::super::notify(&mut s, "thread/deleted", &json!({"threadId":"new-member"}));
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
fn snooze_survives_background_start_and_wakes_on_subagent_request() {
    let mut s = State::new();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let id = session(&mut s, "root");
    let key = key_for(&s, id);
    s.register(&json!({"id":"child","parentThreadId":"root","updatedAt":1}));
    let child = s.sessions.threads["child"];
    apply(
        &mut s,
        std::slice::from_ref(&key),
        Disposition::Later(Some(3600)),
        &mut tx,
    );
    super::super::notify(&mut s, "turn/started", &json!({"threadId":"child"}));
    reminders::tick(&mut s, &mut tx, 1);
    assert_eq!(layout(&s).tasks[&key].lane, Lane::Later);
    crate::requests::receive(
        &mut s,
        child,
        &json!(1),
        "item/commandExecution/requestApproval",
        &json!({}),
    );
    reminders::tick(&mut s, &mut tx, 2);
    let entries = layout(&s);
    assert_eq!(entries.tasks[&key].lane, Lane::Inbox);
    assert_eq!(entries.tasks[&key].target, Some(child));
    assert_eq!(entries.tasks.len(), 1);
    assert!(s.nav.tasks.deadline.is_none());
}

#[test]
fn archived_singleton_cancels_reminder_and_custom_time_must_be_future() {
    let mut s = State::new();
    let mut tx = Tx::default();
    let id = session(&mut s, "a");
    let key = key_for(&s, id);
    let time = custom_time("2038-05-04 10:30", 0).unwrap();
    assert!(custom_time("2038-05-04 10:30", time).is_err());
    assert!(custom_time("2038-02-31 13:15", 0).is_err());
    apply(
        &mut s,
        std::slice::from_ref(&key),
        Disposition::Later(Some(time)),
        &mut tx,
    );
    reminders::tick(&mut s, &mut tx, 1);
    assert_eq!(s.nav.tasks.deadline, Some(time));
    super::super::notify(&mut s, "thread/archived", &json!({"threadId":"a"}));
    reminders::tick(&mut s, &mut tx, time);
    assert!(s.nav.tasks.deadline.is_none());
    assert!(!s.prefs.tasks.item(&key).reminded);
}

#[test]
fn overdue_group_wakes_once_after_restart_and_snoozed_work_keeps_running() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("drafts.sqlite3");
    let mut s = State::new();
    s.open_store(&file, std::sync::Arc::new(|| {})).unwrap();
    let mut tx = Tx::default();
    let a = session(&mut s, "remind");
    let b = session(&mut s, "keep-running");
    set_task_mode(&mut s, 1, &mut tx);
    create(&mut s, a, "修复".into());
    assign(&mut s, b, Some(1));
    s.sessions[b].meta.status = "active".into();
    let key = key_for(&s, a);
    apply(
        &mut s,
        std::slice::from_ref(&key),
        Disposition::Later(Some(30)),
        &mut tx,
    );
    reminders::tick(&mut s, &mut tx, 15);
    assert_eq!(layout(&s).tasks[&key].lane, Lane::Later);
    s.close_drafts();
    let mut restored = State::new();
    assert!(
        serde_json::to_value(&s.prefs)
            .unwrap()
            .get("tasks")
            .is_none()
    );
    restored
        .open_store(&file, std::sync::Arc::new(|| {}))
        .unwrap();
    assert!(restored.prefs.tasks.enabled);
    restored.nav.invalidate();
    assert!(reminders::tick(&mut restored, &mut tx, 31));
    let b = session(&mut restored, "keep-running");
    restored.sessions[b].meta.status = "active".into();
    session(&mut restored, "remind");
    assert!(!reminders::tick(&mut restored, &mut tx, 32));
    let tasks = layout(&restored);
    assert_eq!(tasks.tasks[&key].members.len(), 2);
    assert_eq!(tasks.tasks[&key].lane, Lane::Inbox);
    assert!(tasks.tasks[&key].item.reminded);
    restored.close_drafts();
}

#[test]
fn menu_groups_threads_and_snoozes_them_together() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        new_session(s, "a");
        new_session(s, "b");
    });
    rt.frame(0.05);
    let a = rt.state.sessions.threads["a"];
    let b = rt.state.sessions.threads["b"];
    for key in [
        format!("chat-menu-{a}"),
        "task-move".into(),
        "task-new-group".into(),
        "task-save".into(),
        format!("chat-menu-{b}"),
        "task-move".into(),
        "task-join-1".into(),
        "task-menu-1".into(),
        "task-snooze".into(),
        "task-indefinite".into(),
    ] {
        rt.settle_all();
        rt.frame(0.05);
        assert!(rt.find(&key).is_some(), "missing {key}");
        rt.click(&key);
        rt.frame(0.05);
    }
    let data = layout(&rt.state);
    assert_eq!(data.tasks["group:1"].members.len(), 2);
    assert_eq!(data.tasks["group:1"].lane, Lane::Later);
}

#[test]
fn switch_and_combine_from_settings_and_batch_bar() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, _| {
        s.prefs.project_view = true;
        s.panel.tab = crate::config::Tab::Appearance;
        s.settings = true;
        s.panel.search = TextEdit::new("侧边栏模式");
        session(s, "a");
        session(s, "b");
    });
    rt.frame(0.05);
    rt.click("sidebar-tasks");
    rt.frame(0.05);
    assert!(rt.state.prefs.tasks.enabled);
    rt.update(|s, _| s.toggle_settings());
    assert_eq!(layout(&rt.state).visible_chats().count(), 0);
    for key in [
        "task-heading-Settled",
        "finish-thread:a",
        "finish-thread:b",
        "task-batch",
        "choose-thread:a",
        "choose-thread:b",
        "task-combine",
    ] {
        rt.frame(0.05);
        rt.settle_all();
        rt.frame(0.05);
        rt.click(key);
    }
    rt.frame(0.05);
    rt.paste("周报");
    rt.frame(0.05);
    rt.click("task-save");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).tasks["group:1"].members.len(), 2);
    assert_eq!(rt.state.prefs.tasks.groups[&1], "周报");
    rt.click("group-toggle-1");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).visible_chats().count(), 0);
    rt.click("group-toggle-1");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).visible_chats().count(), 2);
    rt.update(|s, tx| set_task_mode(s, 0, tx));
    rt.frame(0.05);
    assert!(rt.state.prefs.project_view);
    assert!(rt.find("nav-projects").is_some());
    rt.update(|s, tx| set_task_mode(s, 1, tx));
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).tasks["group:1"].members.len(), 2);
}

#[test]
fn expanding_settled_uses_the_whole_history_and_scrolls_with_inbox() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        new_session(s, "current");
        for i in 0..80 {
            session(s, &format!("old-{i:02}"));
        }
    });
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.05);
    let [_, top, _, height] = rt.presented("history").unwrap().0;
    let (_, collapsed) = rt.find("task-heading-Settled").unwrap();
    assert!(collapsed > top + height - 50., "{collapsed} {top} {height}");
    rt.click("task-heading-Settled");
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.05);
    let (x, expanded) = rt.find("task-heading-Settled").unwrap();
    assert!(expanded < top + 150.);
    rt.wheel(x, expanded + 90., -240.);
    rt.frame(0.05);
    assert!(rt.scroll_offset_f64("history").unwrap().1 > 100.);
    rt.update(|_, tx| tx.scroll_to_bottom_instant("history"));
    rt.frame(0.05);
    rt.click("finish-thread:old-79");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).tasks["thread:old-79"].lane, Lane::Inbox);
}

#[test]
fn drag_and_quick_actions_work_across_shelves() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        new_session(s, "a");
        new_session(s, "b");
    });
    rt.frame(0.05);
    let (x, y) = rt.find("drag-thread:b").unwrap();
    let (_, destination) = rt.find("drag-thread:a").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x, destination);
    rt.pointer_up(x, destination);
    rt.frame(0.05);
    let tasks = layout(&rt.state);
    assert!(tasks.tasks["thread:b"].rank > tasks.tasks["thread:a"].rank);
    rt.settle_all();
    rt.frame(0.05);
    rt.click("finish-thread:b");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).tasks["thread:b"].lane, Lane::Settled);
    rt.click("task-heading-Settled");
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.05);
    rt.click("finish-thread:b");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).tasks["thread:b"].lane, Lane::Inbox);
}

#[test]
fn search_cycles_across_status_groups_and_opens_the_selected_task() {
    use rune::{Key, KeyEvent, Mods};
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        let member = new_session(s, "member");
        create(s, member, "交付项目".into());
        toggle_pin(s, group_key(1));
        s.prefs.tasks.collapsed.insert(1);
        new_session(s, "交付-1");
        new_session(s, "交付-2");
        let running = new_session(s, "交付-3");
        s.sessions[running].meta.status = "active".into();
        new_session(s, "other");
        apply(s, &["thread:other".into()], Disposition::Later(None), tx);
        session(s, "交付-4");
    });
    rt.frame(0.05);
    rt.click("search-threads");
    rt.paste("交付");
    rt.frame(0.05);
    let back = KeyEvent {
        key: Key::Tab,
        mods: Mods::SHIFT,
    };
    for (event, expected) in [
        (Key::Tab.into(), "交付-1"),
        (Key::Down.into(), "交付-2"),
        (back.clone(), "交付项目"),
        (back, "交付-4"),
        (Key::Up.into(), "交付-3"),
        (Key::Tab.into(), "交付-4"),
        (Key::Tab.into(), "交付项目"),
    ] {
        rt.key(event);
        rt.frame(0.05);
        assert_eq!(rt.presented_focus_key(), Some("search-threads"));
        let s = &rt.state;
        let index = s.nav.tasks.cursor.index().unwrap();
        let title = match &layout(s).rows[index] {
            list::Row::Group(key, _) => {
                s.prefs.tasks.groups[&layout(s).tasks[key].group.unwrap()].clone()
            }
            list::Row::Chat(row) => s.sessions[row.id].title(),
            _ => panic!("expected a selectable search result"),
        };
        assert_eq!(title, expected);
    }
    rt.key(Key::Enter.into());
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));
    assert!(rt.state.prefs.tasks.collapsed.contains(&1));
    assert!(rt.state.prefs.tasks.expanded.is_empty());
}

#[test]
fn search_can_still_open_full_text_after_a_group_jump() {
    use rune::{Key, KeyEvent, Mods};
    let mut rt = crate::app().headless_runtime((980., 650.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        new_session(s, "topic");
    });
    rt.frame(0.05);
    rt.click("search-threads");
    rt.paste("top");
    rt.frame(0.05);
    rt.key(Key::Tab.into());
    rt.frame(0.05);
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::SHIFT,
    });
    rt.frame(0.05);
    assert!(
        requests
            .try_iter()
            .any(|r| r["method"] == "thread/search/stream" && r["params"]["searchTerm"] == "top")
    );
}

#[test]
fn search_reveals_offscreen_results_and_tracks_them_across_updates() {
    use rune::Key;
    let mut rt = crate::app().headless_runtime((980., 650.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        s.sessions.cursor = Some("older".into());
        for i in 0..80 {
            new_session(s, &format!("hit-{i}"));
        }
        session(s, "hit-old");
    });
    rt.frame(0.05);
    rt.click("search-threads");
    rt.paste("hit");
    rt.frame(0.05);
    rt.key(Key::Tab.into());
    rt.frame(0.05);
    assert!(rt.scroll_offset_f64("history").unwrap().1 > 3000.);
    assert!(!requests.try_iter().any(|r| r["method"] == "thread/list"));
    rt.key(Key::Tab.into());
    rt.frame(0.05);
    assert_eq!(rt.scroll_offset_f64("history").unwrap().1, 0.);
    rt.key(Key::Tab.into());
    rt.frame(0.05);
    rt.update(|s, _| {
        new_session(s, "hit-new");
    });
    rt.frame(0.05);
    rt.key(Key::Enter.into());
    rt.frame(0.05);
    assert_eq!(rt.state.current().title(), "hit-old");
}

#[test]
fn completing_the_active_group_keeps_it_searchable_but_hides_it_in_the_inbox_until_undo() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        let a = session(s, "a");
        let b = session(s, "b");
        s.sessions[a].workspace.branch = "main".into();
        s.sessions[b].workspace.branch = "feature/checkout".into();
        s.sessions.active = a;
        create(s, a, "交付".into());
        assign(s, b, Some(1));
        toggle_pin(s, group_key(1));
        s.prefs.tasks.expanded.insert(Lane::Settled);
        s.nav.query = TextEdit::new("feature/checkout");
    });
    rt.frame(0.05);
    let active = rt.state.sessions.active;
    assert_eq!(layout(&rt.state).visible_chats().count(), 2);
    rt.click("finish-group:1");
    rt.frame(0.05);
    assert_eq!(rt.state.sessions.active, active);
    assert_eq!(layout(&rt.state).tasks["group:1"].lane, Lane::Settled);
    assert_eq!(layout(&rt.state).visible_chats().count(), 2);
    rt.click("clear-threads");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).visible_chats().count(), 0);
    rt.click("undo-completion");
    rt.frame(0.05);
    let restored = layout(&rt.state);
    assert_eq!(restored.tasks["group:1"].lane, Lane::Pinned);
    assert_eq!(restored.visible_chats().count(), 2);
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
fn search_opens_hidden_members_and_keeps_current_when_collapsed() {
    let mut s = State::new();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let a = session(&mut s, "a");
    let b = session(&mut s, "b");
    s.sessions.active = a;
    create(&mut s, a, "交付".into());
    assign(&mut s, b, Some(1));
    s.prefs.tasks.collapsed.insert(1);
    apply(&mut s, &[group_key(1)], Disposition::Later(None), &mut tx);
    assert_eq!(layout(&s).visible_chats().collect::<Vec<_>>(), [a]);
    s.nav.query = TextEdit::new("交付");
    s.nav.invalidate();
    assert_eq!(layout(&s).visible_chats().collect::<Vec<_>>(), [a, b]);
    assert!(s.prefs.tasks.collapsed.contains(&1));
    assert_eq!(layout(&s).tasks["group:1"].lane, Lane::Later);
}

fn session(s: &mut State, name: &str) -> ChatId {
    session_at(s, name, 1)
}

fn new_session(s: &mut State, name: &str) -> ChatId {
    session_at(s, name, s.prefs.tasks.first_enabled_at.unwrap() + 1)
}

fn session_at(s: &mut State, name: &str, updated: i64) -> ChatId {
    s.register(&json!({"id":name,"name":name,"cwd":"D:/Ciel","updatedAt":updated}));
    s.sessions.threads[name]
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

#[test]
fn mode_toggle_aligns_activity_footer_and_project_management() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, _| {
        super::super::catalog::response(
            s,
            super::super::Request::Projects(0),
            &json!({"data":[{"id":"p1","name":"Alpha","roots":[{"path":"D:/Alpha"}]}]}),
        )
        .unwrap();
    });
    rt.frame(0.05);
    assert!(!rt.state.prefs.tasks.enabled);
    assert!(rt.find("sidebar-mode-toggle").is_some());
    assert!(rt.find("activity").is_some());

    // Toggle Classic -> Task from header button.
    rt.click("sidebar-mode-toggle");
    rt.frame(0.05);
    assert!(rt.state.prefs.tasks.enabled);
    assert!(rt.find("sidebar-mode-toggle").is_some());
    assert!(rt.find("activity").is_some());
    assert!(rt.find("user").is_some());
    assert!(rt.find("plugins").is_some());
    assert!(rt.find("archives").is_some());
    assert!(rt.find("task-settings").is_none());

    // Global Activity works directly in Task mode.
    rt.click("activity");
    rt.frame(0.05);
    assert_eq!(rt.state.menu, Some(crate::Menu::Activity));
    rt.key(rune::Key::Escape.into());
    rt.frame(0.05);
    assert_eq!(rt.state.menu, None);

    // Project menu in Task mode supports creating & managing multi-root projects.
    rt.click("task-projects");
    rt.frame(0.05);
    assert!(rt.find("task-new-multi-project").is_some());
    assert!(rt.find("task-manage-project-p1").is_some());
    rt.click("task-new-multi-project");
    rt.frame(0.05);
    assert!(rt.find("project-form-name").is_some());
    rt.key(rune::Key::Escape.into());
    rt.frame(0.05);

    rt.click("task-projects");
    rt.frame(0.05);
    rt.click("task-manage-project-p1");
    rt.frame(0.05);
    assert_eq!(rt.state.nav.menu.project.project_id.as_deref(), Some("p1"));
    assert_eq!(rt.state.nav.menu.project.name.text, "Alpha");
    rt.key(rune::Key::Escape.into());
    rt.frame(0.05);

    // Toggle Task -> Classic from header button.
    rt.click("sidebar-mode-toggle");
    rt.frame(0.05);
    assert!(!rt.state.prefs.tasks.enabled);
    assert!(rt.find("nav-recent").is_some());
}

#[test]
fn first_enable_intro_banner_can_expand_settled_or_dismiss() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, _| {
        session(s, "old-chat");
    });
    rt.frame(0.05);
    rt.click("sidebar-mode-toggle");
    rt.frame(0.05);
    assert!(rt.find("task-intro-banner").is_some());
    assert!(rt.find("task-intro-expand").is_some());
    assert!(rt.find("task-intro-dismiss").is_some());

    // One-click expand reveals settled chats and dismisses the banner.
    rt.click("task-intro-expand");
    rt.frame(0.05);
    assert!(rt.state.prefs.tasks.expanded.contains(&Lane::Settled));
    assert!(rt.state.prefs.tasks.intro_dismissed);
    assert!(rt.find("task-intro-banner").is_none());

    // Dismissing without expanding keeps Settled collapsed.
    let mut rt2 = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests2 = crate::test_support::connect(&mut rt2.state);
    rt2.update(|s, _| {
        session(s, "old-chat");
    });
    rt2.frame(0.05);
    rt2.click("sidebar-mode-toggle");
    rt2.frame(0.05);
    assert!(rt2.find("task-intro-banner").is_some());
    rt2.click("task-intro-dismiss");
    rt2.frame(0.05);
    assert!(!rt2.state.prefs.tasks.expanded.contains(&Lane::Settled));
    assert!(rt2.state.prefs.tasks.intro_dismissed);
    assert!(rt2.find("task-intro-banner").is_none());
}

#[test]
fn task_detail_inline_title_edit_non_blocking_todos_and_single_step_unlink() {
    use rune::Key;
    let mut rt = crate::app().headless_runtime((1180., 900.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        let parent = new_session(s, "parent");
        s.register(&json!({"id":"child","parentThreadId":"parent","name":"子任务","updatedAt":s.prefs.tasks.first_enabled_at.unwrap() + 2}));
        create(s, parent, "原标题".into());
    });
    let parent = rt.state.sessions.threads["parent"];
    let child = rt.state.sessions.threads["child"];
    rt.frame(0.05);
    rt.click("group-open-1");
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));

    // Inline title edit: Esc cancels without closing task page.
    rt.click("task-title-edit");
    rt.frame(0.05);
    assert!(rt.find("task-title-input").is_some());
    rt.paste("临时标题");
    rt.frame(0.05);
    rt.key(Key::Escape.into());
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));
    assert_eq!(rt.state.prefs.tasks.groups[&1], "原标题");
    assert!(rt.find("task-title-input").is_none());

    // Inline title edit: Enter saves.
    rt.click("task-title-edit");
    rt.frame(0.05);
    rt.paste("新标题");
    rt.frame(0.05);
    rt.key(Key::Enter.into());
    rt.frame(0.05);
    assert_eq!(rt.state.prefs.tasks.groups[&1], "新标题");
    assert!(rt.find("task-title-input").is_none());

    // Add two todos, then leave draft text in bottom add box.
    rt.click("task-todo");
    for item in ["第一项", "第二项"] {
        rt.paste(item);
        rt.frame(0.05);
        rt.key(Key::Enter.into());
        rt.frame(0.05);
    }
    rt.paste("草稿待办");
    rt.frame(0.05);

    // Editing an existing todo stays enabled even with text in the add box, and can switch rows.
    rt.click("todo-edit-0");
    rt.frame(0.05);
    assert!(rt.find("task-todo-edit").is_some());
    rt.click("todo-edit-1");
    rt.frame(0.05);
    rt.paste("第二项已修改");
    rt.frame(0.05);
    rt.key(Key::Enter.into());
    rt.frame(0.05);
    assert!(rt.state.prefs.tasks.task_text(1).contains("第二项已修改"));
    // Cancel inline edit with Esc does not close the task page.
    rt.click("todo-edit-0");
    rt.frame(0.05);
    rt.key(Key::Escape.into());
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));
    assert!(rt.find("task-todo-edit").is_none());
    // Bottom add-todo box kept its draft text untouched!
    rt.click("todo-save");
    rt.frame(0.05);
    assert!(rt.state.prefs.tasks.task_text(1).contains("草稿待办"));

    // Single-step unlink removes direct member without closing page; subagent has no unlink button.
    assert!(rt.find(&format!("task-unlink-{parent}")).is_some());
    assert!(rt.find(&format!("task-unlink-{child}")).is_none());
    rt.click(&format!("task-unlink-{parent}"));
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));
    assert!(layout(&rt.state).tasks["group:1"].members.is_empty());
    assert!(!rt.state.sessions[parent].meta.deleted);
}

#[test]
fn drag_reorder_shows_directional_edge_indicator() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        new_session(s, "a");
        new_session(s, "b");
    });
    rt.frame(0.05);
    let (bx, by) = rt.find("drag-thread:b").unwrap();
    let (ax, ay) = rt.find("drag-thread:a").unwrap();

    // Drag upward (b -> a) shows top edge indicator.
    rt.pointer_down(bx, by);
    rt.pointer_move(bx, ay);
    rt.frame(0.05);
    assert!(rt.find("drag-indicator-top").is_some());
    assert!(rt.find("drag-indicator-bottom").is_none());
    rt.pointer_up(bx, ay);
    rt.frame(0.05);
    assert!(rt.find("drag-indicator-top").is_none());

    // Now b is above a; drag downward (b -> a) shows bottom edge indicator.
    let (bx, by) = rt.find("drag-thread:b").unwrap();
    let (_, ay) = rt.find("drag-thread:a").unwrap();
    rt.pointer_down(bx, by);
    rt.pointer_move(ax, ay);
    rt.frame(0.05);
    assert!(rt.find("drag-indicator-bottom").is_some());
    assert!(rt.find("drag-indicator-top").is_none());
    rt.pointer_up(ax, ay);
    rt.frame(0.05);
    assert!(rt.find("drag-indicator-bottom").is_none());
}
