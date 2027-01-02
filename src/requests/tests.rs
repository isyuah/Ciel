use super::*;
use crate::ChatId;
use crate::items::{Item, Kind as ItemKind};
use std::sync::mpsc::Receiver;

fn connected() -> (State, Receiver<Value>) {
    let (mut s, rx) = crate::test_support::connected();
    s.sessions[ChatId(0)].meta.thread = Some("t".into());
    s.sessions.threads.insert("t".into(), ChatId(0));
    (s, rx)
}
fn ask_params() -> Value {
    json!({"threadId":"t","turnId":"turn","itemId":"ask","isBlocking":true,"autoResolutionMs":0,"questions":[
        {"id":"plan","header":"方案","question":"选择方案","options":[{"label":"A"},{"label":"B"}]},
        {"id":"password","header":"验证","question":"请输入口令","isSecret":true,"isOther":true,"options":null}
    ]})
}
fn user() -> Item {
    Item::parse(
        "turn",
        &json!({"type":"userMessage","id":"u","content":[{"type":"text","text":"开始"}]}),
        false,
    )
    .unwrap()
}

#[test]
fn ask_round_trip_keeps_secret_out_of_drafts_and_reloaded_timeline() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    rt.frame(0.);
    rt.state.sessions[ChatId(0)].meta.thread = Some("t".into());
    rt.state.sessions[ChatId(0)].history.snapshot(user());
    assert!(receive(
        &mut rt.state,
        ChatId(0),
        &json!("call"),
        "item/tool/requestUserInput",
        &ask_params()
    ));
    rt.frame(0.02);
    rt.key(Key::Text("2".into()).into());
    rt.key(Key::Tab.into());
    rt.frame(0.04);
    assert!(rt.find("ask-input").is_some());
    rt.paste("mock value 123");
    rt.frame(0.06);
    assert!(rt.state.current().input.draft.empty());
    let rx = crate::test_support::connect(&mut rt.state);
    assert_eq!(rt.presented_focus_key(), Some("ask-input"));
    rt.key(Key::Enter.into());
    rt.frame(0.08);
    let replies: Vec<_> = rx
        .try_iter()
        .filter(|event| event["id"] == "call")
        .collect();
    assert_eq!(replies.len(), 1);
    assert_eq!(
        replies[0],
        json!({"id":"call","result":{"answers":{
            "plan":{"answers":["B"]},"password":{"answers":["mock value 123"]}
        }}})
    );
    let s = &mut rt.state;
    assert!(s.current().turn_state.approvals.is_empty());
    assert!(s.current().input.draft.empty());
    assert!(!s.rpc.logs().contains("mock value"));
    let h = &mut s.sessions[ChatId(0)].history;
    assert!(!h.items[1].body.contains("mock value"));
    *h = Default::default();
    h.snapshot(user());
    h.snapshot(
        Item::parse(
            "turn",
            &json!({"type":"agentMessage","id":"reply","text":"完成"}),
            false,
        )
        .unwrap(),
    );
    restore(s, ChatId(0));
    restore(s, ChatId(0));
    let items = &s.current().history.items;
    assert_eq!(items.len(), 3);
    assert_eq!(items[1].kind, ItemKind::Notice);
    assert_eq!(items[1].body, "选择方案\n→ B\n\n请输入口令\n→ ••••••");
}

#[test]
fn nonblocking_timeout_skips_only_its_own_background_callback() {
    let (mut s, rx) = connected();
    let mut params = ask_params();
    let method = "item/tool/requestUserInput";
    receive(&mut s, ChatId(0), &json!(1), method, &params);
    params["isBlocking"] = json!(false);
    receive(&mut s, ChatId(0), &json!(2), method, &params);
    receive(&mut s, ChatId(0), &json!(2), method, &params);
    s.sessions.push(Default::default());
    s.sessions.active = ChatId(1);
    poll(&mut s, &mut Tx::default());
    assert_eq!(
        rx.try_recv().unwrap(),
        json!({"id":2,"result":{"answers":{}}})
    );
    assert_eq!(s.sessions[ChatId(0)].turn_state.approvals.len(), 1);
    assert_eq!(s.sessions[ChatId(0)].turn_state.approvals[0].id, 1);
    assert!(rx.try_recv().is_err());
}
#[test]
fn choosing_a_preset_replaces_inline_answer_without_losing_its_draft() {
    let mut rt = crate::app().headless_runtime((980., 720.), rune::Env::new(true, 1.));
    let rx = crate::test_support::attach_transport(&mut rt.state);
    let p = json!({"questions":[{"id":"q","question":"选一项","isOther":true,"options":[{"label":"A (Recommended)"}]}]});
    receive(
        &mut rt.state,
        ChatId(0),
        &json!(5),
        "item/tool/requestUserInput",
        &p,
    );
    rt.frame(0.);
    rt.click("ask-input");
    rt.paste("自定义");
    rt.frame(0.02);
    let Kind::Ask(a) = &current(&rt.state).unwrap().kind else {
        panic!()
    };
    assert_eq!(a.result().unwrap()["answers"]["q"]["answers"][0], "自定义");
    rt.click("ask-option-0");
    rt.click("ask-submit");
    assert!(
        rx.try_iter()
            .any(|r| r["result"]["answers"]["q"]["answers"][0] == "A (Recommended)")
    );
}
#[test]
fn long_commands_leave_the_denial_actions_reachable_in_a_small_window() {
    let mut rt = crate::app().headless_runtime((840., 590.), rune::Env::new(true, 1.));
    let rx = crate::test_support::attach_transport(&mut rt.state);
    let cmd = "pwsh -Command Get-Content ".repeat(140);
    let p = json!({"command":cmd,"commandActions":[{"type":"unknown","command":cmd}],"availableDecisions":["accept","acceptForSession",{"acceptWithExecpolicyAmendment":{"execpolicy_amendment":["pwsh",cmd]}},"decline","cancel"]});
    receive(
        &mut rt.state,
        ChatId(0),
        &json!(35),
        "item/commandExecution/requestApproval",
        &p,
    );
    rt.frame(0.);
    for i in 0..5 {
        assert!(rt.find(&format!("decision-{i}")).is_some());
    }
    rt.click("decision-4");
    assert!(
        rx.try_iter()
            .any(|r| r["id"] == 35 && r["result"]["decision"] == "cancel")
    );
}

#[test]
fn decision_whitelist_does_not_expand_and_stale_actions_cannot_approve_the_next_call() {
    let (mut s, rx) = connected();
    let mut tx = Tx::default();
    let network = json!({"applyNetworkPolicyAmendment":{"network_policy_amendment":{"action":"deny","host":"example.org"}}});
    let rule = json!({"acceptWithExecpolicyAmendment":{"execpolicy_amendment":["cargo","test"]}});
    let p = json!({"availableDecisions":[network,rule,"decline"]});
    receive(
        &mut s,
        ChatId(0),
        &json!(10),
        "item/commandExecution/requestApproval",
        &p,
    );
    let token = current(&s).unwrap().token;
    assert!(!key(&mut s, &Key::Text("y".into()).into(), &mut tx));
    assert!(key(&mut s, &Key::Text("n".into()).into(), &mut tx));
    assert_eq!(
        rx.try_recv().unwrap(),
        json!({"id":10,"result":{"decision":"decline"}})
    );
    receive(
        &mut s,
        ChatId(0),
        &json!(11),
        "execCommandApproval",
        &json!({"conversationId":"t","command":["ls"]}),
    );
    finish(&mut s, token, json!({"decision":"accept"}), &mut tx);
    assert!(rx.try_recv().is_err());
    key(&mut s, &Key::Text("N".into()).into(), &mut tx);
    let denial = rx.try_recv().unwrap();
    assert_eq!(denial["id"], 11);
    assert!(denial["result"]["decision"]["denied"]["rejection"].is_string());
}

#[test]
fn guardian_confirmation_targets_the_denial_even_with_concurrent_reviews() {
    let (mut s, rx) = connected();
    let mut p = json!({"threadId":"t","turnId":"turn","reviewId":"first","targetItemId":"tool", "startedAtMs":42,
        "review":{"status":"inProgress"},"action":{"type":"command","source":"unifiedExec","command":"build","cwd":"/work"}});
    notify(&mut s, "item/autoApprovalReview/started", &p);
    p["review"] = json!({"status":"denied","riskLevel":"high","userAuthorization":"low","rationale":"requires review"});
    p["completedAtMs"] = json!(48);
    p["decisionSource"] = json!("agent");
    notify(&mut s, "item/autoApprovalReview/completed", &p);
    p["reviewId"] = json!("second");
    notify(&mut s, "item/autoApprovalReview/started", &p);
    assert!(visible(&s));
    assert!(rx.try_recv().is_err());
    disconnect(&mut s);
    assert!(!visible(&s));
}

#[test]
fn ime_preedit_precedes_ask_and_global_shortcuts() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    rt.frame(0.);
    let mut p = ask_params();
    p["questions"][0]["options"] = Value::Null;
    receive(
        &mut rt.state,
        ChatId(0),
        &json!(42),
        "item/tool/requestUserInput",
        &p,
    );
    rt.frame(0.02);
    rt.click("ask-input");
    rt.ime(rune::Ime::Preedit("ni".into(), None, vec![]));
    rt.frame(0.04);
    assert!(composing(&rt.state));
    for k in [
        Key::Command('k'),
        Key::Command('f'),
        Key::Text("1".into()),
        Key::Tab,
        Key::Enter,
        Key::Escape,
    ] {
        rt.key(k.into());
    }
    rt.frame(0.06);
    assert!(rt.state.menu.is_none() && !rt.state.search.local.finding);
    assert!(!current(&rt.state).unwrap().collapsed);
    assert_eq!(rt.presented_focus_key(), Some("ask-input"));
}
#[test]
fn composing_prompt_cannot_approve_or_interrupt() {
    let (mut s, rx) = connected();
    receive(
        &mut s,
        ChatId(0),
        &json!(1),
        "item/commandExecution/requestApproval",
        &json!({"availableDecisions":["accept","decline"]}),
    );
    s.sessions[ChatId(0)].turn_state.id = Some("turn".into());
    s.sessions[ChatId(0)]
        .input
        .draft
        .text
        .ime(&rune::Ime::Preedit("yi".into(), None, vec![]));
    for k in [
        Key::Text("Y".into()),
        Key::Text("n".into()),
        Key::Escape,
        Key::Command('k'),
        Key::Command('f'),
    ] {
        assert!(!crate::app::shortcuts::handle(
            &mut s,
            &k.into(),
            &mut Tx::default()
        ));
    }
    assert!(!current(&s).unwrap().collapsed && !s.current().outbox.state.stopping());
    assert!(rx.try_recv().is_err());
}

#[test]
fn guardian_confirm_renders_structured_fields_and_toggles_raw_json() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    let _rx = crate::test_support::attach_transport(&mut rt.state);
    rt.state.sessions[ChatId(0)].meta.thread = Some("t".into());
    rt.state.sessions.threads.insert("t".into(), ChatId(0));
    let p = json!({
        "threadId": "t",
        "turnId": "turn",
        "reviewId": "rev-1",
        "targetItemId": "tool",
        "startedAtMs": 10,
        "completedAtMs": 20,
        "decisionSource": "agent",
        "review": {
            "status": "denied",
            "riskLevel": "high",
            "userAuthorization": "low",
            "rationale": "命令会修改系统配置"
        },
        "action": {
            "type": "command",
            "source": "unifiedExec",
            "command": "git reset --hard HEAD~1",
            "cwd": "E:/Proj/Ciel"
        }
    });
    notify(&mut rt.state, "item/autoApprovalReview/completed", &p);
    rt.frame(0.);
    rt.click("review-1");
    rt.frame(0.02);
    assert!(rt.find("guardian-summary-1").is_some());
    assert!(rt.find("guardian-command-1").is_some());
    assert!(rt.find("guardian-raw-toggle-1").is_some());
    assert!(rt.find("guardian-raw-json-1").is_none());
    let texts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.text)
        .collect();
    assert!(texts.iter().any(|t| t == "执行命令"));
    assert!(texts.iter().any(|t| t == "git reset --hard HEAD~1"));
    assert!(texts.iter().any(|t| t == "E:/Proj/Ciel"));
    assert!(texts.iter().any(|t| t == "查看原始数据"));
    assert!(!texts.iter().any(|t| t.contains("\"unifiedExec\"")));

    rt.click("guardian-raw-toggle-1");
    rt.frame(0.04);
    assert!(rt.find("guardian-raw-json-1").is_some());
    let expanded_texts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.text)
        .collect();
    assert!(expanded_texts.iter().any(|t| t == "收起原始数据"));
    assert!(expanded_texts.iter().any(|t| t.contains("\"unifiedExec\"")));

    rt.click("guardian-raw-toggle-1");
    rt.frame(0.06);
    assert!(rt.find("guardian-raw-json-1").is_none());
}

#[test]
fn approval_detail_toggles_height_and_shows_full_persistent_rule() {
    let mut rt = crate::app().headless_runtime((1040., 1080.), rune::Env::new(true, 1.));
    let rx = crate::test_support::attach_transport(&mut rt.state);
    let long_cmd = "cargo test --bin ciel -- requests::tests::very_long_command_prefix_name_check";
    let long_body = (0..40)
        .map(|i| format!("line-{i}: echo testing long approval details"))
        .collect::<Vec<_>>()
        .join("\n");
    let p = json!({
        "command": long_body,
        "availableDecisions": [
            "accept",
            {"acceptWithExecpolicyAmendment": {"execpolicy_amendment": ["cargo", "test", "--bin", "ciel", "--", "requests::tests::very_long_command_prefix_name_check"]}},
            {"applyNetworkPolicyAmendment": {"network_policy_amendment": {"action": "allow", "host": "api.internal.example.com"}}},
            "decline"
        ]
    });
    receive(
        &mut rt.state,
        ChatId(0),
        &json!(77),
        "item/commandExecution/requestApproval",
        &p,
    );
    rt.frame(0.);
    let compact_h = rt.presented("approval-detail").unwrap().0[3];
    assert!(compact_h <= 170., "expected compact detail height, got {compact_h}");

    let expected_prefix = format!("{long_cmd} *");
    let texts: Vec<_> = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.text)
        .collect();
    assert!(
        texts.iter().any(|t| t == &expected_prefix),
        "expected full untruncated persistent rule prefix in UI"
    );
    assert!(texts.iter().any(|t| t == "api.internal.example.com"));
    assert!(texts.iter().any(|t| t == "展开详情"));

    rt.click("approval-expand");
    rt.settle_all();
    rt.frame(0.02);
    let expanded_h = rt.presented("approval-detail").unwrap().0[3];
    assert!(
        expanded_h > compact_h + 100.,
        "expected expanded detail height > compact ({compact_h}), got {expanded_h}"
    );
    assert!(
        rt.elements()
            .into_iter()
            .filter_map(|e| e.text)
            .any(|t| t == "收起详情")
    );

    rt.click("approval-expand");
    rt.settle_all();
    rt.frame(0.04);
    let restored_h = rt.presented("approval-detail").unwrap().0[3];
    assert!(restored_h <= 170., "expected collapsed detail height, got {restored_h}");

    rt.click("decision-1");
    rt.frame(0.06);
    assert!(rx.try_iter().any(|r| {
        r["id"] == 77
            && r["result"]["decision"]["acceptWithExecpolicyAmendment"]["execpolicy_amendment"][5]
                == "requests::tests::very_long_command_prefix_name_check"
    }));
}
