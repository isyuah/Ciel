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
