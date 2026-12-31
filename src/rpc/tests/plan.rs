use super::*;

fn approve(button: &str) -> (State, Receiver<Value>) {
    let mut rt = rune::Runtime::new(
        State::new(),
        |s, _| crate::timeline::view(s, 720., 600., 1.),
        (820., 600.),
        rune::Env::new(true, 1.),
    );
    let s = &mut rt.state;
    s.setup(std::sync::Arc::new(|| {}));
    s.config.collaboration = true;
    s.sessions.threads.insert("source".into(), ChatId(0));
    s.sessions.current_mut().meta.thread = Some("source".into());
    s.set_plan(ChatId(0), true);
    let c = s.sessions.current_mut();
    c.session.subscription = crate::chat::Subscription::Subscribed;
    c.session.generative = Some(s.prefs.generative);
    c.workspace.project = "workspace".into();
    c.workspace.project_id = Some("project".into());
    c.input.options.model = Some("selected".into());
    c.input.options.controls.web_search = Some("live".into());
    c.input.options.controls.verbosity = Some("low".into());
    c.session.config = c.input.options.controls.config();
    c.history.snapshot(
        Item::parse(
            "t",
            &json!({"type":"plan", "id":"p", "text":"## 计划正文"}),
            false,
        )
        .unwrap(),
    );
    rt.frame(0.);
    rt.settle_all();
    let requests = crate::test_support::connect(&mut rt.state);
    let [x, y, w, h] = rt.find_all_by_role("button", button)[0].rect;
    rt.pointer_down(x + w / 2., y + h / 2.);
    rt.pointer_up(x + w / 2., y + h / 2.);
    rt.frame(1. / 60.);
    (rt.state, requests)
}

#[test]
fn approval_reuses_the_current_context_and_exits_plan_mode() {
    let (s, requests) = approve("批准并开始实现");
    let turn = requests.try_recv().unwrap();
    assert_eq!(turn["method"], "turn/start");
    let params = &turn["params"];
    assert_eq!(params["threadId"], "source");
    assert_eq!(params["collaborationMode"]["mode"], "default");
    assert!(!s.current().input.options.plan);
    assert!(!s.prefs.plan_threads.contains("source"));
    assert_eq!(
        params["input"],
        json!([{"type":"text","text":"请按上述已批准的计划开始实现，并验证结果。"}])
    );
}

#[test]
fn new_plan_thread_uses_project_instructions_and_approved_options() {
    let (mut s, requests) = approve("在新会话中执行");
    let read = requests.try_recv().unwrap();
    assert_eq!(read["method"], "config/read");
    assert_eq!(read["params"]["cwd"], "workspace");
    s.sessions.current_mut().input.options.controls.verbosity = Some("high".into());
    s.receive(
        json!({"id":read["id"],"result":{"config":{"developer_instructions":"project rules"}}}),
    )
    .unwrap();
    let start = requests.try_recv().unwrap();
    assert_eq!(start["method"], "thread/start");
    let params = &start["params"];
    assert_eq!(params["cwd"], "workspace");
    assert_eq!(params["projectId"], "project");
    assert_eq!(params["model"], "selected");
    assert_eq!(
        params["config"],
        json!({"web_search":"live", "model_verbosity":"low"})
    );
    assert_eq!(
        params["developerInstructions"],
        crate::parts::instructions("project rules", s.prefs.generative)
    );
    s.receive(json!({"id":start["id"],"result":{"thread":{"id":"dest","cwd":"workspace","projectId":"project","gitInfo":{"branch":"feature"}},"modelProvider":"provider"}})).unwrap();
    let prepare = requests.try_recv().unwrap();
    assert_eq!(prepare["method"], "thread/prepareApprovedPlan");
    assert_eq!(
        prepare["params"],
        json!({"threadId":"dest","markdown":"## 计划正文"})
    );
    let c = &s.sessions[s.sessions.threads["dest"]];
    assert_eq!(c.session.config, params["config"]);
    assert_eq!(c.session.generative, Some(s.prefs.generative));
    assert_eq!(c.workspace.branch, "feature");
    assert_eq!(c.runtime.provider.as_deref(), Some("provider"));
    assert!(s.current().input.options.plan);
    s.receive(json!({"id":prepare["id"],"result":{"prompt":"执行指令"}}))
        .unwrap();
    let turn = requests.try_recv().unwrap();
    assert_eq!(turn["method"], "turn/start");
    assert_eq!(turn["params"]["threadId"], "dest");
    assert_eq!(turn["params"]["input"][0]["text"], "执行指令");
    assert_eq!(turn["params"]["collaborationMode"]["mode"], "default");
}
