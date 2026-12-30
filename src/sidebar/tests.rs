use super::*;
use crate::chat::Chat;
use std::path::PathBuf;

#[test]
fn subagents_are_nested_under_known_parents_and_orphans_stay_hidden() {
    let mut state = State::new();
    let root = PathBuf::from("workspace");
    let mut parent = Chat::new(root.clone(), true);
    parent.thread = Some("parent".into());
    parent.updated = 2;
    state.chats.push(parent);
    let parent_index = state.chats.len() - 1;

    let mut child = Chat::new(root.clone(), true);
    child.thread = Some("child".into());
    child.parent = Some("parent".into());
    child.updated = 1;
    state.chats.push(child);
    let child_index = state.chats.len() - 1;

    let mut orphan = Chat::new(root, true);
    orphan.thread = Some("orphan".into());
    orphan.parent = Some("missing-parent".into());
    state.chats.push(orphan);
    state.rpc.threads.insert("parent".into(), parent_index);
    state.rpc.threads.insert("child".into(), child_index);
    state.nav.expanded.insert(parent_index);

    let rows = rows::entries(&state);
    let chat_rows = rows
        .iter()
        .filter_map(|entry| match entry {
            rows::Entry::Chat(id, depth, ..) => Some((*id, *depth)),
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
        rows::entries(s)
            .iter()
            .filter_map(|row| match row {
                rows::Entry::Chat(id, d, ..) => Some((*id, *d)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(tree(&s).is_empty());
    s.register(&serde_json::json!({"id":"root"}));
    assert_eq!(tree(&s), vec![(4, 0)]);
    s.nav.invalidate();
    s.nav.query = TextEdit::new("Euler");
    assert_eq!(tree(&s), vec![(4, 0), (2, 1), (1, 2)]);
    s.nav.invalidate();
    s.nav.query = TextEdit::default();
    assert_eq!(tree(&s), vec![(4, 0)]);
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
        rt.state.chats.last_mut().unwrap().read = true;
    }
    rt.frame(0.);
    assert!(rt.find("chat-2").is_none());
    rt.click("subagents-1");
    rt.click("subagents-2");
    assert_eq!(rt.state.active, 0);
    rt.click("chat-3");
    assert_eq!(rt.state.active, 3);
    rt.click("subagents-1");
    assert_eq!(rt.state.active, 3);
    assert!(rt.find("chat-2").is_none() && rt.find("chat-3").is_none());
    rt.click("chat-1");
    assert_eq!(rt.state.active, 1);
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
    assert_eq!(rt.state.current().project, dir);
    assert_eq!(rt.state.current().project_id.as_deref(), Some("p"));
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
    assert_eq!(project_name(&s, 1), "Inner");
    assert!(
        rows::entries(&s)
            .iter()
            .any(|e| matches!(e, rows::Entry::Chat(1, 1, ..)))
    );
    s.register(&json!({"id":"sibling","cwd":"D:/app2"}));
    assert!(s.chats[2].loose);
    notify(
        &mut s,
        "thread/project/updated",
        &json!({"threadId":"legacy","projectId":null}),
    );
    s.register(&thread);
    assert!(s.chats[1].loose);
    s.register(&json!({"id":"legacy","cwd":"D:/app/nested","projectId":"p"}));
    assert_eq!(project_name(&s, 1), "App");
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
    assert!(!pinned(&s, 1));
    menu::group(&mut s, Group::Section(catalog::PINNED.into()));
    assert!(s.menu.is_none());
    toggle_pin(&mut s, 1);
    let req = requests.try_recv().unwrap();
    assert_eq!(req["method"], "thread/section/move");
    assert_eq!(req["params"]["sectionId"], catalog::PINNED);
    catalog::response(&mut s, Request::MoveThread(1), &json!({})).unwrap();
    assert!(pinned(&s, 1));
    assert!(
        !rows::entries(&s)
            .iter()
            .any(|r| matches!(r, rows::Entry::Heading("置顶")))
    );
    toggle_pin(&mut s, 1);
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
    let original = rows::entries(&s).clone();
    for _ in 0..256 {
        notify(&mut s, "item/agentMessage/delta", &json!({"threadId":"1"}));
        assert!(std::rc::Rc::ptr_eq(&original, rows::entries(&s)));
    }
    s.register(&json!({"id":"1","name":"new","updatedAt":42}));
    assert!(matches!(rows::entries(&s)[1], rows::Entry::Chat(2, ..)));
}

#[test]
fn typing_and_selection_only_change_rows_when_draft_presence_changes() {
    let mut s = State::new();
    let mut tx = Tx::default();
    s.new_chat(&mut tx);
    let id = s.active;
    assert!(!rows::listing(&s).loose_draft);
    s.chats[id].draft.text.insert("写");
    s.draft_edited(&mut tx);
    assert!(rows::listing(&s).loose_draft);
    let entries = rows::entries(&s).clone();
    s.chats[id].draft.text.insert("下一条消息");
    s.draft_edited(&mut tx);
    selected(&mut s, id);
    assert!(std::rc::Rc::ptr_eq(&entries, rows::entries(&s)));
    s.chats[id].draft = Default::default();
    s.draft_edited(&mut tx);
    assert!(!rows::listing(&s).loose_draft);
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
        s.chats[s.active].draft.text.insert("帮我检查路由配置");
    });
    rt.frame(0.05);
    assert!(rt.state.current().loose);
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
    assert!(!rt.state.current().loose);
    assert_eq!(rt.state.current().project, PathBuf::from("D:/Beta/web"));
    assert_eq!(rt.state.current().project_id.as_deref(), Some("p-beta"));
    // Unsent draft from the loose new chat was carried over to the empty project slot.
    assert_eq!(rt.state.current().draft.text.text, "帮我检查路由配置");

    // Pre-populate Alpha with its own draft, then switch via top-bar trigger: both drafts stay safe.
    rt.update(|s, _| {
        let mut alpha = crate::chat::Chat::new(PathBuf::from("D:/Alpha"), false);
        alpha.project_id = Some("p-alpha".into());
        alpha.draft.text.insert("Alpha 原有草稿");
        s.chats.push(alpha);
    });
    rt.click("chat-project");
    rt.frame(0.05);
    rt.click("pick-workspace-p-alpha-0");
    rt.frame(0.05);
    assert_eq!(rt.state.current().project, PathBuf::from("D:/Alpha"));
    assert_eq!(rt.state.current().draft.text.text, "Alpha 原有草稿");
    assert!(
        rt.state
            .chats
            .iter()
            .any(|c| c.project == PathBuf::from("D:/Beta/web")
                && c.draft.text.text == "帮我检查路由配置")
    );
}
