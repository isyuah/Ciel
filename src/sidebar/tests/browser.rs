use super::*;
use crate::Menu;
use rune::{Env, Key};
use serde_json::json;

fn projects(size: (f32, f32), floating: bool) -> rune::Runtime<State> {
    let mut rt = crate::app().headless_runtime(size, Env::new(true, 1.));
    let s = &mut rt.state;
    s.prefs.project_flyout = floating;
    catalog::response(
        s,
        Request::Projects(0),
        &json!({"data":[
            {"id":"ciel","name":"Ciel","roots":[{"path":"D:/Ciel"}]},
            {"id":"other","name":"LumaPane","roots":[{"path":"D:/LumaPane"}]}
        ]}),
    )
    .unwrap();
    for i in 1..=8 {
        let project = if i == 8 { "other" } else { "ciel" };
        let name = [
            "发布流程检查",
            "代码架构优化",
            "Markdown 链接渲染",
            "视频壁纸解码",
            "滚动性能优化",
            "性能问题排查",
            "侧边栏交互设计",
            "窗口管理",
        ][i - 1];
        s.register(&json!({"id":format!("thread-{i}"),"name":name,"projectId":project,"updatedAt":now() - (8-i) as i64*1800,"cwd":format!("D:/{project}"),"preview":"帮我分析这个问题，看看有哪些改进方案。"}));
        s.sessions[ChatId(i)].history.loaded = true;
    }
    rt.frame(0.);
    rt.click("nav-projects");
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.1);
    rt
}

#[test]
fn project_directory_limits_roots_and_full_view_includes_grouped_threads() {
    let mut rt = projects((1120., 800.), false);
    let inline = listing::entries(&rt.state)
        .iter()
        .filter_map(|row| match row {
            listing::Entry::Chat(id, 1, ..) => Some(id.0),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(inline, [7, 6, 5, 4, 3, 8]);
    rt.update(|s, _| {
        s.prefs.pinned.insert("thread-1".into());
        s.nav.catalog.sections =
            serde_json::from_value(json!([{"id":"team","name":"团队"}])).unwrap();
        catalog::set_section(s, ChatId(2), Some("team"));
        s.nav.invalidate();
    });
    rt.frame(0.12);
    rt.click("browse-project:ciel");
    rt.frame(0.15);
    assert!(rt.find("chat-8").is_none());
    for id in 1..=7 {
        assert!(rt.find(&format!("chat-{id}")).is_some());
    }
    assert_eq!(rt.state.sessions.active, ChatId(0));
    rt.click("project-back");
    rt.frame(0.2);
    assert!(rt.find("chat-8").is_some());
    assert_eq!(rt.state.sessions.active, ChatId(0));
}

#[test]
fn flyout_preview_filter_dock_and_return_do_not_visit_a_chat() {
    let mut rt = projects((1240., 800.), true);
    assert!(rt.find("chat-7").is_none());
    rt.click("folder-ciel");
    rt.frame(0.12);
    rt.settle_all();
    rt.frame(0.15);
    assert_eq!(rt.state.menu, Some(Menu::ProjectBrowser));
    assert_eq!(rt.presented_focus_key(), Some("project-search"));
    let (x, y) = rt.find("chat-4").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.17);
    assert!(rt.find("project-preview-4").is_some());
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(0.18);
    assert_eq!(rt.state.menu, Some(Menu::Sidebar));
    assert!(rt.find("chat-actions").is_some());
    rt.key(Key::Escape.into());
    rt.frame(0.19);
    assert_eq!(rt.state.menu, Some(Menu::ProjectBrowser));
    assert!(rt.find("project-preview-4").is_some());
    rt.paste("性能");
    rt.frame(0.2);
    assert!(rt.find("chat-7").is_none());
    assert!(rt.find("chat-6").is_some());
    rt.key(Key::Down.into());
    rt.frame(0.24);
    assert!(rt.find("project-preview-5").is_some());
    rt.click("dock-project");
    rt.frame(0.3);
    assert!(rt.state.menu.is_none());
    assert!(rt.find("chat-7").is_none());
    assert!(rt.find("chat-5").is_some());
    rt.click("project-back");
    rt.frame(0.35);
    assert!(rt.find("folder-ciel").is_some());
    assert_eq!(rt.state.sessions.active, ChatId(0));
    assert!(rt.state.prefs.visits.is_empty());
}

#[test]
fn flyout_switches_projects_by_click_and_opens_only_the_chosen_result() {
    let mut rt = projects((840., 590.), true);
    rt.click("folder-ciel");
    rt.frame(0.12);
    rt.click("folder-other");
    rt.frame(0.15);
    assert!(rt.find("chat-8").is_some());
    assert!(rt.find("chat-7").is_none());
    rt.key(Key::Escape.into());
    rt.frame(0.2);
    assert!(rt.state.menu.is_none());
    assert!(rt.state.prefs.visits.is_empty());
    rt.click("folder-ciel");
    rt.frame(0.25);
    rt.paste("壁纸");
    rt.frame(0.3);
    rt.key(Key::Enter.into());
    rt.frame(0.4);
    assert_eq!(rt.state.sessions.active, ChatId(4));
    assert!(rt.state.menu.is_none());
    assert_eq!(rt.state.prefs.visits.len(), 1);
}

#[test]
fn scrolling_history_loads_one_page_and_leaves_failed_pages_for_retry() {
    for task_mode in [false, true] {
        let mut rt = crate::app().headless_runtime((1120., 730.), Env::new(true, 1.));
        let requests = crate::test_support::connect(&mut rt.state);
        let next = || requests.try_iter().find(|r| r["method"] == "thread/list");
        rt.update(|s, tx| {
            s.prefs.project_view = false;
            set_task_mode(s, usize::from(task_mode), tx);
            s.threads();
            let data: Vec<_> = (0..40)
                .map(|i| json!({"id": format!("old-{i}"), "updatedAt":1}))
                .collect();
            s.receive(
                json!({"id":next().unwrap()["id"],"result":{"data":data, "nextCursor":"older"}}),
            )
            .unwrap();
        });
        rt.frame(0.05);
        if task_mode {
            rt.click("task-heading-Settled");
            rt.frame(0.05);
        }
        rt.settle_all();
        rt.frame(0.05);
        let (x, y) = rt.find("history").unwrap();
        rt.wheel(x, y, -180.);
        rt.frame(0.05);
        assert!(next().is_none());
        rt.wheel(x, y, -5000.);
        rt.frame(0.05);
        let page = next().unwrap();
        assert_eq!(page["params"]["cursor"], "older");
        rt.wheel(x, y, 400.);
        rt.frame(0.05);
        rt.wheel(x, y, -400.);
        rt.frame(0.05);
        assert!(next().is_none());
        rt.update(|s, _| {
            s.receive(json!({"id":page["id"],"error":{"code":-1,"message":"列表加载失败"}}))
                .unwrap();
        });
        rt.frame(0.05);
        rt.wheel(x, y, 400.);
        rt.frame(0.05);
        rt.wheel(x, y, -400.);
        rt.frame(0.05);
        assert!(next().is_none());
        let more = if task_mode { "task-more" } else { "nav-more" };
        rt.click(more);
        let retry = next().unwrap();
        assert_eq!(retry["params"]["cursor"], "older");
        rt.update(|s, _| {
            let data: Vec<_> = (0..20)
                .map(|i| json!({"id": format!("older-{i}"), "updatedAt":1}))
                .collect();
            s.receive(json!({"id":retry["id"],"result":{"data":data,"nextCursor":"final"}}))
                .unwrap();
        });
        rt.frame(0.05);
        assert!(next().is_none());
        rt.wheel(x, y, -5000.);
        rt.frame(0.05);
        let last = next().unwrap();
        assert_eq!(last["params"]["cursor"], "final");
        rt.update(|s, _| {
            s.receive(json!({"id":last["id"],"result":{"data":[{"id":"last"}]}}))
                .unwrap();
        });
        rt.frame(0.05);
        assert!(rt.state.sessions.threads.contains_key("last"));
        assert!(rt.find(more).is_none());
        assert!(!rt.state.notices.has_error());
    }
}

#[test]
fn project_and_archive_scrolling_use_separate_cursors() {
    let mut rt = projects((1120., 730.), true);
    let requests = crate::test_support::connect(&mut rt.state);
    let next = || requests.try_iter().find(|r| r["method"] == "thread/list");
    rt.state.sessions.cursor = Some("global".into());
    rt.click("folder-ciel");
    rt.frame(0.05);
    for (list, cursor) in [("browser-history", "project"), ("history", "archived")] {
        let first = next().unwrap_or_else(|| panic!("{cursor}: missing initial request"));
        rt.update(|s, _| {
            let data: Vec<_> = (0..40)
                .map(|i| json!({"id": format!("{cursor}-{i}"), "projectId":"ciel"}))
                .collect();
            s.receive(json!({"id":first["id"],"result":{"data":data,"nextCursor":cursor}}))
                .unwrap();
        });
        rt.frame(0.05);
        rt.settle_all();
        rt.frame(0.05);
        assert_eq!(rt.scroll_offset_f64(list).unwrap().1, 0.);
        let (x, y) = rt.find(list).unwrap();
        rt.wheel(x, y, -5000.);
        rt.frame(0.05);
        let page = next().unwrap_or_else(|| panic!("{cursor}: missing next page"));
        assert_eq!(page["params"]["cursor"], cursor);
        assert_eq!(page["params"]["projectId"], first["params"]["projectId"]);
        assert_eq!(page["params"]["archived"], first["params"]["archived"]);
        assert_eq!(rt.state.sessions.cursor.as_deref(), Some("global"));
        if cursor == "project" {
            rt.key(Key::Escape.into());
            rt.frame(0.05);
            rt.click("archives");
            rt.frame(0.05);
        }
    }
}

#[test]
fn project_pages_survive_docking_and_ignore_stale_replies_from_other_projects() {
    let mut rt = projects((1160., 800.), true);
    let rx = crate::test_support::connect(&mut rt.state);
    rt.state.sessions.cursor = Some("global".into());
    let request = || {
        rx.try_iter()
            .find(|r| r["method"] == "thread/list")
            .unwrap()
    };
    rt.click("folder-ciel");
    rt.frame(0.15);
    let first = request();
    assert_eq!(first["params"]["projectId"], "ciel");
    rt.click("folder-other");
    rt.frame(0.17);
    let second = request();
    assert_eq!(second["params"]["projectId"], "other");
    rt.update(|s, _| {
        s.receive(json!({"id":first["id"],"result":{"data":[],"nextCursor":"wrong"}})).unwrap();
        s.receive(json!({"id":second["id"],"result":{"data":[{"id":"9","projectId":"other","name":"更早的会话"}],"nextCursor":"next"}})).unwrap();
    });
    rt.frame(0.2);
    rt.click("dock-project");
    rt.frame(0.25);
    rt.click("browser-more");
    let third = request();
    assert_eq!(third["params"]["cursor"], "next");
    assert_eq!(rt.state.sessions.cursor.as_deref(), Some("global"));
    rt.update(|s, _| {
        s.receive(json!({"id":third["id"],"result":{"data":[]}}))
            .unwrap();
    });
    rt.frame(0.3);
    assert!(rt.find("browser-more").is_none());
    assert!(rt.find("chat-9").is_some());
}

#[test]
fn recent_only_promotes_a_viewed_chat_when_a_turn_starts_by_default() {
    let mut rt = projects((1160., 800.), false);
    rt.click("nav-recent");
    rt.frame(0.15);
    rt.click("chat-3");
    rt.pointer_move(650., 400.);
    rt.frame(0.2);
    assert_eq!(rt.state.sessions.active, ChatId(3));
    assert!(rt.state.visited_at(ChatId(3)).is_some());
    assert!(rt.find("chat-3").unwrap().1 > rt.find("chat-7").unwrap().1);

    rt.update(|s, _| {
        s.receive(json!({"method":"turn/started","params":{
            "threadId":"thread-3","turn":{"id":"new-turn"}
        }}))
        .unwrap();
    });
    rt.frame(0.25);
    assert!(rt.find("chat-3").unwrap().1 < rt.find("chat-7").unwrap().1);
}

#[test]
fn visit_sort_holds_positions_while_browsing_and_prioritizes_visits_over_updates() {
    let mut rt = projects((1160., 800.), false);
    rt.update(|s, _| {
        s.toggle_settings();
        s.panel.search = TextEdit::new("最近排序");
    });
    rt.frame(0.11);
    rt.settle_all();
    rt.frame(0.12);
    rt.click("recent-by-visit");
    let saved = serde_json::to_value(&rt.state.prefs).unwrap();
    let prefs: crate::preferences::Preferences = serde_json::from_value(saved).unwrap();
    assert!(prefs.recent_by_visit);
    rt.update(|s, _| s.toggle_settings());
    rt.frame(0.13);
    rt.click("nav-recent");
    rt.frame(0.15);
    let (x, y) = rt.find("chat-3").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.2);
    rt.click("chat-3");
    rt.frame(0.25);
    assert!(rt.find("chat-3").unwrap().1 > rt.find("chat-7").unwrap().1);
    rt.pointer_move(650., 400.);
    rt.frame(0.3);
    rt.update(|s, _| {
        s.sessions[ChatId(7)].meta.updated = now() + 1;
        s.nav.invalidate();
    });
    rt.frame(0.35);
    assert!(rt.find("chat-3").unwrap().1 < rt.find("chat-7").unwrap().1);
}

#[test]
fn restored_visits_only_change_date_groups_in_visit_sort_and_keep_the_global_cursor() {
    let (mut s, requests) = crate::test_support::connected();
    let stamp = now();
    let old = stamp - 14 * 86400;
    s.prefs = serde_json::from_value(json!({"visits":{"visited":stamp * 1_000_000}})).unwrap();
    s.sessions.cursor = Some("next-global".into());
    s.register(&json!({"id":"legacy","updatedAt":old}));
    s.register(&json!({"id":"updated","updatedAt":stamp}));
    ready(&mut s);
    let request = requests
        .try_iter()
        .find(|r| r["method"] == "thread/list")
        .unwrap();
    assert_eq!(request["params"]["includedThreadIds"], json!(["visited"]));
    s.receive(json!({"id":request["id"], "result":{
        "data":[{"id":"visited","updatedAt":old}], "nextCursor":"other"
    }}))
    .unwrap();
    fn groups(s: &State) -> Vec<(&str, &str)> {
        let mut groups = Vec::new();
        let mut heading = "";
        for entry in listing::entries(s).iter() {
            match entry {
                listing::Entry::Heading(name) => heading = name,
                listing::Entry::Chat(id, ..) => {
                    groups.push((heading, s.sessions[*id].meta.thread.as_deref().unwrap()))
                }
                _ => (),
            }
        }
        groups
    }
    assert_eq!(
        groups(&s),
        [("今天", "updated"), ("更早", "legacy"), ("更早", "visited")]
    );
    set_recent_by_visit(&mut s, true);
    assert_eq!(
        groups(&s),
        [("今天", "visited"), ("今天", "updated"), ("更早", "legacy")]
    );
    assert_eq!(s.sessions.cursor.as_deref(), Some("next-global"));
}

#[test]
fn returning_from_a_project_restores_the_directory_scroll_position() {
    let mut rt = projects((940., 590.), false);
    rt.update(|_, tx| tx.scroll_to_instant("history", 0., 110.));
    rt.frame(0.15);
    rt.settle_all();
    rt.frame(0.2);
    let offset = rt.scroll_offset_f64("history").unwrap().1;
    assert!(offset > 0.);
    rt.click("browse-project:ciel");
    rt.frame(0.25);
    assert_eq!(rt.scroll_offset_f64("history").unwrap().1, 0.);
    rt.click("project-back");
    rt.frame(0.3);
    assert_eq!(rt.scroll_offset_f64("history").unwrap().1, offset);
}

#[test]
fn flyout_header_close_button_dismisses_the_flyout() {
    let mut rt = projects((1160., 800.), true);
    rt.click("folder-ciel");
    rt.frame(0.1);
    assert_eq!(rt.state.menu, Some(Menu::ProjectBrowser));
    assert!(rt.find("close-project-flyout").is_some());
    rt.click("close-project-flyout");
    rt.frame(0.1);
    assert_eq!(rt.state.menu, None);
    assert!(rt.state.nav.browser.is_none());
}
