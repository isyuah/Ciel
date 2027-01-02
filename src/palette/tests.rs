use super::*;
use serde_json::json;

#[test]
fn tab_cycles_between_task_chat_and_command_heads_and_opens_the_task() {
    let mut rt = crate::app().headless_runtime((1180., 900.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.state.prefs.tasks = crate::sidebar::TaskPreferences::decode(
        &serde_json::to_vec(&json!({
            "enabled": true, "groups": {"1":"改进搜索"}, "members": {"thread:a":1}, "sequence": 1,
            "collapsed": [1]
        }))
        .unwrap(),
    )
    .unwrap();
    rt.state.register(&json!({"id":"a", "name":"调整快捷键"}));
    rt.state.register(&json!({"id":"b", "name":"搜索文本"}));
    rt.frame(0.05);
    rt.key(Key::Command('k').into());
    rt.frame(0.05);
    rt.paste("搜索");
    rt.frame(0.05);
    let selected = |s: &State| {
        let p = &s.palette;
        p.entries[p.results[p.selected]].title.clone()
    };
    assert_eq!(selected(&rt.state), "改进搜索");
    let back = KeyEvent {
        key: Key::Tab,
        mods: rune::Mods::SHIFT,
    };
    for (event, name) in [
        (Key::Tab.into(), "搜索文本"),
        (Key::Down.into(), "调整快捷键"),
        (Key::Tab.into(), "全局搜索"),
        (Key::Tab.into(), "改进搜索"),
        (back.clone(), "全局搜索"),
        (back.clone(), "搜索文本"),
        (Key::Down.into(), "调整快捷键"),
        (back, "改进搜索"),
    ] {
        rt.key(event);
        rt.frame(0.05);
        assert_eq!(rt.presented_focus_key(), Some("palette-query"));
        assert_eq!(selected(&rt.state), name);
    }
    rt.key(Key::Enter.into());
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));
    assert!(rt.find("task-description").is_some());
}

#[test]
fn tab_reveals_offscreen_groups_and_wraps_back_to_the_first_chat() {
    let mut rt = crate::app().headless_runtime((920., 610.), rune::Env::new(true, 1.));
    for i in 0..100 {
        rt.state
            .register(&json!({"id":format!("id-{i}"),"name":format!("搜索 {i}")}));
    }
    rt.frame(0.05);
    rt.key(Key::Command('k').into());
    rt.frame(0.05);
    rt.paste("搜索");
    rt.frame(0.05);
    rt.key(Key::Tab.into());
    rt.frame(0.05);
    assert!(rt.scroll_offset_f64("palette-list").unwrap().1 > 3000.);
    rt.key(Key::Tab.into());
    rt.frame(0.05);
    assert_eq!(rt.scroll_offset_f64("palette-list").unwrap().1, 0.);
    rt.key(Key::Enter.into());
    rt.frame(0.05);
    assert_eq!(rt.state.current().title(), "搜索 0");
}

#[test]
fn shortcuts_switch_between_search_and_commands_in_place() {
    let mut rt = crate::app().headless_runtime((1000., 740.), rune::Env::new(true, 1.));
    rt.state.register(&json!({"id":"a", "name":"对话内查找"}));
    let commands = KeyEvent {
        key: Key::Command('p'),
        mods: rune::Mods::CTRL | rune::Mods::SHIFT,
    };
    rt.frame(0.);
    rt.key(commands.clone());
    rt.frame(0.02);
    assert_eq!(rt.state.palette.query.text, ">");
    rt.paste("对话内查找");
    rt.frame(0.02);
    assert_eq!(rt.state.palette.query.text, ">对话内查找");
    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    assert_eq!(rt.state.palette.query.text, "对话内查找");
    assert!(
        rt.state
            .palette
            .results
            .iter()
            .any(|&i| matches!(rt.state.palette.entries[i].action, Action::Chat(_)))
    );
    rt.key(commands);
    rt.frame(0.02);
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    assert!(rt.state.search.local.finding);
}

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
fn project_picker_completes_folders_and_opens_the_created_directory() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("子目录");
    std::fs::create_dir(&parent).unwrap();
    std::fs::write(dir.path().join("普通文件"), "test").unwrap();
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    rt.state.prefs.project_root = Some(dir.path().to_owned());
    rt.frame(0.);
    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    rt.paste(">新建项目");
    rt.frame(0.02);
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
    while rt.find("project-child-0").is_none() {
        rt.update_if(poll);
        rt.frame(0.02);
        assert!(std::time::Instant::now() < until);
        std::thread::yield_now();
    }
    assert!(rt.find("project-child-1").is_none());
    assert_eq!(rt.presented_focus_key(), Some("new-project-path"));
    rt.key(Key::Tab.into());
    rt.frame(0.02);
    assert_eq!(rt.presented_focus_key(), Some("new-project-path"));
    rt.key(KeyEvent {
        key: Key::Up,
        mods: rune::Mods::ALT,
    });
    rt.frame(0.02);
    while rt.find("project-child-0").is_none() {
        rt.update_if(poll);
        rt.frame(0.02);
        assert!(std::time::Instant::now() < until);
        std::thread::yield_now();
    }
    rt.click("project-child-0");
    rt.frame(0.02);
    rt.paste("新项目");
    rt.frame(0.02);
    assert_eq!(rt.presented_focus_key(), Some("new-project-path"));
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    while rt.state.menu.is_some() {
        rt.update_if(poll);
        assert!(std::time::Instant::now() < until);
        std::thread::yield_now();
    }
    assert!(parent.join("新项目").is_dir());
    let list = requests
        .try_iter()
        .find(|r| r["method"] == "project/list")
        .unwrap();
    rt.state
        .receive(json!({"id":list["id"],"result":{"data":[]}}))
        .unwrap();
    let create = requests
        .try_iter()
        .find(|r| r["method"] == "project/create")
        .unwrap();
    assert_eq!(
        create["params"]["roots"][0]["path"],
        json!(parent.join("新项目"))
    );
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

#[test]
fn empty_palette_caps_tasks_and_can_open_shortcuts_tab() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    let mut groups = serde_json::Map::new();
    for i in 1..=12 {
        groups.insert(i.to_string(), json!(format!("事项 {i}")));
    }
    rt.state.prefs.tasks = crate::sidebar::TaskPreferences::decode(
        &serde_json::to_vec(&json!({
            "enabled": true,
            "groups": groups,
            "members": {},
            "sequence": 12
        }))
        .unwrap(),
    )
    .unwrap();
    rt.frame(0.02);
    rt.key(Key::Command('k').into());
    rt.frame(0.02);
    let task_count = rt
        .state
        .palette
        .results
        .iter()
        .filter(|&&i| matches!(rt.state.palette.entries[i].action, Action::Task(_)))
        .count();
    assert_eq!(task_count, 8);

    rt.paste(">查看快捷键");
    rt.frame(0.02);
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    assert!(rt.state.settings);
    assert_eq!(rt.state.panel.tab, Tab::Shortcuts);
}
