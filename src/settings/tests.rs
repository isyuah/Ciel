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
    for tab in all_tabs().rev() {
        rt.update(|_, tx| tx.scroll_into_view(format!("tab-{tab:?}")));
        rt.frame(0.05);
        rt.settle_all();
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

#[test]
fn settings_search_excludes_unrelated_scopes_and_previous_diagnostics() {
    let mut s = State::new();
    s.config.diagnostics.result = Some(json!({}));
    for (query, expected) in [
        ("界面缩放", Tab::Appearance),
        ("提示音", Tab::Notifications),
        ("外部编辑器", Tab::General),
        ("预发布", Tab::General),
        ("侧边栏模式", Tab::Sessions),
        ("悬停预览", Tab::Sessions),
        ("回答详细度", Tab::Models),
        ("昵称", Tab::Account),
        ("命令面板", Tab::Shortcuts),
    ] {
        let found: Vec<_> = all_tabs()
            .filter(|&tab| group(&s, tab, query).is_some())
            .collect();
        assert_eq!(found, [expected], "query={query}");
    }
    assert!(all_tabs().all(|tab| group(&s, tab, "xyzxyz").is_none()));
}

#[test]
fn render_scenario_enters_diagnostics_and_starts_streaming() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.frame(0.);
    for key in [
        "top-File",
        "file-settings",
        "tab-Diagnostics",
        "stress",
        "stream",
    ] {
        rt.click(key);
        rt.frame(0.12);
    }
    assert!(rt.state.stress && !rt.state.settings);
    assert!(rt.state.stream.playing());
    let start = rt.state.stream.end;
    let [x, y, width, height] = rt.presented("timeline").unwrap().0;
    let bottom = rt.scroll_offset_f64("timeline").unwrap().1;
    rt.wheel(x + width / 2., y + height / 2., 2400.);
    rt.frame(0.12);
    assert!(rt.state.stream.end > start);
    assert!(rt.scroll_offset_f64("timeline").unwrap().1 < bottom);
    rt.click("last");
    rt.frame(0.12);
    let max = rt.scroll_max_f64("timeline").unwrap().1;
    assert!(max > 0. && (rt.scroll_offset_f64("timeline").unwrap().1 - max).abs() < 1.);
}

#[test]
fn appearance_theme_follows_system_only_when_selected() {
    use crate::preferences::{Preferences, ThemeMode};
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    rt.state.settings = true;
    rt.state.panel.tab = Tab::Appearance;
    rt.frame(0.);
    rt.settle_all();
    rt.click("theme-light");
    rt.frame(0.05);
    assert!(!is_dark());
    assert_eq!(rt.state.prefs.theme, ThemeMode::Light);
    rt.click("theme-system");
    rt.frame(0.05);
    assert!(is_dark());
    let saved = serde_json::to_value(&rt.state.prefs).unwrap();
    let restored: Preferences = serde_json::from_value(saved).unwrap();
    assert_eq!(restored.theme, ThemeMode::System);
    rt.set_system_dark(false);
    rt.frame(0.05);
    assert!(!is_dark());
    rt.click("theme-dark");
    rt.frame(0.05);
    assert!(is_dark());
    assert_eq!(rt.state.prefs.theme, ThemeMode::Dark);
}

#[test]
fn accent_presets_hex_and_reset_work_from_appearance_settings() {
    let mut s = State::new();
    s.panel.tab = Tab::Appearance;
    let mut rt = rune::Runtime::new(s, |s, _| view(s), (840., 800.), rune::Env::new(true, 1.));
    rt.frame(0.);
    rt.settle_all();

    rt.update(|_, tx| tx.scroll_into_view("accent-preset-2"));
    rt.frame(0.05);
    let original = rt.state.prefs.accent;
    rt.click("accent-preset-2");
    let preset = rt.state.prefs.accent;
    assert_ne!(preset, original);
    assert_eq!(
        rt.state.config.accent_input.text,
        format!("#{:06x}", preset >> 8)
    );

    rt.state.config.accent_input = TextEdit::new("#0088ff");
    rt.frame(0.02);
    rt.click("preference-accent-apply");
    assert_eq!(rt.state.prefs.accent, 0x0088ffff);

    rt.click("preference-accent-reset");
    assert_eq!(rt.state.prefs.accent, original);
    assert!(rt.state.config.accent_input.text.is_empty());
}

#[test]
fn double_esc_toggle_and_codex_path_controls_update_preferences() {
    let mut s = State::new();
    s.panel.tab = Tab::Input;
    let mut rt = rune::Runtime::new(s, |s, _| view(s), (840., 760.), rune::Env::new(true, 1.));
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.state.prefs.double_esc);
    rt.click("double-esc");
    assert!(!rt.state.prefs.double_esc);

    rt.state.panel.tab = Tab::General;
    rt.state.prefs.codex_input = TextEdit::new("C:\\custom\\codex.exe");
    rt.frame(0.05);
    rt.settle_all();
    rt.click("desktop-codex-apply");
    assert_eq!(rt.state.prefs.codex, "C:\\custom\\codex.exe");

    rt.click("desktop-codex-reset");
    assert_eq!(rt.state.prefs.codex, "codex");
    assert_eq!(rt.state.prefs.codex_input.text, "codex");
}

#[test]
fn account_tab_shows_profile_avatar_clear_and_sessions_tab_toggles_timeline_prefs() {
    let mut s = State::new();
    s.panel.tab = Tab::Account;
    s.prefs.avatar = "C:\\temp\\avatar.png".into();
    let mut rt = rune::Runtime::new(s, |s, _| view(s), (840., 760.), rune::Env::new(true, 1.));
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.find("profile-clear-avatar").is_some());
    rt.click("profile-clear-avatar");
    assert!(rt.state.prefs.avatar.is_empty());
    rt.frame(0.);
    assert!(rt.find("profile-clear-avatar").is_none());

    rt.state.panel.tab = Tab::Sessions;
    rt.frame(0.05);
    rt.settle_all();
    let before = rt.state.prefs.follow_latest;
    rt.click("follow-latest");
    assert_eq!(rt.state.prefs.follow_latest, !before);
}
