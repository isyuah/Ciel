use super::*;

#[test]
fn search_cycles_across_status_groups_and_opens_the_selected_task() {
    use rune::{Key, KeyEvent, Mods};
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        let member = new_session(s, "member");
        create(s, member, "交付项目".into());
        toggle_pin(s, group_key(1));
        s.prefs.tasks.collapsed.insert(1);
        new_session(s, "交付-1");
        new_session(s, "交付-2");
        let running = new_session(s, "交付-3");
        s.sessions[running].meta.status = "active".into();
        new_session(s, "other");
        apply(s, &["thread:other".into()], Disposition::Later(None), tx);
        session(s, "交付-4");
    });
    rt.frame(0.05);
    rt.click("search-threads");
    rt.paste("交付");
    rt.frame(0.05);
    let back = KeyEvent {
        key: Key::Tab,
        mods: Mods::SHIFT,
    };
    for (event, expected) in [
        (Key::Tab.into(), "交付-1"),
        (Key::Down.into(), "交付-2"),
        (back.clone(), "交付项目"),
        (back, "交付-4"),
        (Key::Up.into(), "交付-3"),
        (Key::Tab.into(), "交付-4"),
        (Key::Tab.into(), "交付项目"),
    ] {
        rt.key(event);
        rt.frame(0.05);
        assert_eq!(rt.presented_focus_key(), Some("search-threads"));
        let s = &rt.state;
        let index = s.nav.tasks.cursor.index().unwrap();
        let title = match &layout(s).rows[index] {
            list::Row::Group(key, _) => {
                s.prefs.tasks.groups[&layout(s).tasks[key].group.unwrap()].clone()
            }
            list::Row::Chat(row) => s.sessions[row.id].title(),
            _ => panic!("expected a selectable search result"),
        };
        assert_eq!(title, expected);
    }
    rt.key(Key::Enter.into());
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));
    assert!(rt.state.prefs.tasks.collapsed.contains(&1));
    assert!(rt.state.prefs.tasks.expanded.is_empty());
}

#[test]
fn search_can_still_open_full_text_after_a_group_jump() {
    use rune::{Key, KeyEvent, Mods};
    let mut rt = crate::app().headless_runtime((980., 650.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        new_session(s, "topic");
    });
    rt.frame(0.05);
    rt.click("search-threads");
    rt.paste("top");
    rt.frame(0.05);
    rt.key(Key::Tab.into());
    rt.frame(0.05);
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::SHIFT,
    });
    rt.frame(0.05);
    assert!(
        requests
            .try_iter()
            .any(|r| r["method"] == "thread/search/stream" && r["params"]["searchTerm"] == "top")
    );
}

#[test]
fn search_reveals_offscreen_results_and_tracks_them_across_updates() {
    use rune::Key;
    let mut rt = crate::app().headless_runtime((980., 650.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        s.sessions.cursor = Some("older".into());
        for i in 0..80 {
            new_session(s, &format!("hit-{i}"));
        }
        session(s, "hit-old");
    });
    rt.frame(0.05);
    rt.click("search-threads");
    rt.paste("hit");
    rt.frame(0.05);
    rt.key(Key::Tab.into());
    rt.frame(0.05);
    assert!(rt.scroll_offset_f64("history").unwrap().1 > 3000.);
    assert!(!requests.try_iter().any(|r| r["method"] == "thread/list"));
    rt.key(Key::Tab.into());
    rt.frame(0.05);
    assert_eq!(rt.scroll_offset_f64("history").unwrap().1, 0.);
    rt.key(Key::Tab.into());
    rt.frame(0.05);
    rt.update(|s, _| {
        new_session(s, "hit-new");
    });
    rt.frame(0.05);
    rt.key(Key::Enter.into());
    rt.frame(0.05);
    assert_eq!(rt.state.current().title(), "hit-old");
}

#[test]
fn completing_the_active_group_keeps_it_searchable_but_hides_it_in_the_inbox_until_undo() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        let a = session(s, "a");
        let b = session(s, "b");
        s.sessions[a].workspace.branch = "main".into();
        s.sessions[b].workspace.branch = "feature/checkout".into();
        s.sessions.active = a;
        create(s, a, "交付".into());
        assign(s, b, Some(1));
        toggle_pin(s, group_key(1));
        s.prefs.tasks.expanded.insert(Lane::Settled);
        s.nav.query = TextEdit::new("feature/checkout");
    });
    rt.frame(0.05);
    let active = rt.state.sessions.active;
    assert_eq!(layout(&rt.state).visible_chats().count(), 2);
    rt.click("finish-group:1");
    rt.frame(0.05);
    assert_eq!(rt.state.sessions.active, active);
    assert_eq!(layout(&rt.state).tasks["group:1"].lane, Lane::Settled);
    assert_eq!(layout(&rt.state).visible_chats().count(), 2);
    rt.click("clear-threads");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).visible_chats().count(), 0);
    rt.click("undo-completion");
    rt.frame(0.05);
    let restored = layout(&rt.state);
    assert_eq!(restored.tasks["group:1"].lane, Lane::Pinned);
    assert_eq!(restored.visible_chats().count(), 2);
}

#[test]
fn search_opens_hidden_members_and_keeps_current_when_collapsed() {
    let mut s = State::new();
    let mut tx = Tx::default();
    set_task_mode(&mut s, 1, &mut tx);
    let a = session(&mut s, "a");
    let b = session(&mut s, "b");
    s.sessions.active = a;
    create(&mut s, a, "交付".into());
    assign(&mut s, b, Some(1));
    s.prefs.tasks.collapsed.insert(1);
    apply(&mut s, &[group_key(1)], Disposition::Later(None), &mut tx);
    assert_eq!(layout(&s).visible_chats().collect::<Vec<_>>(), [a]);
    s.nav.query = TextEdit::new("交付");
    s.nav.invalidate();
    assert_eq!(layout(&s).visible_chats().collect::<Vec<_>>(), [a, b]);
    assert!(s.prefs.tasks.collapsed.contains(&1));
    assert_eq!(layout(&s).tasks["group:1"].lane, Lane::Later);
}
