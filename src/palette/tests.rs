use super::*;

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
fn palette_preview_can_open_full_search_with_the_same_query() {
    let mut rt = crate::app().headless_runtime((1000., 740.), rune::Env::new(true, 1.));
    let (server, rx) = crate::codex::Server::in_memory();
    rt.state.rpc.server = Some(server);
    rt.state.rpc.ready = true;
    rt.state.register(
        &serde_json::json!({"id":"a","name":"测试项目","preview":"开头\n这是后续的段落"}),
    );
    rt.frame(0.);
    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    rt.paste("后续");
    rt.frame(0.04);
    assert!(rt.find("palette-excerpt").is_some());
    rt.click("palette-full-text");
    assert!(
        rx.try_iter()
            .any(|v| v["method"] == "thread/search/stream" && v["params"]["searchTerm"] == "后续")
    );
}
