use super::*;

#[test]
fn activity_panel_keeps_viewed_chat_until_closed_and_preserves_recent_view() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, _| {
        s.register(&json!({"id":"t-idle","cwd":"D:/Work","name":"Idle Chat","updatedAt":1}));
        s.register(&json!({"id":"t-unread","cwd":"D:/Work","name":"Unread Chat","updatedAt":2}));
        s.register(&json!({"id":"t-live","cwd":"D:/Work","name":"Live Chat","updatedAt":3}));
        let unread_id = s.sessions.threads["t-unread"];
        let live_id = s.sessions.threads["t-live"];
        s.sessions[unread_id].meta.unread = true;
        s.sessions[unread_id].history.loaded = true;
        s.sessions[live_id].history.loaded = true;
        s.sessions[live_id].turn_state.id = Some("turn-1".into());
        s.sessions.active = live_id;
    });
    rt.frame(0.05);

    let idle_id = rt.state.sessions.threads["t-idle"];
    let unread_id = rt.state.sessions.threads["t-unread"];
    let live_id = rt.state.sessions.threads["t-live"];

    // Turn on Activity View while watching t-live.
    rt.click("activity");
    rt.frame(0.05);
    assert_eq!(rt.state.menu, Some(crate::Menu::Activity));
    assert!(rt.find(&format!("activity-target-{idle_id}")).is_none());
    assert!(rt.find(&format!("activity-target-{unread_id}")).is_some());
    assert!(rt.find(&format!("activity-target-{live_id}")).is_some());

    // Live chat finishes while user is watching it -> must stay visible instead of vanishing!
    rt.update(|s, _| {
        s.sessions[live_id].turn_state.id = None;
        sync::notify(
            s,
            "turn/completed",
            &json!({"threadId":"t-live","turn":{"id":"turn-1","status":"completed"}}),
        );
    });
    rt.frame(0.05);
    assert!(!rt.state.sessions[live_id].meta.unread);
    assert!(rt.find(&format!("activity-target-{live_id}")).is_some());

    // Opening a result closes the panel and leaves the recent list in place.
    rt.click(&format!("activity-target-{unread_id}"));
    rt.frame(0.05);
    assert_eq!(rt.state.sessions.active, unread_id);
    // Simulate server confirming read state cleared.
    rt.update(|s, _| {
        sync::notify(
            s,
            "thread/readState/changed",
            &json!({"threadId":"t-unread","readState":{"revision":"r2","firstUnread":null}}),
        );
    });
    rt.frame(0.05);
    assert!(!rt.state.sessions[unread_id].meta.unread);
    assert_eq!(rt.state.menu, None);
    assert!(rt.find(&format!("nav-{unread_id}")).is_some());
    assert!(rt.find(&format!("nav-{live_id}")).is_some());
}

#[test]
fn unread_only_clears_when_window_is_focused_and_loaded_and_startup_restore_preserves_unread() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, _| {
        s.register(&json!({"id":"t-bg","cwd":"D:/Work","name":"Background Task","updatedAt":10}));
        let id = s.sessions.threads["t-bg"];
        s.sessions[id].history.loaded = true;
        s.sessions[id].turn_state.id = Some("turn-1".into());
        s.sessions.active = id;
        // Simulate minimized / unfocused window when the turn completes.
        s.desktop.focused = Some(false);
        sync::receipt(
            s,
            &json!("t-bg"),
            &json!({"revision":"r1","firstUnread":null}),
        );
    });
    rt.frame(0.05);
    let _ = requests.try_iter().count();

    let id = rt.state.sessions.threads["t-bg"];
    rt.update(|s, _| {
        s.sessions[id].turn_state.id = None;
        sync::notify(
            s,
            "turn/completed",
            &json!({"threadId":"t-bg","turn":{"id":"turn-1","status":"completed"}}),
        );
        sync::notify(
            s,
            "thread/readState/changed",
            &json!({"threadId":"t-bg","readState":{"revision":"r2","firstUnread":{"type":"turn","turnId":"turn-1"}}}),
        );
    });
    rt.frame(0.05);
    assert!(rt.state.sessions[id].meta.unread);
    assert!(
        !requests
            .try_iter()
            .any(|r| r["method"] == "thread/readState/update"),
        "unfocused window must not clear unread on the server"
    );

    // Regaining focus while loaded marks it read.
    rt.update(|s, _| s.desktop.focused = Some(true));
    rt.frame(0.05);
    assert!(
        requests.try_iter().any(|r| {
            r["method"] == "thread/readState/update"
                && r["params"]["operation"]["type"] == "read"
                && r["params"]["expectedRevision"] == "r2"
        }),
        "regaining focus on a loaded unread chat should mark it read"
    );

    // Manual mark-unread while focused must NOT be auto-cleared on subsequent frames.
    rt.update(|s, _| {
        sync::mark(s, id, true);
        sync::notify(
            s,
            "thread/readState/changed",
            &json!({"threadId":"t-bg","readState":{"revision":"r3","firstUnread":{"type":"threadStart"}}}),
        );
    });
    rt.frame(0.05);
    let _ = requests.try_iter().count();
    rt.frame(0.05);
    assert!(rt.state.sessions[id].meta.unread);
    assert!(
        !requests
            .try_iter()
            .any(|r| r["method"] == "thread/readState/update"),
        "manual unread must stay unread while focus does not change"
    );

    // Startup restore of an unread last_thread must NOT auto-clear unread even if window starts focused.
    let mut restarted = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    let requests2 = crate::test_support::connect(&mut restarted.state);
    restarted.update(|s, _| {
        s.desktop.focused = Some(true);
        s.register(&json!({"id":"t-restored","cwd":"D:/Work","name":"Finished Before Restart","updatedAt":20}));
        sync::receipt(
            s,
            &json!("t-restored"),
            &json!({"revision":"r9","firstUnread":{"type":"turn","turnId":"turn-9"}}),
        );
        s.open_thread("t-restored");
        s.sessions.open_restoring = true;
    });
    restarted.frame(0.05);
    let restored_id = restarted.state.sessions.threads["t-restored"];
    assert_eq!(restarted.state.sessions.active, restored_id);
    // Turns finish loading -> still must remain unread because it was an automatic startup restore!
    restarted.update(|s, _| s.sessions[restored_id].history.loaded = true);
    restarted.frame(0.05);
    assert!(restarted.state.sessions[restored_id].meta.unread);
    assert!(
        !requests2
            .try_iter()
            .any(|r| r["method"] == "thread/readState/update"),
        "startup restore must keep unread visible for activity view"
    );

    // Explicitly clicking the chat in sidebar clears unread now that it's focused & loaded.
    restarted.click("activity");
    restarted.frame(0.05);
    assert!(
        restarted
            .find(&format!("activity-target-{restored_id}"))
            .is_some()
    );
    restarted.click(&format!("activity-target-{restored_id}"));
    restarted.frame(0.05);
    assert!(
        requests2.try_iter().any(|r| {
            r["method"] == "thread/readState/update" && r["params"]["operation"]["type"] == "read"
        }),
        "explicit user click on restored unread chat should mark it read"
    );
}
