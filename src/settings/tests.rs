use super::*;

#[test]
fn terminal_size_follows_code_after_cancelling_or_resetting_an_override() {
    let mut s = State::new();
    s.panel.tab = Tab::Fonts;
    let mut rt = rune::Runtime::new(s, |s, _| view(s), (800., 760.), rune::Env::new(true, 1.));
    rt.frame(0.);
    rt.settle_all();
    let [x, y, width, height] = rt.presented("terminal-size").unwrap().0;
    let (x, y) = (x + width * 0.75, y + height / 2.);
    rt.pointer_down(x, y);
    rt.frame(0.05);
    rt.key(rune::Key::Escape.into());
    rt.pointer_up(x, y);
    rt.state.prefs.code_size = 16.;
    rt.frame(0.);
    assert_eq!(rt.state.prefs.terminal_font().size, 16.);

    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.);
    assert!(rt.state.prefs.terminal_font().size > 16.);
    rt.click("terminal-size-follow");
    assert_eq!(rt.state.prefs.terminal_font().size, 16.);
}

#[test]
fn every_settings_tab_can_be_opened() {
    let mut rt = rune::Runtime::new(
        State::new(),
        |s, _| tabs(s),
        (840., 590.),
        rune::Env::new(true, 1.),
    );
    for tab in TABS.into_iter().rev() {
        rt.click(&format!("tab-{tab:?}"));
        assert_eq!(rt.state.panel.tab, tab);
    }
}
#[test]
fn plugin_suggestions_can_be_reenabled_from_agent_settings() {
    let mut s = State::new();
    s.panel.tab = Tab::Agent;
    let mut rt = rune::Runtime::new(s, |s, _| view(s), (800., 760.), rune::Env::new(true, 1.));
    rt.frame(0.);
    rt.settle_all();
    let (x, y) = rt.find("plugin-suggestions-help").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.016);
    rt.frame(0.5);
    assert!(rt.help_tooltip().is_some());
    assert!(rt.state.prefs.disable_plugin_suggestions);
    rt.click("disable-plugin-suggestions");
    let saved = serde_json::to_value(&rt.state.prefs).unwrap();
    let prefs: crate::preferences::Preferences = serde_json::from_value(saved).unwrap();
    assert!(!prefs.disable_plugin_suggestions);
}

#[test]
fn resetting_a_segment_removes_the_local_override() {
    let (mut s, rx) = crate::test_support::connected();
    s.config.read(&json!({"config":{"model_verbosity":"low","approval_policy":"never"},"layers":[{"name":{"type":"user"},"version":"v1","config":{"model_verbosity":"low"}}]}));
    assert_eq!(s.config.value("approval_policy"), "never");
    assert!(s.config.explicit_value("approval_policy").is_null());
    let mut rt = rune::Runtime::new(
        s,
        |s, _| {
            fields::shared(
                s,
                FIELDS
                    .iter()
                    .position(|f| f.key == "model_verbosity")
                    .unwrap(),
            )
        },
        (700., 120.),
        rune::Env::new(true, 1.),
    );
    rt.click("default-model_verbosity");
    let req = rx.try_recv().unwrap();
    assert_eq!(
        req["params"]["edits"][0],
        json!({"keyPath":"model_verbosity","value":null,"mergeStrategy":"replace"})
    );
}
