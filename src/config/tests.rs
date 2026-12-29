use super::*;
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
