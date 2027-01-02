use super::*;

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
    crate::sidebar::notify(&mut s, "turn/started", &json!({"threadId":"child"}));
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
    crate::sidebar::notify(&mut s, "thread/archived", &json!({"threadId":"a"}));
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
