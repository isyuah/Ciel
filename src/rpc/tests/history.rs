use super::*;
use crate::history_actions::HistoryAction;

#[test]
fn delete_tracks_the_target_until_confirmation_and_restores_the_draft_on_failure() {
    let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    for thread in ["target", "other"] {
        rt.state.register(&json!({"id":thread,"name":thread}));
        let id = rt.state.sessions.threads[thread];
        rt.state.sessions[id].history.loaded = true;
    }
    let target = rt.state.sessions.threads["target"];
    let other = rt.state.sessions.threads["other"];
    rt.state.sessions.active = target;
    rt.state.sessions[target].input.draft.text.insert("keep me");
    rt.frame(0.);
    let delete = |rt: &mut rune::Runtime<State>| {
        rt.click(&format!("chat-menu-{target}"));
        rt.click_by_role("button", "删除对话");
        rt.click("nav-confirm");
        rt.frame(0.05);
        let request = requests
            .try_iter()
            .find(|r| r["method"] == "thread/delete")
            .unwrap();
        assert_eq!(request["params"]["threadId"], "target");
        request["id"].clone()
    };
    let first = delete(&mut rt);
    assert!(rt.find_by_role("status", "删除中").is_ok());
    assert!(rt.find_by_role("status", "正在删除对话…").is_ok());
    assert!(rt.find(&format!("chat-menu-{target}")).is_none());
    assert!(rt.find("prompt").is_none());
    rt.update(|s, tx| {
        s.submit(SendMode::Queue, tx);
        s.receive(json!({"id":first,"error":{"message":"busy"}}))
            .unwrap();
    });
    rt.frame(0.05);
    assert!(rt.state.notices.has_error());
    assert!(rt.find("prompt").is_some());
    assert_eq!(rt.state.current().input.draft.text.text, "keep me");

    let retry = delete(&mut rt);
    assert!(!rt.state.notices.has_error());
    rt.click(&format!("chat-{other}"));
    rt.frame(0.05);
    assert!(rt.find("prompt").is_some());
    assert!(rt.find_by_role("status", "删除中").is_ok());
    rt.click(&format!("chat-menu-{other}"));
    rt.update(|s, _| {
        s.receive(json!({"method":"thread/deleted","params":{"threadId":"target"}}))
            .unwrap();
    });
    rt.frame(0.05);
    assert!(rt.find(&format!("nav-{target}")).is_none());
    assert_eq!(rt.state.sessions.active, other);
    assert_eq!(rt.state.menu, Some(crate::Menu::Sidebar));
    rt.state.receive(json!({"id":retry,"result":{}})).unwrap();
    assert!(rt.state.sessions[target].meta.deleted);
    assert!(!rt.state.nav.deleting(target));
}

#[test]
fn early_thread_started_keeps_draft_and_history_after_binding() {
    let (mut s, requests) = crate::test_support::connected();
    send(&mut s, "first", SendMode::Queue);
    let cfg = requests.try_recv().unwrap();
    s.receive(json!({"id":cfg["id"],"result":{}})).unwrap();
    let start = requests.try_recv().unwrap();
    assert_eq!(start["method"], "thread/start");
    s.sessions.current_mut().input.draft.text.insert("next");
    s.receive(json!({"method":"thread/started","params":{"thread":{"id":"early"}}}))
        .unwrap();
    let old = s.sessions.threads["early"];
    s.load_turns(old);
    let page = requests.try_recv().unwrap();
    s.receive(json!({"method":"item/started","params":{"threadId":"early","turnId":"a","item":{"id":"question","type":"userMessage"}}})).unwrap();
    s.receive(json!({"id":start["id"],"result":{"thread":{"id":"early"}}}))
        .unwrap();
    s.receive(json!({"id":page["id"],"result":{"data":[]}}))
        .unwrap();
    assert_eq!(s.sessions.threads["early"], s.sessions.active);
    assert_eq!(s.current().history.items.len(), 1);
    assert_eq!(s.current().input.draft.text.text, "next");
    assert!(s.sessions[old].meta.deleted && s.sessions[old].history.items.is_empty());
    assert_eq!(requests.try_recv().unwrap()["method"], "turn/start");
}
#[test]
fn external_revert_clears_measurements_and_route_but_keeps_user_choices() {
    let (mut s, _requests) = connected();
    let c = &mut s.sessions[ChatId(0)];
    c.runtime.metrics.last_duration_ms = Some(3200);
    c.runtime.metrics.last_tps = Some(28.);
    c.runtime.route_fetched = true;
    c.runtime.route_seq = 18;
    c.runtime.route = Some(crate::magpie::Route {
        seq: 18,
        id: None,
        model: "resolved".into(),
        effort: None,
        served: None,
        done: true,
        status: Some(200),
    });
    c.input.options.model = Some("selected".into());
    c.input.draft.text.insert("draft");
    s.receive(json!({"method":"thread/reverted","params":{"threadId":"thread"}}))
        .unwrap();
    let c = s.current();
    assert_eq!(c.runtime.metrics.last_duration_ms, None);
    assert_eq!(c.runtime.metrics.last_tps, None);
    assert!(c.runtime.route.is_none() && !c.runtime.route_fetched);
    assert_eq!(c.runtime.route_seq, 0);
    assert_eq!(c.input.options.model.as_deref(), Some("selected"));
    assert_eq!(c.input.draft.text.text, "draft");
}
#[test]
fn revert_notification_and_response_in_either_order_preserve_resend() {
    for notified_first in [true, false] {
        let (mut s, requests) = connected();
        s.sessions[ChatId(0)].history.snapshot(
            Item::parse(
                "a",
                &json!({"type":"userMessage","id":"q","content":[{"type":"text","text":"old"}]}),
                false,
            )
            .unwrap(),
        );
        s.edit_message(0, &mut Tx::default());
        s.sessions[ChatId(0)].input.draft.text = rune::TextEdit::new("new");
        s.submit(crate::chat::SendMode::Queue, &mut Tx::default());
        s.confirm_resend(
            crate::history_actions::Destination::Original,
            &mut Tx::default(),
        );
        let req = requests.try_recv().unwrap();
        assert_eq!(req["method"], "thread/revert");
        let notice = json!({"method":"thread/reverted","params":{"threadId":"thread"}});
        if notified_first {
            s.receive(notice.clone()).unwrap();
        }
        s.receive(json!({"id":req["id"],"result":{"thread":{"id":"thread"}}}))
            .unwrap();
        let mut page = requests.try_recv().unwrap();
        if !notified_first {
            s.receive(notice).unwrap();
            s.receive(json!({"id":page["id"],"result":{"data":[]}}))
                .unwrap();
            page = requests.try_recv().unwrap();
        }
        assert_eq!(page["method"], "thread/turns/list");
        s.receive(json!({"id":page["id"],"result":{"data":[]}}))
            .unwrap();
        let send = requests
            .try_iter()
            .find(|r| r["method"] == "thread/inject_items")
            .unwrap();
        s.receive(json!({"id":send["id"],"result":{}})).unwrap();
        let turn = requests.try_recv().unwrap();
        assert_eq!(turn["method"], "turn/start");
        assert_eq!(turn["params"]["input"][0]["text"], "new");
        assert!(requests.try_recv().is_err());
    }
}
#[test]
fn late_page_cannot_replace_a_reloaded_history_or_end_its_request() {
    let (mut state, requests) = connected();
    state.earlier();
    let old = requests.try_recv().unwrap();
    state
        .receive(json!({"method":"thread/reverted", "params":{"threadId":"thread"}}))
        .unwrap();
    let new = requests.try_recv().unwrap();
    assert_eq!(new["method"], "thread/turns/list");
    let result = json!({"data":[{"id":"turn","items":[{"id":"msg","type":"agentMessage","text":"current"}]}]});
    state
        .receive(json!({"id":old["id"],"result":result}))
        .unwrap();
    assert!(state.current().history.loading && state.current().history.items.is_empty());
    state
        .receive(json!({"id":new["id"],"result":result}))
        .unwrap();
    assert_eq!(state.current().history.items[0].body, "current");
    assert!(!state.current().history.loading);
}

#[test]
fn scrolling_past_large_pages_releases_them_and_restores_the_server_cursor() {
    let (mut state, requests) = connected();
    let page = |s: &mut State, turn: &str, cursor: Option<&str>, next: Option<&str>| {
        s.earlier();
        let request = requests.try_recv().unwrap();
        assert_eq!(request["params"]["cursor"], json!(cursor));
        let msg = json!({"type":"agentMessage","id":"msg","text":turn});
        let result = json!({"data":[{"id":turn,"items":[msg]}], "nextCursor":next});
        s.receive(json!({"id":request["id"],"result":result}))
            .unwrap();
    };
    page(&mut state, "tail", None, Some("middle"));
    page(&mut state, "middle", Some("middle"), Some("old"));
    page(&mut state, "old", Some("old"), None);
    state.sessions[ChatId(0)].history.items[0].body = "x".repeat(17 * 1024 * 1024);
    let mut tx = Tx::default();
    crate::rail::Rail::observe(&mut state, ChatId(0), 0..2);
    assert!(!state.trim_memory(&mut tx));
    crate::rail::Rail::observe(&mut state, ChatId(0), 1..3);
    state.search.local.finding = true;
    assert!(!state.trim_memory(&mut tx));
    state.search.local.finding = false;
    assert!(state.trim_memory(&mut tx));
    assert!(!state.current().history.turns.contains_key("old"));
    assert_eq!(state.current().history.items[0].body, "middle");
    page(&mut state, "old", Some("old"), None);
    let messages: Vec<_> = state
        .current()
        .history
        .items
        .iter()
        .map(|i| i.body.as_str())
        .collect();
    assert_eq!(messages, ["old", "middle", "tail"]);
}

#[test]
fn edit_is_local_until_send_and_can_be_cancelled_or_retried() {
    let (mut s, requests) = connected();
    let mut tx = Tx::default();
    s.sessions[ChatId(0)].history.snapshot(
        Item::parse(
            "a",
            &json!({"id":"1","type":"userMessage","content":[{"type":"text","text":"old"}]}),
            false,
        )
        .unwrap(),
    );
    s.sessions[ChatId(0)].input.draft.text.insert("unsent");
    s.sessions[ChatId(0)]
        .input
        .draft
        .quotes
        .push("quote".into());
    s.edit_message(0, &mut tx);
    assert_eq!(s.current().input.draft.text.text, "old");
    assert_eq!(s.current().saved_draft().text.text, "unsent");
    crate::app::shortcuts::handle(&mut s, &rune::Key::Escape.into(), &mut tx);
    assert_eq!(s.current().input.draft.quotes, ["quote"]);
    assert!(requests.try_recv().is_err());
    s.edit_message(0, &mut tx);
    send(&mut s, " edited", SendMode::Queue);
    assert!(requests.try_recv().is_err());
    s.confirm_resend(crate::history_actions::Destination::Original, &mut tx);
    let first = requests.try_recv().unwrap();
    assert_eq!(first["method"], "thread/revert");
    s.receive(json!({"id":first["id"],"error":{"message":"busy"}}))
        .unwrap();
    assert_eq!(s.current().input.draft.text.text, "old edited");
    assert!(s.current().input.history_edit.is_some());
    s.submit(crate::chat::SendMode::Queue, &mut tx);
    s.confirm_resend(crate::history_actions::Destination::Original, &mut tx);
    let revert = requests.try_recv().unwrap();
    assert_eq!(revert["params"]["beforeTurnId"], "a");
    assert!(requests.try_recv().is_err());
    s.receive(json!({"id":revert["id"],"result":{"thread":{"id":"thread"}}}))
        .unwrap();
    let page = requests.try_recv().unwrap();
    s.receive(json!({"id":page["id"],"result":{"data":[]}}))
        .unwrap();
    let mode = requests.try_recv().unwrap();
    s.receive(json!({"id":mode["id"],"result":{}})).unwrap();
    let start = requests.try_recv().unwrap();
    assert_eq!(start["method"], "turn/start");
    assert_eq!(start["params"]["input"][0]["text"], "old edited");
    assert_eq!(s.current().input.draft.text.text, "unsent");
}
#[test]
fn revert_restores_only_the_server_prefix_and_fork_includes_the_selected_turn() {
    let (mut state, requests) = connected();
    for id in ["a", "b"] {
        state.sessions[ChatId(0)]
            .history
            .snapshot(Item::parse(id, &json!({"type":"userMessage","id":"1"}), false).unwrap());
    }
    state.sessions[ChatId(0)]
        .input
        .draft
        .text
        .insert("unrelated draft");
    state.change_history(HistoryAction::ForkAt(0));
    let fork = requests.try_recv().unwrap();
    assert_eq!(fork["params"]["lastTurnId"], "a");
    state
        .receive(json!({"id":fork["id"],"result":{"thread":{"id":"copy","cwd":"work"}}}))
        .unwrap();
    assert_eq!(state.sessions.threads["copy"], ChatId(1));
    assert!(state.sessions[ChatId(1)].input.draft.empty());
    state.sessions[ChatId(0)].session.subscription = crate::chat::Subscription::Inactive;
    state.change_history(HistoryAction::RevertBefore(1));
    let load = requests.try_recv().unwrap();
    assert_eq!(load["method"], "thread/resume");
    state
        .receive(json!({"id":load["id"],"result":{"thread":{"id":"thread"}}}))
        .unwrap();
    let revert = requests.try_recv().unwrap();
    assert_eq!(revert["params"]["beforeTurnId"], "b");
    state
        .receive(json!({"id":revert["id"],"result":{"thread":{"id":"thread","turns":[]}}}))
        .unwrap();
    let page = requests.try_recv().unwrap();
    assert_eq!(page["method"], "thread/turns/list");
    state.receive(json!({"id":page["id"],"result":{"data":[{"id":"a","items":[{"id":"1","type":"userMessage"}]}]}})).unwrap();
    assert_eq!(state.current().history.items.len(), 1);
    assert_eq!(state.current().input.draft.text.text, "unrelated draft");
    assert!(requests.try_recv().is_err());
}
#[test]
fn compact_resumes_unloaded_thread_before_starting_compaction() {
    let (mut state, requests) = connected();
    state.sessions[ChatId(0)].meta.thread = Some("thread-compact".into());
    state.sessions[ChatId(0)].session.subscription = crate::chat::Subscription::Inactive;
    state.compact();
    assert!(state.sessions[ChatId(0)].turn_state.compacting);
    let resume = requests.try_recv().unwrap();
    assert_eq!(resume["method"], "thread/resume");
    assert_eq!(resume["params"]["threadId"], "thread-compact");
    assert_eq!(resume["params"]["excludeTurns"], true);
    assert!(requests.try_recv().is_err());
    state
        .receive(json!({"id":resume["id"],"result":{"thread":{"id":"thread-compact"}}}))
        .unwrap();
    assert!(state.sessions[ChatId(0)].session.subscribed());
    assert!(state.sessions[ChatId(0)].turn_state.compacting);
    let compact = requests.try_recv().unwrap();
    assert_eq!(compact["method"], "thread/compact/start");
    assert_eq!(compact["params"]["threadId"], "thread-compact");
    assert!(requests.try_recv().is_err());
    // Duplicate /compact while compacting is ignored.
    state.compact();
    assert!(requests.try_recv().is_err());
    state.notification(ChatId(0), "thread/compacted", &json!({"turnId": "t-1"}));
    assert!(!state.sessions[ChatId(0)].turn_state.compacting);

    // Already resumed thread sends compact directly, and error clears compacting.
    state.compact();
    assert!(state.sessions[ChatId(0)].turn_state.compacting);
    let direct = requests.try_recv().unwrap();
    assert_eq!(direct["method"], "thread/compact/start");
    assert_eq!(direct["params"]["threadId"], "thread-compact");
    state
        .receive(json!({"id":direct["id"],"error":{"message":"failed"}}))
        .unwrap();
    assert!(!state.sessions[ChatId(0)].turn_state.compacting);
}

#[test]
fn editing_on_a_branch_preserves_the_source_and_retries_a_failed_fork() {
    let (mut s, requests) = connected();
    let mut tx = Tx::default();
    for turn in ["a", "b"] {
        let value = json!({"type":"userMessage","id":"q","content":[{"type":"text","text":turn}]});
        s.sessions
            .current_mut()
            .history
            .snapshot(Item::parse(turn, &value, false).unwrap());
    }
    s.sessions.current_mut().input.draft.text.insert("draft");
    s.edit_message(0, &mut tx);
    send(&mut s, " edited", SendMode::Queue);
    for fail in [true, false] {
        s.confirm_resend(crate::history_actions::Destination::Branch, &mut tx);
        let req = requests.try_recv().unwrap();
        assert_eq!(req["method"], "thread/fork");
        assert_eq!(req["params"]["beforeTurnId"], "a");
        if fail {
            s.receive(json!({"id":req["id"],"error":{"message":"busy"}}))
                .unwrap();
            assert_eq!(s.current().input.draft.text.text, "a edited");
            s.submit(SendMode::Queue, &mut tx);
        } else {
            s.receive(json!({"id":req["id"],"result":{"thread":{"id":"branch","cwd":"work"}}}))
                .unwrap();
        }
    }
    let branch = s.sessions.threads["branch"];
    assert_eq!(
        s.sessions[branch].outbox.queue[0].draft.text.text,
        "a edited"
    );
    assert_eq!(s.current().history.items.len(), 2);
    assert_eq!(s.current().input.draft.text.text, "draft");
}
