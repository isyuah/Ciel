use super::*;
use serde_json::json;

#[test]
fn nested_approval_is_one_conversation_and_opens_the_requesting_agent() {
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, _| {
        s.register(&json!({"id":"leaf","parentThreadId":"middle","agentNickname":"Euler"}));
        s.register(&json!({"id":"middle","attachedToThreadId":"root"}));
        s.register(&json!({"id":"root","name":"Parent","status":{"type":"active"}}));
        s.register(&json!({"id":"other","status":{"type":"systemError"},"updatedAt":99}));
        for i in 1..20 {
            s.register(&json!({"id":format!("agent-{i}"),"parentThreadId":"root","status":{"type":"active"}}));
        }
        let leaf = s.sessions.threads["leaf"];
        s.sessions[leaf].history.loaded = true;
        sync::receipt(s, &json!("leaf"), &json!({"revision":"r1","firstUnread":{"type":"threadStart"}}));
        crate::requests::receive(
            s,
            leaf,
            &json!(1),
            "item/commandExecution/requestApproval",
            &json!({"threadId":"leaf","command":"cargo check"}),
        );
        s.nav.query = rune::TextEdit::new("no match");
    });
    rt.frame(0.);
    rt.click("activity");
    rt.frame(0.05);
    let leaf = rt.state.sessions.threads["leaf"];
    let root = rt.state.sessions.threads["root"];
    let feed = Snapshot::get(&rt.state);
    let rows = feed.rows(&rt.state.nav.inbox);
    assert_eq!(feed.count, 2);
    assert_eq!(feed.priority, Status::Approval);
    assert_eq!(rows.entries.len(), 2);
    assert_eq!(rows.entries[0].id, root);
    let agents = rows.entries[0].agents.unwrap();
    assert_eq!((agents.count, agents.unread), (20, 1));
    assert!(rt.find(&format!("activity-target-{leaf}")).is_none());

    rt.click(&format!("activity-expand-{root}"));
    rt.frame(0.05);
    assert!(rt.find(&format!("activity-target-{leaf}")).is_some());
    rt.click(&format!("activity-mark-{leaf}"));
    rt.frame(0.05);
    assert!(
        requests
            .try_iter()
            .any(|r| r["method"] == "thread/readState/update"
                && r["params"]["threadId"] == "leaf"
                && r["params"]["operation"]["type"] == "read"
                && r["params"]["expectedRevision"] == "r1")
    );
    assert_eq!(rt.state.menu, Some(Menu::Activity));
    rt.click(&format!("activity-expand-{root}"));
    rt.frame(0.05);
    assert!(rt.find(&format!("activity-target-{leaf}")).is_none());
    rt.click(&format!("activity-target-{root}"));
    assert_eq!(rt.state.sessions.active, leaf);
    assert!(crate::requests::visible(&rt.state));
    assert_eq!(rt.state.menu, None);
    assert_eq!(rt.state.nav.query.text, "no match");
}

#[test]
fn completion_and_read_receipts_keep_open_rows_stable_until_reopen() {
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    rt.update(|s, _| {
        s.register(&json!({"id":"parent"}));
        s.register(&json!({"id":"child","parentThreadId":"parent","status":{"type":"active"}}));
        s.register(&json!({"id":"result"}));
        let result = s.sessions.threads["result"];
        s.sessions[result].meta.unread = true;
        s.sessions.active = result;
    });
    let parent = rt.state.sessions.threads["parent"];
    let child = rt.state.sessions.threads["child"];
    let result = rt.state.sessions.threads["result"];
    rt.frame(0.05);
    rt.click("activity");
    rt.frame(0.05);
    rt.click(&format!("activity-expand-{parent}"));
    rt.frame(0.05);
    let items = |s: &State| {
        Snapshot::get(s)
            .rows(&s.nav.inbox)
            .entries
            .iter()
            .map(|e| (e.id, e.status))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        items(&rt.state),
        [
            (parent, Status::Running),
            (child, Status::Running),
            (result, Status::Unread)
        ]
    );
    rt.update(|s, _| {
        s.sessions[child].meta.status = "idle".into();
        sync::notify(s, "thread/status/changed", &json!({"threadId":"child"}));
    });
    rt.frame(0.05);
    assert_eq!(
        items(&rt.state),
        [
            (parent, Status::Completed),
            (child, Status::Completed),
            (result, Status::Unread)
        ]
    );
    rt.update(|s, _| {
        sync::receipt(
            s,
            &json!("result"),
            &json!({"revision":"r2","firstUnread":null}),
        );
    });
    rt.frame(0.05);
    assert_eq!(Snapshot::get(&rt.state).count, 0);
    assert_eq!(items(&rt.state)[2], (result, Status::Read));
    rt.click("activity");
    rt.frame(0.05);
    rt.click("activity");
    rt.frame(0.05);
    assert_eq!(rt.state.sessions.active, result);
    assert!(rt.find("activity-empty").is_some());
}

#[test]
fn compaction_finishing_after_switching_threads_clears_activity() {
    let (mut s, _requests) = crate::test_support::connected();
    s.register(&json!({"id":"source"}));
    let source = s.sessions.threads["source"];
    let other = s.sessions.active;
    s.sessions.active = source;
    assert_eq!(Snapshot::get(&s).count, 0);
    s.compact();
    assert_eq!(Snapshot::get(&s).priority, Status::Compacting);
    s.sessions.active = other;
    assert_eq!(Snapshot::get(&s).count, 1);
    let params = json!({"threadId":"source", "turnId":"t1"});
    s.notification(source, "thread/compacted", &params);
    sync::notify(&mut s, "thread/compacted", &params);
    assert_eq!(Snapshot::get(&s).count, 0);
}

#[test]
fn missing_parent_and_cycles_keep_actionable_threads_reachable() {
    let mut s = State::new();
    s.register(&json!({"id":"leaf","parentThreadId":"late","status":{"type":"active","activeFlags":["waitingOnUserInput"]}}));
    s.register(&json!({"id":"a","parentThreadId":"b","status":{"type":"active"}}));
    s.register(&json!({"id":"b","parentThreadId":"a","status":{"type":"active"}}));
    let leaf = s.sessions.threads["leaf"];
    let feed = Snapshot::get(&s);
    assert_eq!(feed.count, 2);
    assert_eq!(feed.rows(&s.nav.inbox).entries[0].id, leaf);
    assert_eq!(feed.priority, Status::Input);
    s.register(&json!({"id":"late"}));
    let feed = Snapshot::get(&s);
    let rows = feed.rows(&s.nav.inbox);
    assert_eq!(rows.entries[0].id, s.sessions.threads["late"]);
    assert_eq!(rows.entries[0].target, leaf);
    assert_eq!(feed.count, 2);
}
