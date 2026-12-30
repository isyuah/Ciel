use super::*;
use crate::ChatId;
use crate::chat::Chat;
use std::path::PathBuf;

#[test]
fn subagents_are_nested_under_known_parents_and_orphans_stay_hidden() {
    let mut state = State::new();
    let root = PathBuf::from("workspace");
    let mut parent = Chat::new(root.clone(), crate::chat::WorkspaceKind::Loose);
    parent.meta.thread = Some("parent".into());
    parent.meta.updated = 2;
    let parent_index = state.sessions.push(parent);

    let mut child = Chat::new(root.clone(), crate::chat::WorkspaceKind::Loose);
    child.meta.thread = Some("child".into());
    child.meta.parent = Some("parent".into());
    child.meta.updated = 1;
    let child_index = state.sessions.push(child);

    let mut orphan = Chat::new(root, crate::chat::WorkspaceKind::Loose);
    orphan.meta.thread = Some("orphan".into());
    orphan.meta.parent = Some("missing-parent".into());
    state.sessions.push(orphan);
    state.nav.expanded.insert(parent_index);

    let rows = listing::entries(&state);
    let chat_rows = rows
        .iter()
        .filter_map(|entry| match entry {
            listing::Entry::Chat(id, depth, ..) => Some((*id, *depth)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(chat_rows, vec![(parent_index, 0), (child_index, 1)]);
}

#[test]
fn filtered_descendants_remain_nested_when_their_parents_arrive_late() {
    let mut s = State::new();
    s.register(
        &serde_json::json!({"id":"leaf","attachedToThreadId":"child","agentNickname":"Euler"}),
    );
    s.register(&serde_json::json!({"id":"child","source":{"subAgent":{"thread_spawn":{"parent_thread_id":"root"}}}}));
    s.register(&serde_json::json!({"id":"review","source":{"subAgent":"review"}}));
    s.prefs.pinned.insert("leaf".into());
    let tree = |s: &State| {
        listing::entries(s)
            .iter()
            .filter_map(|row| match row {
                listing::Entry::Chat(id, d, ..) => Some((*id, *d)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(tree(&s).is_empty());
    s.register(&serde_json::json!({"id":"root"}));
    assert_eq!(tree(&s), vec![(ChatId(4), 0)]);
    s.nav.invalidate();
    s.nav.query = TextEdit::new("Euler");
    assert_eq!(
        tree(&s),
        vec![(ChatId(4), 0), (ChatId(2), 1), (ChatId(1), 2)]
    );
    s.nav.invalidate();
    s.nav.query = TextEdit::default();
    assert_eq!(tree(&s), vec![(ChatId(4), 0)]);
}
#[test]
fn recent_chat_time_has_clear_relative_buckets() {
    assert_eq!(rows::relative(10_000 - 20, 10_000), "刚刚");
    assert_eq!(rows::relative(10_000 - 12 * 60, 10_000), "12m");
    assert_eq!(rows::relative(0, 10_000), "");
}

#[test]
fn disclosures_toggle_nested_agents_without_selecting_a_conversation() {
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    for (thread, parent) in [
        ("root", None),
        ("child", Some("root")),
        ("leaf", Some("child")),
    ] {
        rt.state
            .register(&serde_json::json!({"id":thread, "name":thread, "parentThreadId":parent}));
        rt.state.sessions.iter_mut().last().unwrap().history.loaded = true;
    }
    rt.frame(0.);
    assert!(rt.find("chat-2").is_none());
    rt.click("subagents-1");
    rt.click("subagents-2");
    assert_eq!(rt.state.sessions.active, ChatId(0));
    rt.click("chat-3");
    assert_eq!(rt.state.sessions.active, ChatId(3));
    rt.click("subagents-1");
    assert_eq!(rt.state.sessions.active, ChatId(3));
    assert!(rt.find("chat-2").is_none() && rt.find("chat-3").is_none());
    rt.click("chat-1");
    assert_eq!(rt.state.sessions.active, ChatId(1));
}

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
    let mut s = State::new();
    let (server, requests) = crate::codex::Server::in_memory();
    s.rpc.server = Some(server);
    s.rpc.ready = true;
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
fn streaming_reuses_sidebar_until_metadata_changes() {
    use serde_json::json;
    let mut s = State::new();
    for i in 0..1000 {
        s.register(&json!({"id":i.to_string(),"name":"old"}));
    }
    let original = listing::entries(&s).clone();
    for _ in 0..256 {
        notify(&mut s, "item/agentMessage/delta", &json!({"threadId":"1"}));
        assert!(std::rc::Rc::ptr_eq(&original, listing::entries(&s)));
    }
    s.register(&json!({"id":"1","name":"new","updatedAt":42}));
    assert!(matches!(
        listing::entries(&s)[1],
        listing::Entry::Chat(ChatId(2), ..)
    ));
}

#[test]
fn typing_and_selection_only_change_rows_when_draft_presence_changes() {
    let mut s = State::new();
    let mut tx = Tx::default();
    s.new_chat(&mut tx);
    let id = s.sessions.active;
    assert!(!listing::listing(&s).loose_draft);
    s.sessions[id].input.draft.text.insert("写");
    s.draft_edited(&mut tx);
    assert!(listing::listing(&s).loose_draft);
    let entries = listing::entries(&s).clone();
    s.sessions[id].input.draft.text.insert("下一条消息");
    s.draft_edited(&mut tx);
    selected(&mut s, id);
    assert!(std::rc::Rc::ptr_eq(&entries, listing::entries(&s)));
    s.sessions[id].input.draft = Default::default();
    s.draft_edited(&mut tx);
    assert!(!listing::listing(&s).loose_draft);
}

#[test]
fn fold_all_toggles_projects_and_sections_without_touching_pinned_and_persists() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    rt.update(|s, _| {
        catalog::response(
            s,
            Request::Projects(0),
            &json!({"data":[
                {"id":"p1","name":"Alpha","roots":[{"path":"D:/Alpha"}]},
                {"id":"p2","name":"Beta","roots":[{"path":"D:/Beta"}]}
            ]}),
        )
        .unwrap();
        catalog::response(
            s,
            Request::Sections(0),
            &json!({"data":[
                {"id":catalog::PINNED,"name":"置顶"},
                {"id":"s1","name":"日常"}
            ]}),
        )
        .unwrap();
    });
    rt.frame(0.05);

    // Click smart toggle button: collapses all projects & regular sections, leaves pinned untouched.
    rt.click("nav-toggle-folds");
    rt.frame(0.05);
    assert!(rt.state.nav.closed.contains(&Group::Project("p1".into())));
    assert!(rt.state.nav.closed.contains(&Group::Project("p2".into())));
    assert!(rt.state.nav.closed.contains(&Group::Section("s1".into())));
    assert!(
        !rt.state
            .nav
            .closed
            .contains(&Group::Section(catalog::PINNED.into()))
    );
    assert_eq!(
        rt.state.prefs.closed_groups,
        HashSet::from([
            "project:p1".to_owned(),
            "project:p2".to_owned(),
            "section:s1".to_owned()
        ])
    );

    // Roundtrip persistence via Preferences JSON.
    let raw = serde_json::to_string(&rt.state.prefs).unwrap();
    let mut restored = State::new();
    restored.prefs = serde_json::from_str(&raw).unwrap();
    restore_closed(&mut restored);
    assert_eq!(restored.nav.closed, rt.state.nav.closed);

    // Manually collapsing pinned must stay untouched when clicking "expand all".
    rt.update(|s, _| {
        s.nav.closed.insert(Group::Section(catalog::PINNED.into()));
    });
    rt.frame(0.05);
    rt.click("nav-toggle-folds");
    rt.frame(0.05);
    assert!(!rt.state.nav.closed.contains(&Group::Project("p1".into())));
    assert!(!rt.state.nav.closed.contains(&Group::Project("p2".into())));
    assert!(!rt.state.nav.closed.contains(&Group::Section("s1".into())));
    assert!(
        rt.state
            .nav
            .closed
            .contains(&Group::Section(catalog::PINNED.into()))
    );
    assert_eq!(
        rt.state.prefs.closed_groups,
        HashSet::from([format!("section:{}", catalog::PINNED)])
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
    // Unsent draft from the loose new chat was carried over to the empty project slot.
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
    assert_eq!(rt.state.current().input.draft.text.text, "Alpha 原有草稿");
    assert!(
        rt.state
            .sessions
            .iter()
            .any(|c| c.workspace.project == PathBuf::from("D:/Beta/web")
                && c.input.draft.text.text == "帮我检查路由配置")
    );
}

#[test]
fn multi_root_project_form_creates_and_updates_project_roots() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    let (server, requests) = crate::codex::Server::in_memory();
    rt.update(|s, _| {
        s.rpc.server = Some(server);
        s.rpc.ready = true;
    });
    rt.frame(0.05);

    // 1. Create a new multi-root project from the sidebar button.
    rt.click("new-multi-project");
    rt.frame(0.05);
    assert_eq!(rt.state.menu, Some(Menu::Sidebar));
    assert!(rt.find("project-roots-empty").is_some());
    assert!(rt.find("add-project-root").is_some());

    rt.update(|s, _| {
        menu::append_project_root(s, PathBuf::from("D:/Workspace/frontend"));
        // Duplicate path should be ignored.
        menu::append_project_root(s, PathBuf::from("d:/workspace/frontend"));
        menu::append_project_root(s, PathBuf::from("D:/Workspace/backend"));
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
            {"path": "D:/Workspace/frontend"},
            {"path": "D:/Workspace/backend"}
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
                    {"path": "D:/Workspace/frontend"},
                    {"path": "D:/Workspace/backend"}
                ]
            }}),
        )
        .unwrap();
    });
    rt.frame(0.05);
    // Drain any background requests sent during frame polling.
    let _ = requests.try_iter().count();
    assert_eq!(
        rt.state.current().workspace.project,
        PathBuf::from("D:/Workspace/frontend")
    );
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
        menu::append_project_root(s, PathBuf::from("D:/Workspace/shared"));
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
            {"path": "D:/Workspace/backend"},
            {"path": "D:/Workspace/shared"}
        ])
    );
}

#[test]
fn activity_view_shows_unread_and_keeps_viewed_chat_until_switched() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    let (server, _requests) = crate::codex::Server::in_memory();
    rt.update(|s, _| {
        s.rpc.server = Some(server);
        s.rpc.ready = true;
        s.register(&json!({"id":"t-idle","cwd":"D:/Work","name":"Idle Chat","updatedAt":1}));
        s.register(&json!({"id":"t-unread","cwd":"D:/Work","name":"Unread Chat","updatedAt":2}));
        s.register(&json!({"id":"t-live","cwd":"D:/Work","name":"Live Chat","updatedAt":3}));
        let unread_id = s.sessions.threads["t-unread"];
        let live_id = s.sessions.threads["t-live"];
        s.sessions[unread_id].meta.unread = true;
        s.sessions[unread_id].history.loaded = true;
        s.sessions[live_id].history.loaded = true;
        s.sessions[live_id].turn_state.id = Some("turn-1".into());
        s.sessions.active = live_id;
    });
    rt.frame(0.05);

    let idle_id = rt.state.sessions.threads["t-idle"];
    let unread_id = rt.state.sessions.threads["t-unread"];
    let live_id = rt.state.sessions.threads["t-live"];

    // Turn on Activity View while watching t-live.
    rt.click("activity");
    rt.frame(0.05);
    assert!(rt.state.nav.activity);
    assert!(rt.find(&format!("nav-{idle_id}")).is_none());
    assert!(rt.find(&format!("nav-{unread_id}")).is_some());
    assert!(rt.find(&format!("nav-{live_id}")).is_some());

    // Live chat finishes while user is watching it -> must stay visible instead of vanishing!
    rt.update(|s, _| {
        s.sessions[live_id].turn_state.id = None;
        sync::notify(
            s,
            "turn/completed",
            &json!({"threadId":"t-live","turn":{"id":"turn-1","status":"completed"}}),
        );
    });
    rt.frame(0.05);
    assert!(!rt.state.sessions[live_id].meta.unread);
    assert!(rt.find(&format!("nav-{live_id}")).is_some());

    // Click the unread chat -> marks read, yet stays visible while reading; previous t-live leaves.
    rt.click(&format!("nav-{unread_id}"));
    rt.frame(0.05);
    assert_eq!(rt.state.sessions.active, unread_id);
    // Simulate server confirming read state cleared.
    rt.update(|s, _| {
        sync::notify(
            s,
            "thread/readState/changed",
            &json!({"threadId":"t-unread","readState":{"revision":"r2","firstUnread":null}}),
        );
    });
    rt.frame(0.05);
    assert!(!rt.state.sessions[unread_id].meta.unread);
    assert!(rt.find(&format!("nav-{unread_id}")).is_some());
    assert!(rt.find(&format!("nav-{live_id}")).is_none());
}

#[test]
fn unread_only_clears_when_window_is_focused_and_loaded_and_startup_restore_preserves_unread() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    let (server, requests) = crate::codex::Server::in_memory();
    rt.update(|s, _| {
        s.rpc.server = Some(server);
        s.rpc.ready = true;
        s.register(&json!({"id":"t-bg","cwd":"D:/Work","name":"Background Task","updatedAt":10}));
        let id = s.sessions.threads["t-bg"];
        s.sessions[id].history.loaded = true;
        s.sessions[id].turn_state.id = Some("turn-1".into());
        s.sessions.active = id;
        // Simulate minimized / unfocused window when the turn completes.
        s.desktop.focused = Some(false);
        sync::receipt(
            s,
            &json!("t-bg"),
            &json!({"revision":"r1","firstUnread":null}),
        );
    });
    rt.frame(0.05);
    let _ = requests.try_iter().count();

    let id = rt.state.sessions.threads["t-bg"];
    rt.update(|s, _| {
        s.sessions[id].turn_state.id = None;
        sync::notify(
            s,
            "turn/completed",
            &json!({"threadId":"t-bg","turn":{"id":"turn-1","status":"completed"}}),
        );
        sync::notify(
            s,
            "thread/readState/changed",
            &json!({"threadId":"t-bg","readState":{"revision":"r2","firstUnread":{"type":"turn","turnId":"turn-1"}}}),
        );
    });
    rt.frame(0.05);
    assert!(rt.state.sessions[id].meta.unread);
    assert!(
        !requests
            .try_iter()
            .any(|r| r["method"] == "thread/readState/update"),
        "unfocused window must not clear unread on the server"
    );

    // Regaining focus while loaded marks it read.
    rt.update(|s, _| s.desktop.focused = Some(true));
    rt.frame(0.05);
    assert!(
        requests.try_iter().any(|r| {
            r["method"] == "thread/readState/update"
                && r["params"]["operation"]["type"] == "read"
                && r["params"]["expectedRevision"] == "r2"
        }),
        "regaining focus on a loaded unread chat should mark it read"
    );

    // Manual mark-unread while focused must NOT be auto-cleared on subsequent frames.
    rt.update(|s, _| {
        sync::mark(s, id, true);
        sync::notify(
            s,
            "thread/readState/changed",
            &json!({"threadId":"t-bg","readState":{"revision":"r3","firstUnread":{"type":"threadStart"}}}),
        );
    });
    rt.frame(0.05);
    let _ = requests.try_iter().count();
    rt.frame(0.05);
    assert!(rt.state.sessions[id].meta.unread);
    assert!(
        !requests
            .try_iter()
            .any(|r| r["method"] == "thread/readState/update"),
        "manual unread must stay unread while focus does not change"
    );

    // Startup restore of an unread last_thread must NOT auto-clear unread even if window starts focused.
    let mut restarted = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    let (server2, requests2) = crate::codex::Server::in_memory();
    restarted.update(|s, _| {
        s.rpc.server = Some(server2);
        s.rpc.ready = true;
        s.desktop.focused = Some(true);
        s.register(&json!({"id":"t-restored","cwd":"D:/Work","name":"Finished Before Restart","updatedAt":20}));
        sync::receipt(
            s,
            &json!("t-restored"),
            &json!({"revision":"r9","firstUnread":{"type":"turn","turnId":"turn-9"}}),
        );
        s.open_thread("t-restored");
        s.sessions.open_restoring = true;
    });
    restarted.frame(0.05);
    let restored_id = restarted.state.sessions.threads["t-restored"];
    assert_eq!(restarted.state.sessions.active, restored_id);
    // Turns finish loading -> still must remain unread because it was an automatic startup restore!
    restarted.update(|s, _| s.sessions[restored_id].history.loaded = true);
    restarted.frame(0.05);
    assert!(restarted.state.sessions[restored_id].meta.unread);
    assert!(
        !requests2
            .try_iter()
            .any(|r| r["method"] == "thread/readState/update"),
        "startup restore must keep unread visible for activity view"
    );

    // Explicitly clicking the chat in sidebar clears unread now that it's focused & loaded.
    restarted.click("activity");
    restarted.frame(0.05);
    assert!(restarted.find(&format!("nav-{restored_id}")).is_some());
    restarted.click(&format!("nav-{restored_id}"));
    restarted.frame(0.05);
    assert!(
        requests2.try_iter().any(|r| {
            r["method"] == "thread/readState/update" && r["params"]["operation"]["type"] == "read"
        }),
        "explicit user click on restored unread chat should mark it read"
    );
}
