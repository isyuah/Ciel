use super::*;
use crate::Menu;

#[test]
fn new_project_chat_opens_the_draft_and_focuses_the_prompt() {
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    let dir = PathBuf::from("D:/app");
    catalog::response(
        &mut rt.state,
        Request::Projects(0),
        &serde_json::json!({"data":[{"id":"p","name":"App","roots":[{"path":dir}]}]}),
    )
    .unwrap();
    let group = Group::Project("p".into());
    rt.state.nav.closed.insert(group.clone());
    rt.frame(0.);
    rt.update(|s, tx| catalog::new_chat(s, dir.clone(), tx));
    rt.frame(0.);
    assert!(rt.state.menu.is_none());
    assert!(!rt.state.nav.closed.contains(&group));
    assert_eq!(rt.state.current().workspace.project, dir);
    assert_eq!(
        rt.state.current().workspace.project_id.as_deref(),
        Some("p")
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("prompt") && e.focused)
    );
}

#[test]
fn historical_project_resolves_after_catalog_load_and_respects_explicit_moves() {
    use serde_json::json;
    let mut s = State::new();
    s.prefs.project_view = true;
    let thread = json!({"id":"legacy","cwd":"D:/app/nested/src","projectId":null});
    s.register(&thread);
    catalog::response(
        &mut s,
        Request::Projects(0),
        &json!({"data":[
            {"id":"p","name":"App","roots":[{"path":"D:/app"}]},
            {"id":"n","name":"Inner","roots":[{"path":"D:/app/nested"}]}
        ]}),
    )
    .unwrap();
    assert_eq!(project_name(&s, ChatId(1)), "Inner");
    assert!(
        listing::entries(&s)
            .iter()
            .any(|e| matches!(e, listing::Entry::Chat(ChatId(1), 1, ..)))
    );
    s.register(&json!({"id":"sibling","cwd":"D:/app2"}));
    assert!(s.sessions[ChatId(2)].workspace.loose);
    notify(
        &mut s,
        "thread/project/updated",
        &json!({"threadId":"legacy","projectId":null}),
    );
    s.register(&thread);
    assert!(s.sessions[ChatId(1)].workspace.loose);
    s.register(&json!({"id":"legacy","cwd":"D:/app/nested","projectId":"p"}));
    assert_eq!(project_name(&s, ChatId(1)), "App");
}
#[test]
fn built_in_pins_use_server_membership_and_cannot_be_edited() {
    use serde_json::json;
    let (mut s, requests) = crate::test_support::connected();
    s.prefs.project_view = true;
    s.register(&json!({"id":"x"}));
    s.prefs.pinned.insert("x".into());
    s.nav.catalog.sections =
        serde_json::from_value(json!([{"id":catalog::PINNED,"name":"Pinned"}])).unwrap();
    assert!(!pinned(&s, ChatId(1)));
    menu::group(&mut s, Group::Section(catalog::PINNED.into()));
    assert!(s.menu.is_none());
    toggle_pin(&mut s, ChatId(1));
    let req = requests.try_recv().unwrap();
    assert_eq!(req["method"], "thread/section/move");
    assert_eq!(req["params"]["sectionId"], catalog::PINNED);
    catalog::response(&mut s, Request::MoveThread(ChatId(1)), &json!({})).unwrap();
    assert!(pinned(&s, ChatId(1)));
    assert!(
        !listing::entries(&s)
            .iter()
            .any(|r| matches!(r, listing::Entry::Heading("置顶")))
    );
    toggle_pin(&mut s, ChatId(1));
    assert!(
        requests
            .try_iter()
            .any(|req| req["method"] == "thread/section/move"
                && req["params"]["sectionId"].is_null())
    );
}
#[test]
fn new_chat_workspace_picker_filters_switches_and_carries_unsent_draft() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    rt.update(|s, tx| {
        catalog::response(
            s,
            Request::Projects(0),
            &json!({"data":[
                {"id":"p-alpha","name":"Alpha","roots":[{"path":"D:/Alpha"}]},
                {"id":"p-beta","name":"Beta","roots":[{"path":"D:/Beta/api"},{"path":"D:/Beta/web"}]}
            ]}),
        )
        .unwrap();
        s.new_chat(tx);
        s.sessions.current_mut().input.draft.text.insert("帮我检查路由配置");
    });
    rt.frame(0.05);
    assert!(rt.state.current().workspace.loose);
    assert!(rt.find("welcome-project").is_some());
    assert!(rt.find("chat-project").is_some());

    // Open picker from welcome screen, type to filter multi-root project, press Enter.
    rt.click("welcome-project");
    rt.frame(0.05);
    assert_eq!(rt.state.menu, Some(Menu::Sidebar));
    assert!(rt.find("pick-workspace-p-alpha-0").is_some());
    assert!(rt.find("pick-workspace-p-beta-0").is_some());
    assert!(rt.find("pick-workspace-p-beta-1").is_some());
    assert!(rt.find("pick-workspace-loose").is_some());
    assert!(rt.find("pick-workspace-browse").is_some());

    rt.paste("web");
    rt.frame(0.05);
    assert!(rt.find("pick-workspace-p-alpha-0").is_none());
    assert!(rt.find("pick-workspace-p-beta-1").is_some());
    rt.key(rune::Key::Enter.into());
    rt.frame(0.05);

    assert_eq!(rt.state.menu, None);
    assert!(!rt.state.current().workspace.loose);
    assert_eq!(
        rt.state.current().workspace.project,
        PathBuf::from("D:/Beta/web")
    );
    assert_eq!(
        rt.state.current().workspace.project_id.as_deref(),
        Some("p-beta")
    );
    // The same draft follows the selected workspace.
    assert_eq!(rt.state.current().input.draft.text.text, "帮我检查路由配置");

    // Pre-populate Alpha with its own draft, then switch via top-bar trigger: both drafts stay safe.
    rt.update(|s, _| {
        let mut alpha = crate::chat::Chat::new(
            PathBuf::from("D:/Alpha"),
            crate::chat::WorkspaceKind::Project,
        );
        alpha.workspace.project_id = Some("p-alpha".into());
        alpha.input.draft.text.insert("Alpha 原有草稿");
        s.sessions.push(alpha);
    });
    rt.click("chat-project");
    rt.frame(0.05);
    rt.click("pick-workspace-p-alpha-0");
    rt.frame(0.05);
    assert_eq!(
        rt.state.current().workspace.project,
        PathBuf::from("D:/Alpha")
    );
    assert_eq!(rt.state.current().input.draft.text.text, "帮我检查路由配置");
    assert!(
        rt.state
            .sessions
            .iter()
            .any(|c| c.workspace.project == std::path::Path::new("D:/Alpha")
                && c.input.draft.text.text == "Alpha 原有草稿")
    );
}

#[test]
fn multi_root_project_form_creates_and_updates_project_roots() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    rt.frame(0.05);

    // 1. Create a new multi-root project from the sidebar button.
    rt.click("nav-projects");
    rt.frame(0.06);
    rt.click("new-multi-project");
    rt.frame(0.05);
    assert_eq!(rt.state.menu, Some(Menu::Sidebar));
    assert!(rt.find("project-roots-empty").is_some());
    assert!(rt.find("add-project-root").is_some());

    let workspace = std::env::temp_dir().join("Workspace");
    let frontend = workspace.join("frontend");
    let backend = workspace.join("backend");
    let shared = workspace.join("shared");
    rt.update(|s, _| {
        menu::append_project_root(s, frontend.clone());
        // Duplicate path should be ignored.
        menu::append_project_root(s, frontend.clone());
        #[cfg(windows)]
        menu::append_project_root(s, workspace.join("FRONTEND"));
        menu::append_project_root(s, backend.clone());
    });
    rt.frame(0.05);
    assert_eq!(rt.state.nav.menu.project.name.text, "frontend");
    assert_eq!(rt.state.nav.menu.project.roots.len(), 2);
    assert!(rt.find("project-root-0").is_some());
    assert!(rt.find("project-root-1").is_some());

    rt.update(|s, _| {
        s.nav.menu.project.name = rune::TextEdit::new("Fullstack");
    });
    rt.frame(0.05);
    rt.click("save-project-form");
    rt.frame(0.05);
    assert_eq!(rt.state.menu, None);

    let create = requests
        .try_iter()
        .find(|r| r["method"] == "project/create")
        .expect("should send project/create");
    assert_eq!(create["params"]["name"], "Fullstack");
    assert_eq!(
        create["params"]["roots"],
        json!([
            {"path": frontend},
            {"path": backend}
        ])
    );

    // Simulate server response and verify catalog + auto-opened new chat.
    rt.update(|s, _| {
        catalog::response(
            s,
            Request::Create,
            &json!({"project":{
                "id": "p-multi",
                "name": "Fullstack",
                "roots": [
                    {"path": frontend},
                    {"path": backend}
                ]
            }}),
        )
        .unwrap();
    });
    rt.frame(0.05);
    // Drain any background requests sent during frame polling.
    let _ = requests.try_iter().count();
    assert_eq!(rt.state.current().workspace.project, frontend);
    assert_eq!(
        rt.state.current().workspace.project_id.as_deref(),
        Some("p-multi")
    );

    // 2. Manage existing project's roots from project group menu.
    rt.update(|s, _| {
        menu::group(s, Group::Project("p-multi".into()));
    });
    rt.frame(0.05);
    rt.click("manage-project-roots");
    rt.frame(0.05);
    assert_eq!(rt.state.nav.menu.project.roots.len(), 2);

    // Remove first root and add a third root.
    rt.click("remove-project-root-0");
    rt.frame(0.05);
    assert_eq!(rt.state.nav.menu.project.roots.len(), 1);
    rt.update(|s, _| {
        menu::append_project_root(s, shared.clone());
    });
    rt.frame(0.05);
    rt.click("save-project-form");
    rt.frame(0.05);

    let update = requests
        .try_iter()
        .find(|r| r["method"] == "project/update")
        .expect("should send project/update");
    assert_eq!(update["params"]["projectId"], "p-multi");
    assert_eq!(update["params"]["name"], "Fullstack");
    assert_eq!(
        update["params"]["roots"],
        json!([
            {"path": backend},
            {"path": shared}
        ])
    );
}

#[test]
fn multiple_unbound_chats_are_reachable_by_sidebar_and_palette() {
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    rt.frame(0.);
    for title in ["检查布局", "检查字体", "检查交互"] {
        rt.key(rune::Key::Command('n').into());
        rt.frame(0.02);
        rt.paste(title);
        rt.frame(0.02);
    }
    let ids: Vec<_> = rt
        .state
        .sessions
        .indexed()
        .filter(|(_, chat)| !chat.input.draft.empty())
        .map(|(id, _)| id)
        .collect();
    assert_eq!(ids.len(), 3);
    for id in &ids {
        assert!(rt.find(&format!("chat-{id}")).is_some());
    }
    rt.click(&format!("chat-{}", ids[0]));
    rt.frame(0.02);
    assert_eq!(rt.state.current().input.draft.text.text, "检查布局");
    rt.key(rune::Key::Command('k').into());
    rt.frame(0.02);
    rt.paste("检查字体");
    rt.frame(0.02);
    rt.key(rune::Key::Enter.into());
    rt.frame(0.02);
    assert_eq!(rt.state.current().input.draft.text.text, "检查字体");
}

#[test]
fn creating_a_multi_root_project_from_the_picker_only_moves_the_originating_draft() {
    let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        s.new_chat(tx);
        s.sessions.current_mut().input.draft.text.insert("前端");
    });
    let origin = rt.state.sessions.active;
    rt.frame(0.05);
    rt.click("welcome-project");
    rt.frame(0.05);
    rt.click("pick-workspace-new-multi");
    rt.update(|s, _| {
        menu::append_project_root(s, "D:/App/web".into());
        menu::append_project_root(s, "D:/App/api".into());
    });
    rt.frame(0.05);
    rt.click("save-project-form");
    rt.update(|s, tx| {
        s.new_chat(tx);
        s.sessions.current_mut().input.draft.text.insert("其他工作");
        catalog::response(
            s,
            Request::Create,
            &serde_json::json!({"project":{
                "id":"p", "name":"App", "roots":[{"path":"D:/App/web"},{"path":"D:/App/api"}]
            }}),
        )
        .unwrap();
    });
    rt.frame(0.05);
    let draft = &rt.state.sessions[origin];
    assert_eq!(draft.workspace.project_id.as_deref(), Some("p"));
    assert_eq!(draft.workspace.project, PathBuf::from("D:/App/web"));
    assert_eq!(draft.input.draft.text.text, "前端");
    assert!(rt.state.current().workspace.loose);
    assert_eq!(rt.state.current().input.draft.text.text, "其他工作");
}

#[test]
fn adding_an_unknown_folder_keeps_the_selected_draft_through_the_server_response() {
    let (mut s, _requests) = crate::test_support::connected();
    let mut tx = Tx::default();
    catalog::response(
        &mut s,
        Request::Projects(0),
        &serde_json::json!({"data":[]}),
    )
    .unwrap();
    s.new_chat(&mut tx);
    let draft = s.sessions.active;
    s.sessions[draft].input.draft.text.insert("未发内容");
    catalog::open_project(&mut s, "D:/New".into(), Some(draft), &mut tx);
    catalog::response(
        &mut s,
        Request::Create,
        &serde_json::json!({"project":{"id":"new","name":"New","roots":[{"path":"D:/New"}]}}),
    )
    .unwrap();
    poll(&mut s, &mut tx);
    assert_eq!(s.sessions.active, draft);
    assert_eq!(s.current().workspace.project_id.as_deref(), Some("new"));
    assert_eq!(s.current().input.draft.text.text, "未发内容");
}

#[test]
fn classic_drag_inserts_before_project_and_appends_within_section() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((960., 720.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    let s = &mut rt.state;
    s.prefs.project_view = true;
    s.prefs.project_flyout = true;
    catalog::response(
        s,
        Request::Projects(0),
        &json!({"data":[
            {"id":"one","name":"One","roots":[{"path":"D:/One"}]},
            {"id":"two","name":"Two","roots":[{"path":"D:/Two"}]}
        ]}),
    )
    .unwrap();
    rt.frame(0.05);
    rt.settle_all();
    let (x, y) = rt.find("folder-two").unwrap();
    let (_, target) = rt.find("folder-one").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x, target - 6.);
    rt.frame(0.05);
    assert!(rt.find("drag-indicator-top").is_some());
    rt.pointer_up(x, target - 6.);
    rt.frame(0.05);
    assert!(rt.find("drag-indicator-top").is_none());
    let req = requests
        .try_iter()
        .find(|r| r["method"] == "project/move")
        .unwrap();
    assert_eq!(
        req["params"],
        json!({"projectId":"two","beforeProjectId":"one"})
    );

    let s = &mut rt.state;
    s.prefs.project_flyout = false;
    s.nav.catalog.sections = serde_json::from_value(json!([{"id":"g","name":"工作"}])).unwrap();
    for (pos, key) in ["first", "last"].into_iter().enumerate() {
        s.register(&json!({"id":key,"name":key}));
        catalog::set_section(s, s.sessions.threads[key], Some("g"));
        s.nav.catalog.positions.insert(key.into(), pos);
    }
    s.nav.invalidate();
    rt.frame(0.05);
    rt.settle_all();
    let (x, y) = rt.find("chat-1").unwrap();
    let (_, target) = rt.find("chat-2").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x, target + 6.);
    rt.frame(0.05);
    assert!(rt.find("drag-indicator-bottom").is_some());
    rt.pointer_up(x, target + 6.);
    rt.frame(0.05);
    let req = requests
        .try_iter()
        .find(|r| r["method"] == "thread/section/move")
        .unwrap();
    assert_eq!(
        req["params"],
        json!({"threadId":"first","sectionId":"g","beforeThreadId":null})
    );
}
