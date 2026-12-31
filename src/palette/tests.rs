use super::*;
use serde_json::json;

#[test]
fn enter_returns_to_the_previous_visit_even_after_clearing_a_filter() {
    let mut rt = crate::app().headless_runtime((840., 590.), rune::Env::new(true, 1.));
    crate::timeline::navigation_demo(&mut rt.state);
    rt.state.sessions[ChatId(1)].meta.updated = 900;
    rt.update(|s, tx| {
        s.select(ChatId(3), tx);
        s.select(ChatId(2), tx);
    });
    rt.frame(0.);
    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    assert!(rt.find("palette-preview-3").is_some());
    rt.key(Key::Up.into());
    rt.frame(0.02);
    assert!(rt.find("palette-preview-2").is_some());
    assert_eq!(rt.state.sessions.active, ChatId(2));
    rt.paste("字");
    rt.frame(0.02);
    rt.key(Key::Backspace.into());
    rt.frame(0.02);
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    assert_eq!(rt.state.sessions.active, ChatId(3));

    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    assert_eq!(rt.state.sessions.active, ChatId(2));
}

#[test]
fn terms_can_span_fields_but_project_filters_only_match_the_project() {
    let matches = |query| matches_query("检查视频解码", "Ciel Desktop", "缩放与中文排版", query);
    assert!(matches(" 排版  @CIEL  视解码 "));
    assert!(matches("缩放 desktop 视频"));
    assert!(!matches("视频 @排版"));
    assert!(!matches("@ciel 排版 字体"));
}

#[test]
fn command_prefix_disambiguates_a_command_from_a_matching_chat() {
    let mut rt = crate::app().headless_runtime((1000., 740.), rune::Env::new(true, 1.));
    crate::timeline::navigation_demo(&mut rt.state);
    rt.state.sessions[ChatId(1)].meta.name = "调整对话内查找".into();
    rt.frame(0.);
    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    rt.paste("对话内查找");
    rt.frame(0.02);
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    assert_eq!(rt.state.sessions.active, ChatId(1));

    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    rt.click("palette-commands");
    rt.frame(0.02);
    rt.paste(" 对话内查找");
    rt.frame(0.02);
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    assert!(rt.state.search.local.finding);
    assert_eq!(rt.presented_focus_key(), Some("find-text"));
}

#[test]
fn command_search_jumps_to_a_thread_without_editing_the_draft_or_sidebar_filter() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    crate::timeline::navigation_demo(&mut rt.state);
    rt.frame(0.);
    rt.click("search-threads");
    rt.paste("视频");
    rt.frame(0.02);
    assert!(rt.find("chat-2").is_some());
    assert!(rt.find("chat-1").is_none());
    rt.click("search");
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Palette));
    rt.key(Key::Escape.into());
    rt.frame(0.02);
    assert_eq!(rt.state.menu, None);
    rt.click("prompt");
    rt.paste("保留草稿");
    rt.key(Key::Left.into());
    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Palette));
    rt.paste("视解码");
    rt.frame(0.02);
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    assert_eq!(rt.state.sessions.active, ChatId(2));
    assert_eq!(
        rt.state.sessions[ChatId(0)].input.draft.text.text,
        "保留草稿"
    );
    assert_eq!(rt.state.nav.query.text, "视频");
    rt.click("clear-threads");
    rt.frame(0.02);
    assert!(rt.state.nav.query.text.is_empty());
    assert!(rt.find("chat-1").is_some());
}
#[test]
fn shift_enter_waits_for_ime_before_searching_the_full_text() {
    let mut rt = crate::app().headless_runtime((1000., 740.), rune::Env::new(true, 1.));
    let rx = crate::test_support::connect(&mut rt.state);
    rt.state.register(&json!({"id":"a", "name":"中文排版"}));
    rt.frame(0.);
    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    rt.paste("中文");
    rt.ime(rune::Ime::Preedit("pai".into(), None, vec![]));
    rt.frame(0.02);
    let mut search: KeyEvent = Key::Enter.into();
    search.mods.shift = true;
    rt.key(search.clone());
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Palette));

    rt.ime(rune::Ime::Preedit(String::new(), None, vec![]));
    rt.frame(0.02);
    rt.key(search);
    rt.frame(0.02);
    assert!(
        rx.try_iter()
            .any(|v| v["method"] == "thread/search/stream" && v["params"]["searchTerm"] == "中文")
    );
}

#[test]
fn palette_preview_can_open_full_search_with_the_same_query() {
    let mut rt = crate::app().headless_runtime((1000., 740.), rune::Env::new(true, 1.));
    let rx = crate::test_support::connect(&mut rt.state);
    rt.state
        .register(&json!({"id":"a","name":"测试项目","preview":"开头\n这是后续的段落"}));
    rt.frame(0.);
    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    rt.paste("测试 后续");
    rt.frame(0.04);
    assert!(rt.find("palette-excerpt").is_some());
    rt.click("palette-full-text");
    assert!(
        rx.try_iter()
            .any(|v| v["method"] == "thread/search/stream"
                && v["params"]["searchTerm"] == "测试 后续")
    );
}
