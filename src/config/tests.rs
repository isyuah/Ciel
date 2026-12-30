use super::*;
use crate::ChatId;
use serde_json::json;

#[test]
fn writes_are_bound_to_the_selected_config_version_and_reject_provider_fields() {
    let response = json!({
        "config": {"model": "gpt", "sandbox_mode": "workspace-write"},
        "layers": [{"name": {"type": "user", "profile": null}, "version": "v7", "config": {}}]
    });
    let mut config = Config::default();
    config.read(&response);

    let params = config
        .write_params(&[("model", json!("gpt-next"))])
        .unwrap();
    assert_eq!(params["expectedVersion"], "v7");
    assert_eq!(params["edits"][0]["keyPath"], "model");
    assert!(
        config
            .write_params(&[("model_provider", json!("custom"))])
            .is_err()
    );
}

#[test]
fn settings_requests_keep_the_protocol_method_mapping() {
    assert_eq!(
        Request {
            op: Op::Diagnostics,
            serial: 1
        }
        .method(),
        "server/diagnostics"
    );
    assert_eq!(
        Request {
            op: Op::Features,
            serial: 1
        }
        .method(),
        "experimentalFeature/list"
    );
    assert_eq!(
        Request {
            op: Op::Import,
            serial: 1
        }
        .method(),
        "externalAgentConfig/import"
    );
}

#[test]
fn automatic_compact_limit_uses_the_selected_model_catalog_and_precedence() {
    let dir = std::env::temp_dir().join(format!(
        "ciel-model-catalog-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("models.json"),
        serde_json::to_vec(&json!({"models":[
            {"slug":"anzhiyu/gpt-6.3-astra","auto_compact_token_limit":272000,"context_window":922000},
            {"slug":"ai-hub/gpt-6.3-astra","auto_compact_token_limit":500000,"context_window":1000000},
            {"slug":"window-only","context_window":400000}
        ]}))
        .unwrap(),
    )
    .unwrap();

    let mut state = State::new();
    state.config.home = Some(dir.clone());
    let (wake, ready) = std::sync::mpsc::channel();
    state.waker = Some(std::sync::Arc::new(move || wake.send(()).unwrap()));
    let refresh = |s: &mut State, path: Value| {
        layers::received(
            s,
            Op::UserRead,
            &json!({"config":{"model_catalog_json":path}}),
        )
        .unwrap();
    };
    refresh(&mut state, json!("models.json"));
    ready
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert!(poll_catalog(&mut state));
    assert!(!poll_catalog(&mut state));
    state.prefs.compact_meter = true;
    state.sessions[ChatId(0)].runtime.usage = Some(crate::chat::TokenUsage::parse(
        &json!({"modelContextWindow":875900,"last":{"totalTokens":136000}}),
    ));
    state.sessions[ChatId(0)].runtime.resolved_model = Some("anzhiyu/gpt-6.3-astra".into());
    assert_eq!(crate::tooltip::context(&state).percent(), Some(50.));
    state.sessions[ChatId(0)].input.options.model = Some("ai-hub/gpt-6.3-astra".into());
    assert_eq!(crate::tooltip::context(&state).percent(), Some(27.2));
    state.prefs.compact_meter = false;
    assert_eq!(
        crate::tooltip::context(&state).percent(),
        Some(13600000. / 875900.)
    );
    let config = &mut state.config;
    assert_eq!(
        config.context_window("anzhiyu/gpt-6.3-astra", &Default::default()),
        Some(922000)
    );
    assert_eq!(
        config.context_window(
            "anzhiyu/gpt-6.3-astra",
            &crate::chat::TokenUsage::parse(&json!({"modelContextWindow":875900}))
        ),
        Some(875900)
    );
    assert_eq!(
        config.context_window("window-only", &Default::default()),
        Some(400000)
    );
    assert_eq!(
        config.auto_compact_limit("window-only", &Default::default()),
        None
    );
    assert_eq!(
        config.auto_compact_limit("anzhiyu/gpt-6.3-astra", &Default::default()),
        Some(272000)
    );
    assert_eq!(
        config.auto_compact_limit("ai-hub/gpt-6.3-astra", &Default::default()),
        Some(500000)
    );
    assert_eq!(
        config.auto_compact_limit("other/model", &Default::default()),
        None
    );

    config.models =
        vec![json!({"model":"anzhiyu/gpt-6.3-astra","auto_compact_token_limit":400000})];
    assert_eq!(
        config.auto_compact_limit(
            "anzhiyu/gpt-6.3-astra",
            &crate::chat::TokenUsage::parse(&json!({"modelAutoCompactTokenLimit":420000}))
        ),
        Some(420000)
    );
    assert_eq!(
        config.auto_compact_limit("anzhiyu/gpt-6.3-astra", &Default::default()),
        Some(400000)
    );
    config.values["model_auto_compact_token_limit"] = json!(450000);
    assert_eq!(
        config.auto_compact_limit(
            "anzhiyu/gpt-6.3-astra",
            &crate::chat::TokenUsage::parse(&json!({"modelAutoCompactTokenLimit":420000}))
        ),
        Some(450000)
    );
    std::fs::write(
        dir.join("models.json"),
        json!({"models":[
            {"slug":"new","auto_compact_token_limit":12},
            {"slug":"zero","auto_compact_token_limit":0}
        ]})
        .to_string(),
    )
    .unwrap();
    refresh(&mut state, json!(dir.join("models.json")));
    ready
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    assert!(poll_catalog(&mut state));
    assert_eq!(
        state.config.auto_compact_limit("new", &Default::default()),
        Some(12)
    );
    assert_eq!(
        state.config.auto_compact_limit("zero", &Default::default()),
        None
    );
    refresh(&mut state, Value::Null);
    assert_eq!(
        state.config.auto_compact_limit("new", &Default::default()),
        None
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn settings_open_the_selected_layer_file() {
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    rt.state.settings = true;
    rt.state.panel.tab = Tab::Models;
    let dir = std::env::temp_dir().join(format!(
        "ciel-config-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    let file = dir.join("config.toml");
    rt.state
        .config
        .read(&json!({"layers":[{"name":{"type":"user","profile":null,"file":file}}]}));
    rt.frame(0.);
    assert_eq!(rt.state.config.file(), Some(file.clone()));
    let (wake, ready) = std::sync::mpsc::channel();
    rt.state
        .config
        .opening
        .set_waker(std::sync::Arc::new(move || wake.send(()).unwrap()));
    rt.click("open-config");
    ready
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    rt.frame(0.01);
    assert_eq!(rt.take_path_requests()[0].path, file);
    assert!(file.is_file());
    std::fs::write(&file, "# preserved").unwrap();
    rt.click("open-config");
    ready
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    rt.frame(0.02);
    assert_eq!(rt.take_path_requests()[0].path, file);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "# preserved");
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    let (x, y) = rt.find("open-config").unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(0.1);
    rt.click("copy-path");
    assert_eq!(clip.text().as_deref().map(String::as_str), file.to_str());
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
    rt.state.config.scope = Scope::Project;
    rt.state.config.project_root = Some("project".into());
    assert_eq!(
        rt.state.config.file().unwrap(),
        PathBuf::from("project/.codex/config.toml")
    );
}
