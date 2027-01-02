use super::*;

#[test]
fn output_find_routes_by_focus_and_scrolls_to_decoded_command_hits() {
    let mut rt = crate::app().headless_runtime((1120., 780.), Env::new(true, 1.));
    let _requests = test_support::connect(&mut rt.state);
    let chat = rt.state.sessions.active;
    let text = format!(
        "{}前\x1b[32m目标\x1b[0m\n{}后目标\n{}",
        "prefix\n".repeat(65),
        "middle\n".repeat(100),
        "last\n".repeat(60)
    );
    rt.state.sessions[chat].history.event("item/completed",&json!({"turnId":"turn","item":{"type":"commandExecution","id":"cmd","command":"cargo check","aggregatedOutput":text,"status":"completed"}}),false);
    rt.frame(0.);
    rt.update(new_terminal);
    rt.frame(0.02);
    rt.settle_all();
    rt.state
        .workbench
        .terminal(1)
        .unwrap()
        .screen
        .feed(text.as_bytes());
    rt.key(Key::Command('f').into());
    rt.frame(0.02);
    rt.paste("目标");
    rt.frame(0.02);
    let screen = &rt.state.workbench.terminals[&1].screen;
    assert_eq!(screen.find.as_ref().unwrap().query.count, 2);
    assert!(screen.scrolled());
    rt.key(Key::Escape.into());
    rt.frame(0.02);
    assert!(rt.state.workbench.terminals[&1].screen.find.is_none());
    rt.update(show_commands);
    rt.frame(0.02);
    rt.settle_all();
    rt.click("show-command-turn/cmd");
    rt.frame(0.02);
    rt.settle_all();
    rt.key(Key::Command('f').into());
    rt.frame(0.02);
    rt.paste("目标");
    for step in 0..2 {
        if step == 1 {
            rt.key(Key::Enter.into());
        }
        rt.frame(0.02);
        rt.settle_all();
        let query = &rt.state.workbench.panels[&chat]
            .jobs
            .find
            .as_ref()
            .unwrap()
            .query;
        assert_eq!((query.pos, query.count), (step, 2));
        assert_command_hit_visible(&rt);
    }
}

fn assert_command_hit_visible(rt: &rune::Runtime<State>) {
    let view = rt.presented("agent-output").unwrap().0;
    let hit = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("command-hit"))
        .expect("mounted command hit")
        .rect;
    assert!(
        hit[1] >= view[1] + 70. && hit[1] + hit[3] <= view[1] + view[3],
        "{hit:?} {view:?}"
    );
}

#[test]
fn command_records_find_decoded_output_and_follow_live_status() {
    fn wait_for(rt: &mut rune::Runtime<State>, key: &str) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
        loop {
            rt.update_if(poll);
            rt.frame(0.02);
            if rt.find(key).is_some() {
                rt.settle_all();
                return;
            }
            assert!(std::time::Instant::now() < until, "missing {key}");
            std::thread::yield_now();
        }
    }
    let mut rt = crate::app().headless_runtime((1120., 780.), Env::new(true, 1.));
    let _requests = test_support::connect(&mut rt.state);
    let chat = rt.state.sessions.active;
    let history = &mut rt.state.sessions[chat].history;
    let body = format!(
        "{}E\x1b[31mrror\x1b[0m: 缺少参数\n{}",
        "ok\n".repeat(90),
        "tail\n".repeat(70)
    );
    history.event(
        "item/completed",
        &json!({"turnId":"t", "item":{
            "type":"commandExecution", "id":"failed", "command":"cargo check",
            "aggregatedOutput":body, "exitCode":1, "status":"completed"
        }}),
        false,
    );
    // The matching output predates the first batch of command records.
    for i in 0..256 {
        history.event("item/completed", &json!({"turnId":"t", "item":{
            "type":"commandExecution", "id":format!("other-{i}"), "command":"pwd", "status":"completed"
        }}), false);
    }
    history.event(
        "item/completed",
        &json!({"turnId":"t", "item":{
            "type":"commandExecution", "id":"ok", "command":"rg Error", "status":"completed"
        }}),
        false,
    );
    history.event(
        "item/started",
        &json!({"turnId":"t", "item":{
            "type":"commandExecution", "id":"live", "command":"cargo test", "status":"inProgress"
        }}),
        false,
    );
    rt.frame(0.);
    rt.update(show_commands);
    rt.frame(0.02);
    rt.settle_all();
    rt.key(Key::Command('f').into());
    rt.frame(0.02);
    assert_eq!(rt.presented_focus_key(), Some("command-search"));
    rt.paste("error");
    wait_for(&mut rt, "output-excerpt");
    assert!(rt.find("show-command-t/ok").is_some());
    assert!(rt.find("show-command-t/live").is_none());
    rt.click("commands-failed");
    rt.frame(0.02);
    rt.settle_all();
    assert!(rt.find("show-command-t/ok").is_none());
    rt.click("show-command-t/failed");
    rt.frame(0.02);
    rt.settle_all();
    assert_eq!(rt.presented_focus_key(), Some("output-find"));
    assert_command_hit_visible(&rt);
    rt.click("back-to-commands");
    rt.frame(0.02);
    rt.settle_all();
    assert!(rt.find("output-excerpt").is_some());
    assert!(rt.find("show-command-t/ok").is_none());
    rt.click("commands-running");
    rt.frame(0.02);
    rt.settle_all();
    assert!(rt.find("show-command-t/live").is_none());
    rt.update(|s, _| {
        s.sessions[chat].history.event(
            "item/commandExecution/outputDelta",
            &json!({"turnId":"t","itemId":"live","delta":"new ERROR"}),
            false,
        );
    });
    wait_for(&mut rt, "show-command-t/live");
    rt.update(|s, _| {
        s.sessions[chat].history.event(
            "item/completed",
            &json!({"turnId":"t", "item":{
                "type":"commandExecution", "id":"live", "command":"cargo test", "status":"completed"
            }}),
            false,
        );
    });
    rt.frame(0.02);
    rt.settle_all();
    assert!(rt.find("show-command-t/live").is_none());
    rt.click("commands-success");
    wait_for(&mut rt, "show-command-t/live");
    assert!(rt.find("show-command-t/ok").is_some());
    assert!(rt.find("show-command-t/failed").is_none());
    rt.key(Key::Command('f').into());
    rt.frame(0.02);
    rt.key(Key::Escape.into());
    rt.frame(0.02);
    rt.settle_all();
    assert!(rt.find("show-command-t/other-255").is_some());
}

#[test]
fn rerun_preserves_the_original_command_and_directory_until_spawn_completes() {
    let mut rt = crate::app().headless_runtime((1120., 780.), Env::new(true, 1.));
    let requests = test_support::connect(&mut rt.state);
    let dir = tempfile::tempdir().unwrap();
    let command = "运行  demo --flag ";
    let chat = rt.state.sessions.active;
    let history = &mut rt.state.sessions[chat].history;
    history.event(
        "item/started",
        &json!({"turnId":"t","item":{
            "type":"commandExecution","id":"cmd","command":command,"cwd":dir.path()
        }}),
        false,
    );
    history.event(
        "item/completed",
        &json!({"turnId":"t","item":{
            "type":"commandExecution","id":"cmd","status":"completed","exitCode":0
        }}),
        false,
    );
    rt.update(show_commands);
    rt.frame(0.);
    rt.settle_all();
    rt.click("rerun-t/cmd");
    rt.frame(0.);
    rt.settle_all();
    let spawn = requests
        .try_iter()
        .find(|r| r["method"] == "process/spawn")
        .unwrap();
    assert_eq!(spawn["params"]["cwd"], json!(dir.path()));
    rt.state
        .receive(json!({"id":spawn["id"],"result":{}}))
        .unwrap();
    let input = requests
        .try_iter()
        .find(|r| r["method"] == "process/writeStdin")
        .unwrap();
    assert_eq!(
        input["params"]["processHandle"],
        spawn["params"]["processHandle"]
    );
    assert_eq!(
        input["params"]["deltaBase64"],
        STANDARD.encode(format!("{command}\r"))
    );
}

#[test]
fn command_card_opens_workspace_and_quotes_only_selected_lines() {
    let mut rt = crate::app().headless_runtime((1120., 780.), Env::new(true, 1.));
    let _requests = test_support::connect(&mut rt.state);
    let chat = rt.state.sessions.active;
    let history = &mut rt.state.sessions[chat].history;
    history.event(
        "item/completed",
        &json!({"turnId":"t", "item":{
            "type":"commandExecution", "id":"cmd", "command":"cargo check", "status":"completed",
            "aggregatedOutput":"skip \x1b[32mfirst\x1b[0m\nsecond skip\nlast"
        }}),
        false,
    );
    history.expand(0);
    rt.frame(0.);
    rt.settle_all();
    rt.click("open-command-t/cmd");
    rt.frame(0.02);
    rt.settle_all();
    assert!(rt.find("agent-output").is_some());
    let output_line = |line: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.path.contains("command-log") && e.text.as_deref() == Some(line))
            .expect("visible output line")
            .path
    };
    let first = output_line("skip first");
    let second = output_line("second skip");
    rt.update(|_, tx| tx.select_text_span(first, 5, second, 6));
    rt.frame(0.02);
    rt.settle_all();
    rt.update(|_, tx| assert_eq!(tx.text_selection().unwrap().text(), "first\nsecond"));
    rt.click("quote-command");
    rt.frame(0.02);
    assert_eq!(
        crate::references::input(&rt.state.current().input.draft.text, &[]).0,
        "first\nsecond"
    );
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
}

#[test]
fn background_commands_survive_turn_end_and_are_scoped_to_the_original_chat() {
    let mut rt = crate::app().headless_runtime((840., 590.), Env::new(true, 1.));
    let requests = test_support::connect(&mut rt.state);
    let chat = rt.state.sessions.active;
    rt.state.sessions[chat].meta.thread = Some("thread".into());
    rt.state.sessions[chat].history.event("item/completed",&json!({"turnId":"turn","item":{"type":"commandExecution","id":"cmd","command":"cargo check","aggregatedOutput":"\x1b[32mOK\x1b[0m","status":"completed"}}),false);
    rt.frame(0.);
    rt.update(show_commands);
    rt.frame(0.1);
    let list = requests
        .try_iter()
        .find(|e| e["method"] == "thread/backgroundTerminals/list")
        .unwrap();
    rt.state.receive(json!({"id":list["id"],"result":{"data":[{"processId":"42","itemId":"cmd","cwd":"dir","command":"cargo check"}],"nextCursor":"more"}})).unwrap();
    let more = requests.try_recv().unwrap();
    assert_eq!(more["params"]["cursor"], "more");
    rt.update(|s, _| {
        s.receive(json!({"id":more["id"],"result":{"data":[]}}))
            .unwrap();
    });
    rt.frame(0.2);
    assert!(rt.find("job-42").is_some());
    rt.click("terminate-42");
    rt.frame(0.21);
    rt.click("confirm-terminate-42");
    rt.frame(0.22);
    let stop = requests
        .try_iter()
        .find(|e| e["method"] == "thread/backgroundTerminals/terminate")
        .unwrap();
    assert_eq!(
        stop["params"],
        json!({"threadId":"thread","processId":"42"})
    );
    rt.update(|s, _| {
        s.receive(json!({"id":stop["id"],"result":{"terminated":true}}))
            .unwrap();
    });
    let refresh = requests.try_recv().unwrap();
    rt.update(|s, _| {
        s.receive(json!({"id":refresh["id"],"result":{"data":[]}}))
            .unwrap();
    });
    rt.frame(0.23);
    assert!(rt.find("job-42").is_none());
    rt.click("show-command-turn/cmd");
    rt.frame(0.3);
    rt.click("quote-command");
    rt.frame(0.4);
    assert_eq!(
        crate::references::input(&rt.state.current().input.draft.text, &[]).0,
        "OK"
    );
    assert!(rt.state.workbench.terminals.is_empty());
}
