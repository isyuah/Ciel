use super::*;
use rune::Key;

#[test]
fn audio_tool_defaults_on_for_existing_preferences_and_can_be_disabled() {
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    rt.state.prefs = serde_json::from_value(json!({})).unwrap();
    rt.state.settings = true;
    rt.state.panel.tab = Tab::Models;
    rt.frame(0.);
    assert!(rt.state.prefs.expose_audio_tool);
    rt.click("expose-audio-tool");
    let saved = serde_json::to_value(&rt.state.prefs).unwrap();
    let prefs: crate::preferences::Preferences = serde_json::from_value(saved).unwrap();
    assert!(!prefs.expose_audio_tool);
}

#[test]
fn title_picker_uses_model_capabilities_and_keeps_session_and_defaults_separate() {
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    rt.state.settings = true;
    rt.state.panel.tab = Tab::Models;
    let defaults = json!({"model":"luna", "model_reasoning_effort":"high"});
    rt.state.config.values = defaults.clone();
    rt.state.config.models = vec![
        json!({"model":"deepseek", "inputModalities":["text"], "supportedReasoningEfforts":[{"reasoningEffort":"none"}]}),
        json!({
            "model":"luna", "defaultReasoningEffort":"high",
            "inputModalities":["text","image"],
            "supportedReasoningEfforts":[{"reasoningEffort":"low"}, {"reasoningEffort":"high"}]
        }),
    ];
    let chat = &mut rt.state.sessions.current_mut().input.options;
    chat.model = Some("deepseek".into());
    chat.effort = Some("none".into());
    rt.frame(0.);
    assert!(!rt.state.prefs.auto_title.enabled);

    rt.click("auto-title-enabled");
    assert!(rt.state.prefs.auto_title.model.is_empty());
    rt.click("auto-title-model");
    rt.click("model-deepseek");
    assert_eq!(rt.state.prefs.auto_title.model, "deepseek");
    assert_eq!(rt.state.prefs.auto_title.effort, None);
    rt.click("auto-title-images");
    assert!(!rt.state.prefs.auto_title.images);
    rt.click("auto-title-effort-none");
    assert_eq!(rt.state.prefs.auto_title.effort.as_deref(), Some("none"));

    rt.click("auto-title-model");
    rt.paste("luna");
    rt.frame(0.02);
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    assert_eq!(rt.state.prefs.auto_title.model, "luna");
    assert_eq!(rt.state.prefs.auto_title.effort, None);
    assert!(rt.find("auto-title-effort-none").is_none());
    rt.click("auto-title-images");
    assert!(rt.state.prefs.auto_title.images);
    rt.click("auto-title-effort-low");
    rt.click("auto-title-enabled");
    assert!(!rt.state.prefs.auto_title.enabled);
    rt.click("auto-title-enabled");
    assert_eq!(rt.state.prefs.auto_title.effort.as_deref(), Some("low"));
    rt.click("default-model");
    rt.click("model-deepseek");
    rt.key(Key::Escape.into());
    assert_eq!(rt.state.prefs.auto_title.model, "luna");
    assert_eq!(rt.state.prefs.auto_title.effort.as_deref(), Some("low"));
    rt.click("auto-title-default");
    assert_eq!(rt.state.prefs.auto_title.effort, None);
    assert!(rt.state.prefs.auto_title.images);
    rt.click("auto-title-model");
    rt.click("model-deepseek");
    assert!(!rt.state.prefs.auto_title.images);

    let chat = &rt.state.current().input.options;
    assert_eq!(chat.model.as_deref(), Some("deepseek"));
    assert_eq!(chat.effort.as_deref(), Some("none"));
    assert_eq!(rt.state.config.values, defaults);
}
