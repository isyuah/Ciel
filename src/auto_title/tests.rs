use super::*;
use crate::attachments::Attachment;
use crate::chat::{Chat, Request as ChatRequest, SendMode};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use std::{
    sync::{
        Arc,
        mpsc::{self, Receiver},
    },
    time::Duration,
};

fn connected() -> (State, Receiver<Value>) {
    let (mut s, rx) = crate::test_support::connected();
    s.prefs.auto_title = Preferences {
        enabled: true,
        model: "deepseek".into(),
        effort: Some("none".into()),
        images: false,
    };
    (s, rx)
}

fn next(rx: &Receiver<Value>, method: &str) -> Value {
    let request = rx.try_recv().unwrap();
    assert_eq!(request["method"], method);
    request
}

fn reply(s: &mut State, request: &Value, result: Value) {
    s.receive(json!({"id":request["id"], "result":result}))
        .unwrap();
}

fn create(s: &mut State, rx: &Receiver<Value>, thread: Value, prompt: &str) -> Value {
    s.sessions.current_mut().input.draft.text.insert(prompt);
    s.submit(SendMode::Queue, &mut Tx::default());
    reply(s, &next(rx, "config/read"), json!({}));
    reply(s, &next(rx, "thread/start"), json!({"thread":thread}));
    next(rx, "turn/start")
}

fn complete(s: &mut State, thread: &str, turn: &str, status: &str) {
    s.receive(json!({"method":"turn/completed","params":{"threadId":thread,"turn":{"id":turn,"status":status}}})).unwrap();
}

fn first(s: &mut State, rx: &Receiver<Value>, thread: &str) {
    let req = create(s, rx, json!({"id":thread}), "修复滚动异常");
    reply(s, &req, json!({"turn":{"id":"a"}}));
    complete(s, thread, "a", "completed");
    poll(s, 1., &mut Tx::default());
}

fn start_result(worker: &str, model: &str) -> Value {
    json!({"thread":{"id":worker,"ephemeral":true,"threadSource":protocol::SOURCE},"model":model,"isolatedDynamicTools":true})
}

fn generate(s: &mut State, rx: &Receiver<Value>) -> Value {
    let start = next(rx, "thread/start");
    reply(s, &start, start_result("worker", "deepseek"));
    let turn = next(rx, "turn/start");
    reply(s, &turn, json!({"turn":{"id":"title"}}));
    turn
}

fn answer(s: &mut State, title: &str) {
    s.receive(json!({"method":"item/completed","params":{"threadId":"worker","turnId":"title","item":{"type":"agentMessage","phase":"final_answer","text":title}}})).unwrap();
    complete(s, "worker", "title", "completed");
}

fn picture(width: u32, height: u32) -> Arc<[u8]> {
    let pixels = vec![255; (width * height * 4) as usize];
    rune::image::encode_png_rgba8(width, height, &pixels)
        .unwrap()
        .into()
}

fn with_images(
    modes: Value,
    enabled: bool,
    files: Vec<Attachment>,
    text: &str,
) -> (State, Receiver<Value>) {
    let (mut s, rx) = connected();
    let (wake, events) = mpsc::channel();
    let waker: rune::Waker = Arc::new(move || {
        let _ = wake.send(());
    });
    s.cache = Some(rune::ImageCache::new(waker.clone()).into());
    s.waker = Some(waker);
    s.prefs.auto_title.images = enabled;
    s.config.models = vec![json!({"model":"deepseek", "inputModalities":modes})];
    let count = files.len();
    s.sessions.current_mut().input.draft.files = files;
    let req = create(&mut s, &rx, json!({"id":"new"}), text);
    assert!(req["params"]["input"].as_array().unwrap().len() >= count);
    reply(&mut s, &req, json!({"turn":{"id":"a"}}));
    assert!(rx.try_recv().is_err());
    complete(&mut s, "new", "a", "completed");
    loop {
        poll(&mut s, 1., &mut Tx::default());
        if s.auto_title.queue.is_empty() {
            break;
        }
        events.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    (s, rx)
}

#[test]
fn only_two_scaled_image_payloads_and_typed_text_reach_the_title_model() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("original.png");
    std::fs::write(&path, picture(1536, 64)).unwrap();
    let files = vec![
        Attachment::File("document.txt".into()),
        Attachment::Image(path),
        Attachment::Audio("music.wav".into()),
        Attachment::screenshot(picture(2, 3)),
        Attachment::screenshot(picture(4, 5)),
    ];
    let (mut s, rx) = with_images(json!(["text", "image"]), true, files, "请看看");
    let turn = generate(&mut s, &rx);
    let input = turn["params"]["input"].as_array().unwrap();
    assert_eq!(input.len(), 3);
    assert_eq!(input[0], json!({"type":"text", "text":"请看看"}));
    for (item, expected) in input[1..].iter().zip([(768, 32), (2, 3)]) {
        assert_eq!(item["type"], "image");
        assert_eq!(item.as_object().unwrap().len(), 2);
        let data = item["url"]
            .as_str()
            .unwrap()
            .strip_prefix("data:image/png;base64,")
            .unwrap();
        let png = STANDARD.decode(data).unwrap();
        assert_eq!(rune::image::png_rgba8(&png).unwrap().dimensions(), expected);
    }
}

#[test]
fn image_only_input_respects_model_modalities_and_skips_unreadable_images() {
    let good = Attachment::screenshot(picture(4, 5));
    let bad = Attachment::screenshot(Arc::from([0u8; 8]));
    for (modes, text) in [
        (json!(["text", "image"]), ""),
        (json!(["image"]), "仅主会话可见"),
    ] {
        let (mut s, rx) = with_images(modes, true, vec![bad.clone(), good.clone()], text);
        let turn = generate(&mut s, &rx);
        let input = turn["params"]["input"].as_array().unwrap();
        assert_eq!(input.len(), 1);
        assert_eq!(input[0]["type"], "image");
    }
    let (_, rx) = with_images(json!(["text", "image"]), true, vec![bad.clone()], "");
    assert!(rx.try_recv().is_err());
    let (_, rx) = with_images(json!(["image"]), false, vec![good.clone()], "仅主会话可见");
    assert!(rx.try_recv().is_err());
    for (modes, enabled, file) in [
        (json!(["text", "image"]), false, good.clone()),
        (json!(["text"]), true, good.clone()),
        (Value::Null, true, good),
        (json!(["text", "image"]), true, bad),
    ] {
        let (mut s, rx) = with_images(modes, enabled, vec![file], "文字");
        let turn = generate(&mut s, &rx);
        assert_eq!(
            turn["params"]["input"],
            json!([{"type":"text","text":"文字"}])
        );
    }
}

#[test]
fn image_permission_and_capabilities_are_rechecked_at_turn_start() {
    for revoke in [true, false] {
        let files = vec![Attachment::screenshot(picture(4, 5))];
        let (mut s, rx) = with_images(json!(["text", "image"]), true, files, "");
        let start = next(&rx, "thread/start");
        if revoke {
            s.prefs.auto_title.images = false;
        } else {
            s.config.models.clear();
        }
        reply(&mut s, &start, start_result("worker", "deepseek"));
        next(&rx, "thread/unsubscribe");
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn first_success_runs_once_with_isolated_tools_and_persists_to_the_original_thread() {
    let (mut s, rx) = connected();
    let prompt = "滚动卡顿".repeat(500);
    let req = create(&mut s, &rx, json!({"id":"new"}), &prompt);
    s.receive(json!({"method":"turn/started","params":{"threadId":"new","turn":{"id":"a"}}}))
        .unwrap();
    complete(&mut s, "new", "a", "completed");
    reply(&mut s, &req, json!({"turn":{"id":"a"}}));
    poll(&mut s, 1., &mut Tx::default());
    let start = next(&rx, "thread/start");
    let p = &start["params"];
    assert_eq!(p["model"], "deepseek");
    assert_eq!(p["config"]["model_reasoning_effort"], "none");
    assert_eq!(p["ephemeral"], true);
    assert_eq!(p["isolatedDynamicTools"], true);
    assert_eq!(p["sandbox"], "read-only");
    assert_eq!(p["approvalPolicy"], "never");
    assert_eq!(p["dynamicTools"], json!([]));
    assert_eq!(p["environments"], json!([]));
    let result = start_result("worker", "deepseek");
    s.receive(json!({"method":"thread/started","params":{"thread":result["thread"]}}))
        .unwrap();
    reply(&mut s, &start, result);
    let req = next(&rx, "turn/start");
    let p = &req["params"];
    assert_eq!(p["threadId"], "worker");
    assert_eq!(p["effort"], "none");
    assert_eq!(
        p["input"][0]["text"].as_str().unwrap().chars().count(),
        1024
    );
    s.receive(
        json!({"method":"turn/started","params":{"threadId":"worker","turn":{"id":"title"}}}),
    )
    .unwrap();
    complete(&mut s, "worker", "stale", "completed");
    answer(&mut s, "标题： “修复滚动卡顿”");
    reply(&mut s, &req, json!({"turn":{"id":"title"}}));
    assert_eq!(
        next(&rx, "thread/unsubscribe")["params"]["threadId"],
        "worker"
    );
    let name = next(&rx, "thread/name/set");
    assert_eq!(
        name["params"],
        json!({"threadId":"new","name":"修复滚动卡顿"})
    );
    assert!(s.current().meta.name.is_empty());
    reply(&mut s, &name, json!({}));
    assert_eq!(s.current().meta.name, "修复滚动卡顿");
    assert_eq!(s.sessions.len(), 1);
    s.sessions.current_mut().input.draft.text.insert("第二轮");
    s.submit(SendMode::Queue, &mut Tx::default());
    reply(&mut s, &next(&rx, "turn/start"), json!({"turn":{"id":"b"}}));
    complete(&mut s, "new", "b", "completed");
    poll(&mut s, 2., &mut Tx::default());
    assert!(rx.try_recv().is_err());
}

#[test]
fn disabled_unselected_named_child_and_unsuccessful_turns_skip_generation() {
    let defaults: Preferences = serde_json::from_value(json!({})).unwrap();
    assert!(!defaults.images);
    assert!(!defaults.enabled && defaults.model.is_empty() && defaults.effort.is_none());
    for (thread, status) in [
        (json!({"id":"disabled"}), "completed"),
        (json!({"id":"unselected"}), "completed"),
        (json!({"id":"named","name":"我的标题"}), "completed"),
        (
            json!({"id":"child","source":{"subAgent":{"thread_spawn":{}}}}),
            "completed",
        ),
        (json!({"id":"failed"}), "failed"),
        (json!({"id":"interrupted"}), "interrupted"),
    ] {
        let (mut s, rx) = connected();
        let thread_id = thread["id"].as_str().unwrap();
        if thread_id == "disabled" {
            s.prefs.auto_title.enabled = false;
        }
        if thread_id == "unselected" {
            s.prefs.auto_title.model = "  ".into();
        }
        let req = create(&mut s, &rx, thread.clone(), "first");
        reply(&mut s, &req, json!({"turn":{"id":"a"}}));
        complete(&mut s, thread_id, "a", status);
        poll(&mut s, 1., &mut Tx::default());
        assert!(rx.try_recv().is_err(), "{thread_id}");
    }
}

#[test]
fn older_servers_never_receive_the_prompt_without_an_isolation_acknowledgement() {
    let (mut s, rx) = connected();
    first(&mut s, &rx, "new");
    reply(
        &mut s,
        &next(&rx, "thread/start"),
        json!({"thread":{"id":"worker","ephemeral":true},"model":"deepseek"}),
    );
    next(&rx, "thread/unsubscribe");
    assert!(rx.try_recv().is_err());
}

#[test]
fn manual_save_beats_in_flight_generation_and_delayed_auto_name_notifications() {
    for saving in [false, true] {
        let (mut s, rx) = connected();
        first(&mut s, &rx, "new");
        generate(&mut s, &rx);
        let auto = saving.then(|| {
            answer(&mut s, "自动");
            next(&rx, "thread/unsubscribe");
            next(&rx, "thread/name/set")
        });
        s.chat_request(ChatRequest::Name, json!({"threadId":"new","name":"手动"}));
        if let Some(auto) = auto {
            assert!(rx.try_recv().is_err());
            reply(&mut s, &auto, json!({}));
        } else {
            next(&rx, "turn/interrupt");
            next(&rx, "thread/unsubscribe");
            answer(&mut s, "自动");
        }
        assert_eq!(next(&rx, "thread/name/set")["params"]["name"], "手动");
        for title in if saving {
            vec!["手动", "自动"]
        } else {
            vec!["手动"]
        } {
            s.receive(json!({"method":"thread/name/updated","params":{"threadId":"new","threadName":title}})).unwrap();
        }
        assert_eq!(s.current().meta.name, "手动");
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn concurrent_chats_serialize_and_late_results_after_a_timeout_are_ignored() {
    let (mut s, rx) = connected();
    first(&mut s, &rx, "one");
    generate(&mut s, &rx);
    s.sessions.active = s.sessions.push(Chat::default());
    first(&mut s, &rx, "two");
    assert!(rx.try_recv().is_err());
    poll(&mut s, 62., &mut Tx::default());
    next(&rx, "turn/interrupt");
    next(&rx, "thread/unsubscribe");
    answer(&mut s, "迟到");
    reply(
        &mut s,
        &next(&rx, "thread/start"),
        start_result("second", "deepseek"),
    );
    reply(
        &mut s,
        &next(&rx, "turn/start"),
        json!({"turn":{"id":"second-turn"}}),
    );
    s.receive(json!({"method":"turn/completed","params":{"threadId":"second","turn":{"id":"second-turn","status":"completed","items":[{"type":"agentMessage","text":"第二个标题"}]}}})).unwrap();
    next(&rx, "thread/unsubscribe");
    assert_eq!(
        next(&rx, "thread/name/set")["params"],
        json!({"threadId":"two","name":"第二个标题"})
    );
    assert!(rx.try_recv().is_err());
}

#[test]
fn preference_changes_deletion_and_remote_renames_cancel_the_worker() {
    for cause in ["model", "disabled", "thread/deleted", "thread/name/updated"] {
        let (mut s, rx) = connected();
        first(&mut s, &rx, "new");
        generate(&mut s, &rx);
        match cause {
            "model" => s.prefs.auto_title.model = "luna".into(),
            "disabled" => s.prefs.auto_title.enabled = false,
            method => {
                s.receive(json!({"method":method,"params":{"threadId":"new","threadName":"手动"}}))
                    .unwrap();
            }
        }
        poll(&mut s, 2., &mut Tx::default());
        next(&rx, "turn/interrupt");
        next(&rx, "thread/unsubscribe");
        answer(&mut s, "不应保存");
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn invalid_or_incomplete_answers_do_not_reach_name_set() {
    for text in ["", "多行\n标题", "<think>推理</think>", &"长".repeat(65)] {
        let (mut s, rx) = connected();
        first(&mut s, &rx, "new");
        generate(&mut s, &rx);
        answer(&mut s, text);
        next(&rx, "thread/unsubscribe");
        assert!(rx.try_recv().is_err());
    }
}

#[test]
fn model_default_and_explicit_low_do_not_inherit_the_chat_effort() {
    for (effort, expected) in [(None, "medium"), (Some("low"), "low")] {
        let (mut s, rx) = connected();
        s.config.models = vec![json!({"model":"luna", "defaultReasoningEffort":"medium"})];
        s.config.values = json!({"model_reasoning_effort":"high"});
        s.prefs.auto_title.model = "luna".into();
        s.prefs.auto_title.effort = effort.map(str::to_owned);
        first(&mut s, &rx, "new");
        let start = next(&rx, "thread/start");
        assert_eq!(
            start["params"]["config"]["model_reasoning_effort"],
            expected
        );
        reply(&mut s, &start, start_result("worker", "luna"));
        let turn = next(&rx, "turn/start");
        assert_eq!(turn["params"]["effort"].as_str(), effort);
        assert_eq!(s.config.values["model_reasoning_effort"], "high");
    }
}

#[test]
fn resumed_chats_and_late_start_replies_after_disconnect_do_not_schedule_turns() {
    let (mut s, rx) = connected();
    first(&mut s, &rx, "new");
    let start = next(&rx, "thread/start");
    s.disconnect(std::io::Error::other("offline"));
    let rx = crate::test_support::connect(&mut s);
    reply(&mut s, &start, start_result("worker", "deepseek"));
    s.sessions.current_mut().input.draft.text.insert("新问题");
    s.submit(SendMode::Queue, &mut Tx::default());
    let resume = next(&rx, "thread/resume");
    reply(&mut s, &resume, json!({"thread":{"id":"new"}}));
    reply(&mut s, &next(&rx, "turn/start"), json!({"turn":{"id":"b"}}));
    complete(&mut s, "new", "b", "completed");
    poll(&mut s, 2., &mut Tx::default());
    assert!(rx.try_recv().is_err());
}

#[test]
fn timeout_before_thread_id_is_known_only_unsubscribes_a_late_start() {
    let (mut s, rx) = connected();
    first(&mut s, &rx, "new");
    let start = next(&rx, "thread/start");
    poll(&mut s, 62., &mut Tx::default());
    reply(&mut s, &start, start_result("late", "deepseek"));
    assert_eq!(
        next(&rx, "thread/unsubscribe")["params"]["threadId"],
        "late"
    );
    assert!(rx.try_recv().is_err());
}

#[test]
fn early_worker_notification_is_enough_for_timeout_cleanup() {
    let (mut s, rx) = connected();
    first(&mut s, &rx, "new");
    let start = next(&rx, "thread/start");
    let worker = start_result("worker", "deepseek");
    s.receive(json!({"method":"thread/started","params":{"thread":worker["thread"]}}))
        .unwrap();
    poll(&mut s, 62., &mut Tx::default());
    assert_eq!(
        next(&rx, "thread/unsubscribe")["params"]["threadId"],
        "worker"
    );
    reply(&mut s, &start, worker);
    assert_eq!(s.sessions.len(), 1);
    assert!(rx.try_recv().is_err());
}

#[test]
fn unexpected_approval_is_rejected_without_creating_a_visible_chat() {
    let (mut s, rx) = connected();
    first(&mut s, &rx, "new");
    generate(&mut s, &rx);
    s.receive(json!({
        "id":"approval", "method":"item/commandExecution/requestApproval",
        "params":{"threadId":"worker", "turnId":"title"}
    }))
    .unwrap();
    let response = rx.try_recv().unwrap();
    assert_eq!(response["id"], "approval");
    assert!(response["error"].is_object());
    next(&rx, "turn/interrupt");
    next(&rx, "thread/unsubscribe");
    assert_eq!(s.sessions.len(), 1);
    assert!(s.current().turn_state.approvals.is_empty());
    assert!(!s.notices.has_error());
}

#[test]
fn background_rpc_errors_do_not_fail_chat_or_apply_unsaved_titles() {
    for failure in ["thread/start", "turn/start", "thread/name/set"] {
        let (mut s, rx) = connected();
        first(&mut s, &rx, "new");
        if failure == "turn/start" {
            reply(
                &mut s,
                &next(&rx, "thread/start"),
                start_result("worker", "deepseek"),
            );
        } else if failure == "thread/name/set" {
            generate(&mut s, &rx);
            answer(&mut s, "生成的标题");
            next(&rx, "thread/unsubscribe");
        }
        let req = next(&rx, failure);
        s.receive(json!({"id":req["id"],"error":{"message":"unavailable"}}))
            .unwrap();
        if failure == "turn/start" {
            next(&rx, "thread/unsubscribe");
        }
        assert!(s.current().meta.name.is_empty());
        assert!(!s.current().turn_state.failed);
        assert!(!s.notices.has_error());
        assert!(rx.try_recv().is_err());
    }
}
