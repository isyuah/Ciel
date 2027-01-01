use super::*;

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
    assert!(!listing::listing(&s).drafts.contains(&id));
    s.sessions[id].input.draft.text.insert("写");
    s.draft_edited(&mut tx);
    assert!(listing::listing(&s).drafts.contains(&id));
    let entries = listing::entries(&s).clone();
    s.sessions[id].input.draft.text.insert("下一条消息");
    s.draft_edited(&mut tx);
    selected(&mut s, id);
    assert!(std::rc::Rc::ptr_eq(&entries, listing::entries(&s)));
    s.sessions[id].input.draft = Default::default();
    s.draft_edited(&mut tx);
    assert!(!listing::listing(&s).drafts.contains(&id));
}

#[test]
fn fold_all_toggles_projects_and_sections_without_touching_pinned_and_persists() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    rt.update(|s, _| {
        s.prefs.project_view = true;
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
