use super::*;

#[test]
fn background_deltas_and_health_checks_do_not_redraw_an_idle_chat() {
    let (mut s, _requests) = connected();
    s.register(&json!({"id":"background"}));
    let item = json!({"threadId":"background","turnId":"t","item":{"type":"agentMessage","id":"i","text":""}});
    s.receive(json!({"method":"item/started","params":item}))
        .unwrap();
    let delta = json!({"method":"item/agentMessage/delta","params":{"threadId":"background","turnId":"t","itemId":"i","delta":"hello"}});
    assert!(!s.receive(delta.clone()).unwrap());
    assert_eq!(s.sessions[ChatId(1)].history.items[0].body, "hello");
    s.sessions.active = ChatId(1);
    assert!(s.receive(delta).unwrap());
    s.request(Request::Probe, json!({"limit":1}));
    assert!(!s.receive(json!({"id":1,"result":{}})).unwrap());
}
#[test]
fn offscreen_streaming_updates_history_and_redraws_on_return() {
    let mut rt = crate::app().headless_runtime((1000., 660.), rune::Env::new(true, 1.));
    let s = &mut rt.state;
    s.sessions.threads.insert("thread".into(), ChatId(0));
    s.sessions[ChatId(0)].meta.thread = Some("thread".into());
    s.sessions[ChatId(0)].turn_state.id = Some("t".into());
    for i in 0..50 {
        let item = json!({"id":i.to_string(),"type":"agentMessage","text":"visible text"});
        s.sessions[ChatId(0)]
            .history
            .snapshot(Item::parse("t", &item, i == 49).unwrap());
    }
    let delta = json!({"method":"item/agentMessage/delta","params":{"threadId":"thread","turnId":"t","itemId":"49","delta":"!"}});
    rt.frame(0.);
    rt.update(|_, tx| tx.scroll_to_y("timeline", 0.));
    rt.frame(0.);
    assert!(!rt.state.receive(delta.clone()).unwrap());
    assert_eq!(rt.state.current().history.items[49].body, "visible text!");
    rt.state.notification(
        ChatId(0),
        "error",
        &json!({"turnId":"t","willRetry":true,"error":{"message":"Reconnecting... 1/5"}}),
    );
    assert!(rt.state.receive(delta.clone()).unwrap());
    assert!(rt.state.current().turn_state.issue.is_none());
    rt.update(|_, tx| tx.scroll_to_bottom_instant("timeline"));
    rt.frame(0.);
    assert!(rt.state.receive(delta).unwrap());
}
#[test]
fn retry_clears_on_current_progress_only() {
    let (mut s, _requests) = connected();
    s.sessions[ChatId(0)].turn_state.id = Some("live".into());
    for method in [
        "item/started",
        "item/reasoning/summaryTextDelta",
        "item/agentMessage/delta",
        "turn/plan/updated",
    ] {
        s.notification(
            ChatId(0),
            "error",
            &json!({"turnId":"live","willRetry":true,"error":{"message":"Reconnecting... 1/5"}}),
        );
        s.notification(ChatId(0), method, &json!({"turnId":"old"}));
        assert!(s.current().turn_state.issue.is_some());
        s.notification(ChatId(0), method, &json!({"turnId":"live","plan":[]}));
        assert!(s.current().turn_state.issue.is_none());
    }
}
#[test]
fn live_summary_advances_across_sections_and_interrupted_tools_stop() {
    let (mut state, _requests) = connected();
    state.notification(ChatId(0), "turn/started", &json!({"turn":{"id":"one"}}));
    let mut event =
        json!({"turnId":"one","itemId":"r","item":{"id":"r","type":"reasoning","summary":[]}});
    state.notification(ChatId(0), "item/started", &event);
    for (part, delta) in [
        (0, "**Design"),
        (0, "ing image fallback**\n\nDetails"),
        (1, "**检查预览**"),
    ] {
        event["summaryIndex"] = json!(part);
        event["delta"] = json!(delta);
        if part == 1 {
            assert_eq!(state.current().history.items[0].activity_text(), "Details");
            state.notification(
                ChatId(0),
                "item/reasoning/summaryPartAdded",
                &json!({"turnId":"one","itemId":"r","summaryIndex":part}),
            );
        }
        state.notification(ChatId(0), "item/reasoning/summaryTextDelta", &event);
    }
    let step = &state.current().history.items[0];
    assert_eq!(step.activity_text(), "Details");
    assert_eq!(
        step.body,
        "**Designing image fallback**\n\nDetails\n\n**检查预览**"
    );
    state.notification(ChatId(0), "item/completed", &event);
    assert_eq!(state.current().history.items[0].activity_text(), "检查预览");
    state.notification(
        ChatId(0),
        "item/started",
        &json!({"turnId":"one","item":{"id":"tool","type":"mcpToolCall","tool":"render"}}),
    );
    let update = json!({"turnId":"one","itemId":"tool","message":"渲染第 2 帧"});
    state.notification(ChatId(0), "item/mcpToolCall/progress", &update);
    assert_eq!(
        state.current().history.items[1].activity_text(),
        "渲染第 2 帧"
    );
    state.notification(
        ChatId(0),
        "turn/completed",
        &json!({"turn":{"id":"one","status":"interrupted"}}),
    );
    state.notification(ChatId(0), "item/mcpToolCall/progress", &update);
    assert!(state.current().history.items.iter().all(|i| !i.live()));
}
