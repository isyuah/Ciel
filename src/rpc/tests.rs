use super::*;
use crate::ChatId;
use crate::items::Item;

use crate::attachments::Attachment;
use std::sync::mpsc::Receiver;
fn connected() -> (State, Receiver<Value>) {
    let mut state = State::new();
    let (server, requests) = Server::in_memory();
    state.rpc.server = Some(server);
    state.rpc.ready = true;
    state.sessions.threads.insert("thread".into(), ChatId(0));
    state.sessions[ChatId(0)].meta.thread = Some("thread".into());
    state.sessions[ChatId(0)].session.resumed = true;
    state.sessions[ChatId(0)].session.generative = Some(state.prefs.generative);
    state.config.models = vec![
        json!({"model":"voice","inputModalities":["audio","text"]}),
        json!({"model":"simple","inputModalities":["text"]}),
    ];
    (state, requests)
}
#[test]
fn early_thread_started_keeps_draft_and_history_after_binding() {
    let mut s = State::new();
    let (server, requests) = Server::in_memory();
    s.rpc.server = Some(server);
    s.rpc.ready = true;
    send(&mut s, "first", false);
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

fn send(state: &mut State, msg: &str, steer: bool) {
    state.sessions[ChatId(0)].input.draft.text.insert(msg);
    state.submit(
        if steer {
            crate::chat::SendMode::Steer
        } else {
            crate::chat::SendMode::Queue
        },
        &mut Tx::default(),
    );
}
fn accept(state: &mut State, request: &Value, turn: &str) {
    state
        .receive(json!({"id":request["id"],"result":{"turn":{"id":turn}}}))
        .unwrap();
}
fn complete(state: &mut State, turn: &str) {
    state.receive(json!({"method":"turn/completed","params":{"threadId":"thread","turn":{"id":turn,"status":"completed"}}})).unwrap();
}
#[test]
fn echo_before_or_after_response_leaves_one_user_message() {
    for echo_first in [true, false] {
        let (mut state, requests) = connected();
        send(&mut state, "question", false);
        let request = requests.try_recv().unwrap();
        let echo = |state: &mut State| {
            state.receive(json!({"method":"item/started","params":{"threadId":"thread","turnId":"a","item":{"id":"q","type":"userMessage","content":[{"type":"text","text":"question"}]}}})).unwrap();
        };
        if echo_first {
            echo(&mut state);
        }
        accept(&mut state, &request, "a");
        if !echo_first {
            assert!(state.current().has_optimistic_message());
            echo(&mut state);
        }
        assert!(!state.current().has_optimistic_message());
        assert_eq!(state.current().history.items.len(), 1);
        assert_eq!(state.current().history.items[0].body, "question");
    }
}
#[test]
fn reset_after_queued_turn_restores_the_session_policy_on_the_server() {
    let (mut state, requests) = connected();
    let c = &mut state.sessions[ChatId(0)];
    c.session.resumed = false;
    c.resumed_from(&json!({
        "activePermissionProfile":{"id":":workspace"},
        "approvalPolicy":"on-request", "approvalsReviewer":"user",
        "runtimeWorkspaceRoots":["/project"]
    }));
    c.input.options.controls = crate::controls::Overrides {
        sandbox: Some("read-only".into()),
        approval: Some("untrusted".into()),
        reviewer: Some("auto_review".into()),
        roots: vec!["/extra".into()],
        ..Default::default()
    };
    send(&mut state, "first", false);
    let first = requests.try_recv().unwrap();
    assert_eq!(first["params"]["sandboxPolicy"]["type"], "readOnly");
    assert_eq!(
        first["params"]["runtimeWorkspaceRoots"],
        json!(["/project", "/extra"])
    );
    assert_eq!(
        state.current().input.options.controls.sandbox.as_deref(),
        Some("read-only")
    );
    state.sessions[ChatId(0)].input.options.controls = Default::default();
    send(&mut state, "next", false);
    accept(&mut state, &first, "one");
    complete(&mut state, "one");
    let next = requests
        .try_iter()
        .find(|r| r["method"] == "turn/start")
        .unwrap();
    let p = &next["params"];
    assert_eq!(p["permissions"], ":workspace");
    assert!(p.get("sandboxPolicy").is_none());
    assert_eq!(p["approvalPolicy"], "on-request");
    assert_eq!(p["approvalsReviewer"], "user");
    assert_eq!(p["runtimeWorkspaceRoots"], json!(["/project"]));
}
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
    s.rpc.pending.insert(1, Request::Probe);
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
fn metadata_refresh_keeps_local_draft_and_rejects_stale_pages() {
    let (mut s, _) = connected();
    s.sessions[ChatId(0)].input.draft.text.insert("editing");
    s.register(&json!({"id":"thread","updatedAt":9,"recencyAt":12,"projectId":"p","section":{"id":"x"},"name":"new","preview":"body","status":{"type":"active"},"gitInfo":{"branch":"main"},"parentThreadId":"parent"}));
    s.register(&json!({"id":"thread","updatedAt":8,"name":"old"}));
    let c = s.current();
    assert_eq!(
        (
            &*c.meta.name,
            &*c.meta.preview,
            &*c.workspace.branch,
            &*c.meta.status,
            c.meta.updated
        ),
        ("new", "body", "main", "active", 12)
    );
    assert_eq!(
        (
            &c.workspace.section["id"],
            c.workspace.project_id.as_deref(),
            c.meta.parent.as_deref()
        ),
        (&json!("x"), Some("p"), Some("parent"))
    );
    assert_eq!(c.input.draft.text.text, "editing");
}
#[test]
fn wake_probes_once_and_a_reply_cancels_restart() {
    let (mut s, requests) = connected();
    let now = SystemTime::now();
    let mut tx = Tx::default();
    s.health(now, &mut tx);
    let wake = now + Duration::from_secs(3600);
    s.health(wake, &mut tx);
    s.health(wake, &mut tx);
    let call = requests.try_recv().unwrap();
    assert_eq!(call["method"], "thread/loaded/list");
    assert!(requests.try_recv().is_err());
    s.receive(json!({"id":call["id"],"result":{"data":[]}}))
        .unwrap();
    assert!(!s.health(wake + Duration::from_secs(14), &mut tx));
    assert!(s.rpc.probe.is_none());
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
            assert_eq!(
                state.current().history.items[0].activity_text(),
                "Designing image fallback"
            );
            state.notification(
                ChatId(0),
                "item/reasoning/summaryPartAdded",
                &json!({"turnId":"one","itemId":"r","summaryIndex":part}),
            );
        }
        state.notification(ChatId(0), "item/reasoning/summaryTextDelta", &event);
    }
    let step = &state.current().history.items[0];
    assert_eq!(step.activity_text(), "检查预览");
    assert_eq!(
        step.body,
        "**Designing image fallback**\n\nDetails\n\n**检查预览**"
    );
    state.notification(ChatId(0), "item/completed", &event);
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
#[test]
fn inline_references_roundtrip_with_utf8_ranges_and_attachments() {
    use crate::references::{Kind, Reference};
    let (mut state, requests) = connected();
    let draft = &mut state.sessions[ChatId(0)].input.draft;
    let edit = &mut draft.text;
    edit.insert("请看");
    let path = "D:/项目/文 档.md";
    Reference::file(std::path::Path::new(path)).insert(edit, edit.focus..edit.focus);
    edit.key(&rune::Key::Backspace.into(), None);
    assert_eq!(edit.text, "请看");
    edit.undo();
    assert_eq!(edit.pills().count(), 1);
    edit.redo();
    assert_eq!(edit.pills().count(), 0);
    edit.undo();
    edit.insert("，用");
    Reference {
        kind: Kind::Skill,
        name: "review".into(),
        path: "D:/review/SKILL.md".into(),
    }
    .insert(edit, edit.focus..edit.focus);
    draft.files.push(Attachment::Image("sample.png".into()));
    state.submit(crate::chat::SendMode::Queue, &mut Tx::default());
    let input = &requests.try_recv().unwrap()["params"]["input"];
    let text = input[0]["text"].as_str().unwrap();
    assert_eq!(text, "请看@D:/项目/文 档.md，用$review");
    assert_eq!(input[1]["path"], path);
    assert_eq!(input[2]["type"], "skill");
    assert_eq!(input[3]["type"], "localImage");
    let item = Item::parse(
        "t",
        &json!({"type":"userMessage", "id":"m", "content":input}),
        false,
    )
    .unwrap();
    assert_eq!(item.body, "请看@文 档.md，用$review");
    assert_eq!(
        item.user_parts,
        [crate::items::UserPart::Image("sample.png".into())]
    );
}
#[test]
fn queue_edit_holds_its_slot_and_restores_the_unsent_draft() {
    let (mut state, requests) = connected();
    let mut tx = Tx::default();
    send(&mut state, "first", false);
    accept(&mut state, &requests.try_recv().unwrap(), "one");
    state.sessions[ChatId(0)].input.options.model = Some("voice".into());
    state.sessions[ChatId(0)]
        .input
        .draft
        .files
        .push(Attachment::Audio("note.wav".into()));
    send(&mut state, "second", false);
    send(&mut state, "third", false);
    let id = state.current().outbox.queue[0].id;
    state.sessions[ChatId(0)].input.options.model = Some("simple".into());
    state.sessions[ChatId(0)].input.draft.text.insert("unsent");
    state.sessions[ChatId(0)]
        .input
        .draft
        .files
        .push(Attachment::File("draft.md".into()));
    state.edit_pending(id, &mut tx);
    state.sessions[ChatId(0)].input.draft.files.clear();
    state.sessions[ChatId(0)]
        .input
        .draft
        .text
        .insert(" cancelled");
    state.finish_edit(crate::queue::EditAction::Cancel, &mut tx);
    assert_eq!(state.current().input.draft.text.text, "unsent");
    state.edit_pending(id, &mut tx);
    assert_eq!(state.current().saved_draft().files[0].name(), "draft.md");
    complete(&mut state, "one");
    assert!(requests.try_recv().is_err());
    send(&mut state, " updated", false);
    let second = requests.try_recv().unwrap();
    assert_eq!(second["params"]["input"][0]["text"], "second updated");
    assert_eq!(second["params"]["input"][1]["type"], "localAudio");
    assert_eq!(second["params"]["model"], "voice");
    assert_eq!(state.current().outbox.queue[0].draft.text.text, "third");
    assert_eq!(state.current().input.draft.text.text, "unsent");
    assert_eq!(
        state.current().input.options.model.as_deref(),
        Some("simple")
    );
    assert_eq!(state.current().input.draft.files[0].name(), "draft.md");
}
#[test]
fn promoting_pending_targets_the_right_message_during_a_turn() {
    let (mut state, requests) = connected();
    send(&mut state, "start", false);
    accept(&mut state, &requests.try_recv().unwrap(), "running");
    send(&mut state, "wait", false);
    send(&mut state, "urgent", false);
    let id = state.current().outbox.queue[1].id;
    state.steer_pending(id);
    state.steer_pending(id);
    let request = requests.try_recv().unwrap();
    assert_eq!(request["method"], "turn/steer");
    assert_eq!(request["params"]["expectedTurnId"], "running");
    assert_eq!(request["params"]["input"][0]["text"], "urgent");
    accept(&mut state, &request, "running");
    assert!(requests.try_recv().is_err());
    assert_eq!(state.current().outbox.queue[0].draft.text.text, "wait");
}
#[test]
fn steer_uses_running_model_and_queue_keeps_its_own_options() {
    let (mut state, requests) = connected();
    let options = &mut state.sessions[ChatId(0)].input.options;
    options.model = Some("voice".into());
    options.speed = Some("ultrafast".into());
    options.effort = Some("persistent".into());
    send(&mut state, "first", false);
    let first = requests.try_recv().unwrap();
    assert_eq!(first["params"]["effort"], "persistent");
    assert_eq!(first["params"]["serviceTierForTurn"], "ultrafast");
    state.sessions[ChatId(0)].input.options = crate::chat::Options {
        model: Some("simple".into()),
        ..Default::default()
    };
    let voice = Attachment::Audio("test.wav".into());
    state.sessions[ChatId(0)]
        .input
        .draft
        .files
        .push(voice.clone());
    send(&mut state, "queued", false);
    state.sessions[ChatId(0)].input.draft.files.push(voice);
    send(&mut state, "interrupting note", true);
    assert!(requests.try_recv().is_err());
    accept(&mut state, &first, "one");
    let steer = requests.try_recv().unwrap();
    assert_eq!(steer["method"], "turn/steer");
    assert_eq!(steer["params"]["expectedTurnId"], "one");
    assert_eq!(steer["params"]["input"][1]["type"], "localAudio");
    assert!(steer["params"].get("model").is_none());
    complete(&mut state, "one");
    assert!(requests.try_recv().is_err());
    accept(&mut state, &steer, "one");
    let next = requests.try_recv().unwrap();
    assert_eq!(next["method"], "turn/start");
    assert_eq!(next["params"]["model"], "simple");
    assert_eq!(next["params"]["input"][1]["type"], "mention");
    assert!(
        next["params"]["input"][0]["text"]
            .as_str()
            .unwrap()
            .contains("test.wav")
    );
    accept(&mut state, &next, "two");
    complete(&mut state, "one");
    assert_eq!(state.current().turn_state.id.as_deref(), Some("two"));
}
#[test]
fn interrupt_during_start_does_not_start_waiting_messages() {
    let (mut state, requests) = connected();
    send(&mut state, "first", false);
    let first = requests.try_recv().unwrap();
    send(&mut state, "later", false);
    state.stop();
    state.notification(ChatId(0), "turn/started", &json!({"turn":{"id":"a"}}));
    let stop = requests.try_recv().unwrap();
    assert_eq!(stop["method"], "turn/interrupt");
    complete(&mut state, "a");
    accept(&mut state, &first, "a");
    assert!(!state.current().busy());
    assert_eq!(state.current().outbox.queue.len(), 1);
    assert!(requests.try_recv().is_err());
}
#[test]
fn rejected_send_preserves_attachments_and_new_draft() {
    let (mut state, requests) = connected();
    state.sessions[ChatId(0)]
        .input
        .draft
        .files
        .push(Attachment::File("report.pdf".into()));
    send(&mut state, "queued", false);
    let first = requests.try_recv().unwrap();
    state.sessions[ChatId(0)]
        .input
        .draft
        .text
        .insert("unsent draft");
    state
        .receive(json!({"id":first["id"],"error":{"message":"unavailable"}}))
        .unwrap();
    assert_eq!(state.current().input.draft.text.text, "unsent draft");
    let failed = match &state.current().outbox.delivery {
        crate::chat::Delivery::Failed(f) => f,
        _ => panic!("expected failed send"),
    };
    assert_eq!(failed.message.draft.files[0].name(), "report.pdf");
    assert_eq!(failed.error, "unavailable");
    assert!(state.current().outbox.state.paused());
    // Retrying re-sends the failed message in place without duplicating or touching draft.
    state.retry_failed_send(&mut Tx::default());
    assert!(!matches!(
        state.current().outbox.delivery,
        crate::chat::Delivery::Failed(_)
    ));
    let retry = requests.try_recv().unwrap();
    assert_eq!(retry["params"]["input"][1]["type"], "mention");
    assert_eq!(state.current().input.draft.text.text, "unsent draft");
    // Failing again and sending a brand new message clears the old failed send.
    state
        .receive(json!({"id":retry["id"],"error":{"message":"still down"}}))
        .unwrap();
    assert!(matches!(
        state.current().outbox.delivery,
        crate::chat::Delivery::Failed(_)
    ));
    state.submit(crate::chat::SendMode::Queue, &mut Tx::default());
    assert!(!matches!(
        state.current().outbox.delivery,
        crate::chat::Delivery::Failed(_)
    ));
    let replacement = requests.try_recv().unwrap();
    assert_eq!(replacement["params"]["input"][0]["text"], "unsent draft");
    // Receiving server userMessage clears pending echo cleanly without double bubbles.
    accept(&mut state, &replacement, "t1");
    assert!(matches!(
        state.current().outbox.delivery,
        crate::chat::Delivery::AwaitingEcho(_)
    ));
    state.notification(
            ChatId(0),
            "item/started",
            &json!({"turnId":"t1","item":{"id":"u1","type":"userMessage","content":[{"type":"text","text":"unsent draft"}]}}),
        );
    assert!(matches!(
        state.current().outbox.delivery,
        crate::chat::Delivery::Idle
    ));
    assert_eq!(state.current().history.items.len(), 1);
}
#[test]
fn mode_change_is_applied_before_the_next_turn() {
    let (mut state, requests) = connected();
    state.prefs.generative = crate::preferences::Generative::Off;
    send(&mut state, "hello", false);
    let change = requests.try_recv().unwrap();
    assert_eq!(change["method"], "thread/inject_items");
    assert!(
        change["params"]["items"][0]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Disable generative UI")
    );
    assert!(requests.try_recv().is_err());
    state
        .receive(json!({"id":change["id"],"result":{}}))
        .unwrap();
    assert_eq!(requests.try_recv().unwrap()["method"], "turn/start");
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
    send(&mut s, " edited", false);
    let first = requests.try_recv().unwrap();
    assert_eq!(first["method"], "thread/revert");
    s.receive(json!({"id":first["id"],"error":{"message":"busy"}}))
        .unwrap();
    assert_eq!(s.current().input.draft.text.text, "old edited");
    assert!(s.current().input.history_edit.is_some());
    s.submit(crate::chat::SendMode::Queue, &mut tx);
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
    state.change_history(0, true);
    let fork = requests.try_recv().unwrap();
    assert_eq!(fork["params"]["lastTurnId"], "a");
    state
        .receive(json!({"id":fork["id"],"result":{"thread":{"id":"copy","cwd":"work"}}}))
        .unwrap();
    assert_eq!(state.sessions.threads["copy"], ChatId(1));
    assert!(state.sessions[ChatId(1)].input.draft.empty());
    state.sessions[ChatId(0)].session.resumed = false;
    state.change_history(1, false);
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
    state.sessions[ChatId(0)].session.resumed = false;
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
    assert!(state.sessions[ChatId(0)].session.resumed);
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
fn rollout_usage_recovers_for_unloaded_thread_without_resuming_and_refreshes_on_update() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rollout.jsonl");
    let line = |total: u64, window: u64| {
        json!({
            "type": "event_msg",
            "payload": {
                "type": "token_count",
                "info": {
                    "last_token_usage": {
                        "input_tokens": total,
                        "cached_input_tokens": total / 2,
                        "output_tokens": 0,
                        "total_tokens": total
                    },
                    "model_context_window": window
                }
            }
        })
        .to_string()
    };
    std::fs::write(&path, format!("{}\n", line(42000, 272000))).unwrap();

    let (mut state, requests) = connected();
    let (wake, ready) = std::sync::mpsc::channel();
    state.waker = Some(std::sync::Arc::new(move || {
        let _ = wake.send(());
    }));
    state.register(&json!({
        "id": "history-thread",
        "cwd": ".",
        "path": path.to_string_lossy(),
        "updatedAt": 100
    }));
    let id = state.sessions.threads["history-thread"];
    let mut tx = Tx::default();
    state.select(id, &mut tx);
    // Should only request turns, never thread/resume.
    let req = requests.try_recv().unwrap();
    assert_eq!(req["method"], "thread/turns/list");
    assert!(requests.try_recv().is_err());

    ready
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert!(state.poll_server(&mut tx));
    assert_eq!(
        state.sessions[id].runtime.usage.unwrap().last.total,
        Some(42000)
    );
    assert_eq!(
        state.sessions[id].runtime.usage.unwrap().context_window,
        Some(272000)
    );
    assert!(state.sessions[id].runtime.usage_loaded);

    // External client appends a newer turn and bumps updatedAt -> refreshes rollout usage.
    std::fs::write(&path, format!("{}\n", line(98000, 875900))).unwrap();
    state.register(&json!({
        "id": "history-thread",
        "cwd": ".",
        "path": path.to_string_lossy(),
        "updatedAt": 200
    }));
    assert!(!state.sessions[id].runtime.usage_loaded);
    state.ensure_usage();
    ready
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert!(state.poll_server(&mut tx));
    assert_eq!(
        state.sessions[id].runtime.usage.unwrap().last.total,
        Some(98000)
    );
    assert_eq!(
        state.sessions[id].runtime.usage.unwrap().context_window,
        Some(875900)
    );
}
#[test]
fn automatic_retries_hold_queue_and_continue_sends_only_new_text() {
    let (mut state, requests) = connected();
    state.sessions[ChatId(0)]
        .input
        .draft
        .files
        .push(Attachment::File("example.txt".into()));
    state.sessions[ChatId(0)]
        .input
        .draft
        .quotes
        .push("quote".into());
    state.sessions[ChatId(0)].input.options.model = Some("simple".into());
    send(&mut state, "first", false);
    let first = requests.try_recv().unwrap();
    accept(&mut state, &first, "one");
    state.sessions[ChatId(0)].input.options.model = Some("voice".into());
    send(&mut state, "queued", false);
    state.sessions[ChatId(0)]
        .input
        .draft
        .text
        .insert("new draft");
    state.notification(ChatId(0),"error",&json!({"turnId":"one","willRetry":true,"error":{"message":"Gateway error","codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":502}}}}));
    let issue = state.current().turn_state.issue.as_ref().unwrap();
    assert_eq!(issue.code, Some(502));
    assert!(issue.retrying && requests.try_recv().is_err());
    state.notification(ChatId(0),"turn/completed",&json!({"turn":{"id":"one","status":"failed","error":{"message":"HTTP 503 Service Unavailable"}}}));
    let issue = state.current().turn_state.issue.as_ref().unwrap();
    assert_eq!(issue.code, Some(503));
    assert!(
        !issue.retrying && state.current().outbox.state.paused() && requests.try_recv().is_err()
    );
    state.retry(&mut Tx::default());
    let retry = requests.try_recv().unwrap();
    assert_eq!(retry["method"], "turn/start");
    assert_eq!(retry["params"]["threadId"], "thread");
    assert_eq!(retry["params"]["model"], "simple");
    assert_eq!(
        retry["params"]["input"],
        json!([{"type":"text","text":"继续"}])
    );
    state.retry(&mut Tx::default());
    assert!(requests.try_recv().is_err());
    accept(&mut state, &retry, "two");
    state.notification(
        ChatId(0),
        "error",
        &json!({"turnId":"two","willRetry":true,"error":{"message":"HTTP 429"}}),
    );
    assert_eq!(
        state.current().turn_state.issue.as_ref().unwrap().code,
        Some(429)
    );
    complete(&mut state, "two");
    assert!(state.current().turn_state.issue.is_none());
    assert_eq!(
        requests.try_recv().unwrap()["params"]["input"][0]["text"],
        "queued"
    );
    assert_eq!(state.current().input.draft.text.text, "new draft");
    assert!(requests.try_recv().is_err());
}
