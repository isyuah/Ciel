use super::*;

#[test]
fn conversation_menu_scrolls_only_when_the_window_is_too_short() {
    for (height, needs_scroll) in [(820., false), (420., true)] {
        let mut rt = crate::app().headless_runtime((1180., height), rune::Env::new(true, 1.));
        let _requests = crate::test_support::connect(&mut rt.state);
        rt.update(|s, tx| {
            set_task_mode(s, 1, tx);
            new_session(s, "a");
        });
        rt.frame(0.05);
        let id = rt.state.sessions.threads["a"];
        rt.settle_all();
        rt.frame(0.05);
        rt.click(&format!("chat-menu-{id}"));
        rt.settle_all();
        rt.frame(0.05);
        let (_, max_y) = rt.scroll_max_f64("chat-actions").unwrap();
        assert_eq!(max_y > 0., needs_scroll, "height={height}, max_y={max_y}");
        if !needs_scroll {
            rt.click_by_role("button", "删除对话");
            assert!(rt.find("nav-confirm").is_some());
        }
    }
}

#[test]
fn menu_groups_threads_and_snoozes_them_together() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        new_session(s, "a");
        new_session(s, "b");
    });
    rt.frame(0.05);
    let a = rt.state.sessions.threads["a"];
    let b = rt.state.sessions.threads["b"];
    for key in [
        format!("chat-menu-{a}"),
        "task-move".into(),
        "task-new-group".into(),
        "task-save".into(),
        format!("chat-menu-{b}"),
        "task-move".into(),
        "task-join-1".into(),
        "task-menu-1".into(),
        "task-snooze".into(),
        "task-indefinite".into(),
    ] {
        rt.settle_all();
        rt.frame(0.05);
        assert!(rt.find(&key).is_some(), "missing {key}");
        rt.click(&key);
        rt.frame(0.05);
    }
    let data = layout(&rt.state);
    assert_eq!(data.tasks["group:1"].members.len(), 2);
    assert_eq!(data.tasks["group:1"].lane, Lane::Later);
}

#[test]
fn switch_and_combine_from_settings_and_batch_bar() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, _| {
        s.prefs.project_view = true;
        s.panel.tab = crate::config::Tab::Appearance;
        s.settings = true;
        s.panel.search = TextEdit::new("侧边栏模式");
        session(s, "a");
        session(s, "b");
    });
    rt.frame(0.05);
    rt.click("sidebar-tasks");
    rt.frame(0.05);
    assert!(rt.state.prefs.tasks.enabled);
    rt.update(|s, _| s.toggle_settings());
    assert_eq!(layout(&rt.state).visible_chats().count(), 0);
    for key in [
        "task-heading-Settled",
        "finish-thread:a",
        "finish-thread:b",
        "task-batch",
        "choose-thread:a",
        "choose-thread:b",
        "task-combine",
    ] {
        rt.frame(0.05);
        rt.settle_all();
        rt.frame(0.05);
        rt.click(key);
    }
    rt.frame(0.05);
    rt.paste("周报");
    rt.frame(0.05);
    rt.click("task-save");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).tasks["group:1"].members.len(), 2);
    assert_eq!(rt.state.prefs.tasks.groups[&1], "周报");
    rt.click("group-toggle-1");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).visible_chats().count(), 0);
    rt.click("group-toggle-1");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).visible_chats().count(), 2);
    rt.update(|s, tx| set_task_mode(s, 0, tx));
    rt.frame(0.05);
    assert!(rt.state.prefs.project_view);
    assert!(rt.find("nav-projects").is_some());
    rt.update(|s, tx| set_task_mode(s, 1, tx));
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).tasks["group:1"].members.len(), 2);
}

#[test]
fn expanding_settled_uses_the_whole_history_and_scrolls_with_inbox() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        new_session(s, "current");
        for i in 0..80 {
            session(s, &format!("old-{i:02}"));
        }
    });
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.05);
    let [_, top, _, height] = rt.presented("history").unwrap().0;
    let (_, collapsed) = rt.find("task-heading-Settled").unwrap();
    assert!(collapsed > top + height - 50., "{collapsed} {top} {height}");
    rt.click("task-heading-Settled");
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.05);
    let (x, expanded) = rt.find("task-heading-Settled").unwrap();
    assert!(expanded < top + 150.);
    rt.wheel(x, expanded + 90., -240.);
    rt.frame(0.05);
    assert!(rt.scroll_offset_f64("history").unwrap().1 > 100.);
    rt.update(|_, tx| tx.scroll_to_bottom_instant("history"));
    rt.frame(0.05);
    rt.click("finish-thread:old-79");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).tasks["thread:old-79"].lane, Lane::Inbox);
}

#[test]
fn drag_and_quick_actions_work_across_shelves() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        new_session(s, "a");
        new_session(s, "b");
    });
    rt.frame(0.05);
    let (x, y) = rt.find("drag-thread:b").unwrap();
    let (_, destination) = rt.find("drag-thread:a").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x, destination);
    rt.pointer_up(x, destination);
    rt.frame(0.05);
    let tasks = layout(&rt.state);
    assert!(tasks.tasks["thread:b"].rank > tasks.tasks["thread:a"].rank);
    rt.settle_all();
    rt.frame(0.05);
    rt.click("finish-thread:b");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).tasks["thread:b"].lane, Lane::Settled);
    rt.click("task-heading-Settled");
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.05);
    rt.click("finish-thread:b");
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).tasks["thread:b"].lane, Lane::Inbox);
}

#[test]
fn mode_toggle_aligns_activity_footer_and_project_management() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, _| {
        crate::sidebar::catalog::response(
            s,
            crate::sidebar::Request::Projects(0),
            &json!({"data":[{"id":"p1","name":"Alpha","roots":[{"path":"D:/Alpha"}]}]}),
        )
        .unwrap();
    });
    rt.frame(0.05);
    assert!(!rt.state.prefs.tasks.enabled);

    // Toggle Classic -> Task from header button.
    rt.click("sidebar-mode-toggle");
    rt.frame(0.05);
    assert!(rt.state.prefs.tasks.enabled);

    // Global Activity works directly in Task mode.
    rt.click("activity");
    rt.frame(0.05);
    assert_eq!(rt.state.menu, Some(crate::Menu::Activity));
    rt.key(rune::Key::Escape.into());
    rt.frame(0.05);
    assert_eq!(rt.state.menu, None);

    // Project menu in Task mode supports creating & managing multi-root projects.
    rt.click("task-projects");
    rt.frame(0.05);
    assert!(rt.find("task-new-multi-project").is_some());
    assert!(rt.find("task-manage-project-p1").is_some());
    rt.click("task-new-multi-project");
    rt.frame(0.05);
    assert!(rt.find("project-form-name").is_some());
    rt.key(rune::Key::Escape.into());
    rt.frame(0.05);

    rt.click("task-projects");
    rt.frame(0.05);
    rt.click("task-manage-project-p1");
    rt.frame(0.05);
    assert_eq!(rt.state.nav.menu.project.project_id.as_deref(), Some("p1"));
    assert_eq!(rt.state.nav.menu.project.name.text, "Alpha");
    rt.key(rune::Key::Escape.into());
    rt.frame(0.05);

    // Toggle Task -> Classic from header button.
    rt.click("sidebar-mode-toggle");
    rt.frame(0.05);
    assert!(!rt.state.prefs.tasks.enabled);
    assert!(rt.find("nav-recent").is_some());
}

#[test]
fn first_enable_intro_banner_can_expand_settled_or_dismiss() {
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, _| {
        session(s, "old-chat");
    });
    rt.frame(0.05);
    rt.click("sidebar-mode-toggle");
    rt.frame(0.05);
    assert!(rt.find("task-intro-banner").is_some());
    assert!(rt.find("task-intro-expand").is_some());
    assert!(rt.find("task-intro-dismiss").is_some());

    // One-click expand reveals settled chats and dismisses the banner.
    rt.click("task-intro-expand");
    rt.frame(0.05);
    assert!(rt.state.prefs.tasks.expanded.contains(&Lane::Settled));
    assert!(rt.state.prefs.tasks.intro_dismissed);
    assert!(rt.find("task-intro-banner").is_none());

    // Dismissing without expanding keeps Settled collapsed.
    let mut rt2 = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let _requests2 = crate::test_support::connect(&mut rt2.state);
    rt2.update(|s, _| {
        session(s, "old-chat");
    });
    rt2.frame(0.05);
    rt2.click("sidebar-mode-toggle");
    rt2.frame(0.05);
    assert!(rt2.find("task-intro-banner").is_some());
    rt2.click("task-intro-dismiss");
    rt2.frame(0.05);
    assert!(!rt2.state.prefs.tasks.expanded.contains(&Lane::Settled));
    assert!(rt2.state.prefs.tasks.intro_dismissed);
    assert!(rt2.find("task-intro-banner").is_none());
}

#[test]
fn task_detail_inline_title_edit_non_blocking_todos_and_single_step_unlink() {
    use rune::Key;
    let mut rt = crate::app().headless_runtime((1180., 900.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        let parent = new_session(s, "parent");
        s.register(&json!({"id":"child","parentThreadId":"parent","name":"子任务","updatedAt":s.prefs.tasks.first_enabled_at.unwrap() + 2}));
        create(s, parent, "原标题".into());
    });
    let parent = rt.state.sessions.threads["parent"];
    let child = rt.state.sessions.threads["child"];
    rt.frame(0.05);
    rt.click("group-open-1");
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));

    // Inline title edit: Esc cancels without closing task page.
    rt.click("task-title-edit");
    rt.frame(0.05);
    assert!(rt.find("task-title-input").is_some());
    rt.paste("临时标题");
    rt.frame(0.05);
    rt.key(Key::Escape.into());
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));
    assert_eq!(rt.state.prefs.tasks.groups[&1], "原标题");
    assert!(rt.find("task-title-input").is_none());

    // Inline title edit: Enter saves.
    rt.click("task-title-edit");
    rt.frame(0.05);
    rt.paste("新标题");
    rt.frame(0.05);
    rt.key(Key::Enter.into());
    rt.frame(0.05);
    assert_eq!(rt.state.prefs.tasks.groups[&1], "新标题");
    assert!(rt.find("task-title-input").is_none());

    // Add two todos, then leave draft text in bottom add box.
    rt.click("task-todo");
    for item in ["第一项", "第二项"] {
        rt.paste(item);
        rt.frame(0.05);
        rt.key(Key::Enter.into());
        rt.frame(0.05);
    }
    rt.paste("草稿待办");
    rt.frame(0.05);

    // Editing an existing todo stays enabled even with text in the add box, and can switch rows.
    rt.click("todo-edit-0");
    rt.frame(0.05);
    assert!(rt.find("task-todo-edit").is_some());
    rt.click("todo-edit-1");
    rt.frame(0.05);
    rt.paste("第二项已修改");
    rt.frame(0.05);
    rt.key(Key::Enter.into());
    rt.frame(0.05);
    assert!(rt.state.prefs.tasks.task_text(1).contains("第二项已修改"));
    // Cancel inline edit with Esc does not close the task page.
    rt.click("todo-edit-0");
    rt.frame(0.05);
    rt.key(Key::Escape.into());
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));
    assert!(rt.find("task-todo-edit").is_none());
    // Bottom add-todo box kept its draft text untouched!
    rt.click("todo-save");
    rt.frame(0.05);
    assert!(rt.state.prefs.tasks.task_text(1).contains("草稿待办"));

    // Single-step unlink removes direct member without closing page; subagent has no unlink button.
    assert!(rt.find(&format!("task-unlink-{parent}")).is_some());
    assert!(rt.find(&format!("task-unlink-{child}")).is_none());
    rt.click(&format!("task-unlink-{parent}"));
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));
    assert!(layout(&rt.state).tasks["group:1"].members.is_empty());
    assert!(!rt.state.sessions[parent].meta.deleted);
}
