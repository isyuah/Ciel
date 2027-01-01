use super::*;

fn release_for_reload(state: &mut State, requests: &Receiver<Value>) -> Value {
    let release = requests.try_recv().unwrap();
    assert_eq!(release["method"], "thread/unsubscribe");
    state
        .receive(json!({"id":release["id"],"result":{"status":"unsubscribed"}}))
        .unwrap();
    let resume = requests.try_recv().unwrap();
    assert_eq!(resume["method"], "thread/resume");
    resume
}

fn reload_audio_tool(state: &mut State, requests: &Receiver<Value>, enabled: bool) {
    let resume = release_for_reload(state, requests);
    let config = &resume["params"]["config"];
    assert!(config.is_object());
    assert_eq!(config["mcp_servers.ciel_audio"].is_object(), enabled);
    state
        .receive(json!({"id":resume["id"],"result":{"thread":{"id":"thread"}}}))
        .unwrap();
}

#[test]
fn audio_tool_follows_declared_input_on_start_and_switches_at_turn_boundaries() {
    let (mut state, requests) = crate::test_support::connected();
    state.config.models = vec![json!({"model":"relay/custom", "inputModalities":["audio","text"]})];
    send(&mut state, "listen", SendMode::Queue);
    let read = requests.try_recv().unwrap();
    state
        .receive(json!({"id":read["id"],"result":{"config":{"model":"relay/custom"}}}))
        .unwrap();
    let start = requests.try_recv().unwrap();
    let server = &start["params"]["config"]["mcp_servers.ciel_audio"];
    assert_eq!(server["args"][0], "--ciel-audio-mcp");
    state
        .receive(
            json!({"id":start["id"],"result":{"model":"relay/custom","thread":{"id":"thread"}}}),
        )
        .unwrap();
    accept(&mut state, &requests.try_recv().unwrap(), "first");
    state.prefs.expose_audio_tool = false;
    send(&mut state, "next", SendMode::Queue);
    assert!(requests.try_recv().is_err());
    complete(&mut state, "first");
    let resume = release_for_reload(&mut state, &requests);
    assert_eq!(resume["params"]["config"], json!({}));
    state
        .receive(json!({"id":resume["id"],"error":{"message":"thread is closing"}}))
        .unwrap();
    assert!(requests.try_recv().is_err());
    state
        .receive(json!({"method":"thread/closed","params":{"threadId":"thread"}}))
        .unwrap();
    let retry = requests.try_recv().unwrap();
    assert_eq!(retry["method"], "thread/resume");
    assert_eq!(retry["params"], resume["params"]);
    state
        .receive(
            json!({"id":retry["id"],"result":{"model":"relay/custom","thread":{"id":"thread"}}}),
        )
        .unwrap();
    let next = requests.try_recv().unwrap();
    assert_eq!(next["method"], "turn/start");
    assert_eq!(next["params"]["input"][0]["text"], "next");
    assert!(requests.try_recv().is_err());
    assert!(state.current().outbox.queue.is_empty());
}

#[test]
fn failed_audio_tool_reload_keeps_the_queued_message_for_retry() {
    let (mut state, requests) = connected();
    state.sessions.current_mut().input.options.model = Some("voice".into());
    send(&mut state, "listen", SendMode::Queue);
    let release = requests.try_recv().unwrap();
    state
        .receive(json!({"id":release["id"],"error":{"message":"unsubscribe failed"}}))
        .unwrap();
    assert!(requests.try_recv().is_err());
    assert!(state.current().outbox.state.paused());
    state.sessions.current_mut().outbox.state.resume();
    state.advance(ChatId(0));
    reload_audio_tool(&mut state, &requests, true);
    let next = requests.try_recv().unwrap();
    assert_eq!(next["params"]["input"][0]["text"], "listen");
    assert!(requests.try_recv().is_err());
}

#[test]
fn echo_before_or_after_response_leaves_one_user_message() {
    for echo_first in [true, false] {
        let (mut state, requests) = connected();
        send(&mut state, "question", SendMode::Queue);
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
    c.session.subscription = crate::chat::Subscription::Inactive;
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
    send(&mut state, "first", SendMode::Queue);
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
    send(&mut state, "next", SendMode::Queue);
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
    send(&mut state, "first", SendMode::Queue);
    accept(&mut state, &requests.try_recv().unwrap(), "one");
    state.sessions[ChatId(0)].input.options.model = Some("voice".into());
    state.sessions[ChatId(0)]
        .input
        .draft
        .files
        .push(Attachment::Audio("note.wav".into()));
    send(&mut state, "second", SendMode::Queue);
    send(&mut state, "third", SendMode::Queue);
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
    send(&mut state, " updated", SendMode::Queue);
    reload_audio_tool(&mut state, &requests, true);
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
    send(&mut state, "start", SendMode::Queue);
    accept(&mut state, &requests.try_recv().unwrap(), "running");
    send(&mut state, "wait", SendMode::Queue);
    send(&mut state, "urgent", SendMode::Queue);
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
    send(&mut state, "first", SendMode::Queue);
    reload_audio_tool(&mut state, &requests, true);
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
    send(&mut state, "queued", SendMode::Queue);
    state.sessions[ChatId(0)].input.draft.files.push(voice);
    send(&mut state, "interrupting note", SendMode::Steer);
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
    reload_audio_tool(&mut state, &requests, false);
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
    send(&mut state, "first", SendMode::Queue);
    let first = requests.try_recv().unwrap();
    send(&mut state, "later", SendMode::Queue);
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
    send(&mut state, "queued", SendMode::Queue);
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
    send(&mut state, "hello", SendMode::Queue);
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
    send(&mut state, "first", SendMode::Queue);
    let first = requests.try_recv().unwrap();
    accept(&mut state, &first, "one");
    state.sessions[ChatId(0)].input.options.model = Some("voice".into());
    send(&mut state, "queued", SendMode::Queue);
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
    reload_audio_tool(&mut state, &requests, true);
    assert_eq!(
        requests.try_recv().unwrap()["params"]["input"][0]["text"],
        "queued"
    );
    assert_eq!(state.current().input.draft.text.text, "new draft");
    assert!(requests.try_recv().is_err());
}
