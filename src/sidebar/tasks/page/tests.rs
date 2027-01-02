use super::*;
use crate::sidebar::tasks::{Disposition, apply, create, set_task_mode};
use rune::Key;
use serde_json::json;

#[test]
fn edit_reopen_and_start_a_chat_from_the_brief() {
    let mut rt = crate::app().headless_runtime((1180., 900.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        s.register(&json!({"id":"a", "name":"讨论搜索方案", "cwd":"D:/Ciel"}));
        create(s, s.sessions.threads["a"], "改进综合搜索".into());
        s.sessions.current_mut().input.draft.text.insert("原有草稿");
    });
    let original = rt.state.sessions.active;
    rt.frame(0.05);
    rt.click("group-open-1");
    rt.frame(0.05);
    assert!(crate::desktop::visible_active_chat(&rt.state).is_none());
    rt.click("task-description");
    rt.paste("让键盘可以切换分组");
    rt.frame(0.05);
    rt.click("task-todo");
    for todo in ["按类型分组", "验证循环跳转"] {
        rt.paste(todo);
        rt.frame(0.05);
        rt.key(Key::Enter.into());
        rt.frame(0.05);
    }
    rt.click("todo-check-0");
    rt.frame(0.05);
    rt.click("task-notes");
    rt.paste("个人备注");
    rt.frame(0.05);
    let member = rt.state.sessions.threads["a"];
    rt.click(&format!("task-member-{member}"));
    rt.frame(0.05);
    assert_eq!(rt.state.sessions.active, member);
    assert_eq!(rt.state.active_task(), None);
    rt.click("chat-task");
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));
    assert_eq!(rt.state.task_editor().notes.text, "个人备注");
    rt.click("task-new-context");
    rt.frame(0.05);
    let chat = rt.state.current();
    assert_eq!(rt.state.prefs.tasks.group(&chat.scope()), Some(1));
    assert_eq!(
        chat.input.draft.text.text.trim(),
        "事项：改进综合搜索\n让键盘可以切换分组\n- [ ] 验证循环跳转"
    );
    assert_eq!(
        rt.state.sessions[original].input.draft.text.text,
        "原有草稿"
    );
}

#[test]
fn completing_a_written_brief_and_quitting_during_autosave_preserves_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("drafts.sqlite3");
    let mut tx = Tx::default();
    let mut s = State::new();
    s.open_store(&file, std::sync::Arc::new(|| {})).unwrap();
    set_task_mode(&mut s, 1, &mut tx);
    let id = s.sessions.active;
    create(&mut s, id, "交付".into());
    open_task(&mut s, 1, &mut tx);
    s.task_editor().todo.insert("检查");
    save_todo(&mut s, &mut tx);
    edit_todo(&mut s, 0, &mut tx);
    s.task_editor().editing.as_mut().unwrap().1.insert("复查");
    save_todo_edit(&mut s, &mut tx);
    apply(&mut s, &[group_key(1)], Disposition::Settled(10), &mut tx);
    s.task_editor().description.insert("退出前的最后一次输入");
    text_changed(&mut s, &mut tx);
    s.close_drafts();
    let mut s = State::new();
    s.open_store(&file, std::sync::Arc::new(|| {})).unwrap();
    open_task(&mut s, 1, &mut tx);
    assert_eq!(s.task_editor().description.text, "退出前的最后一次输入");
    assert_eq!(s.prefs.tasks.briefs[&1].todos[0].text, "复查");
    remove_todo(&mut s, 0);
    assert!(s.prefs.tasks.briefs[&1].todos.is_empty());
    s.close_drafts();
}

#[test]
fn independent_task_links_searches_and_deletes_only_after_confirmation() {
    let mut rt = crate::app().headless_runtime((1180., 900.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, tx| {
        set_task_mode(s, 1, tx);
        s.register(&json!({"id":"solo","name":"现有会话"}));
    });
    rt.frame(0.05);
    rt.click("task-create");
    rt.frame(0.05);
    rt.paste("新事项");
    rt.frame(0.05);
    rt.click("task-save");
    rt.frame(0.05);
    assert_eq!(rt.state.active_task(), Some(1));
    assert!(layout(&rt.state).tasks["group:1"].members.is_empty());
    rt.click("task-notes");
    rt.paste("回归检查");
    rt.frame(0.05);
    let id = rt.state.sessions.threads["solo"];
    rt.click("task-link-existing");
    rt.frame(0.05);
    rt.click(&format!("link-{id}"));
    rt.frame(0.05);
    assert_eq!(layout(&rt.state).tasks["group:1"].members, [id]);
    rt.update(|s, _| {
        crate::sidebar::tasks::assign(s, id, None);
        s.nav.query = TextEdit::new("回归检查");
        s.nav.tasks.invalidate();
    });
    rt.frame(0.05);
    assert!(rt.find("group-open-1").is_some());
    rt.click("task-page-menu");
    rt.frame(0.05);
    rt.click("task-delete");
    rt.frame(0.05);
    assert_eq!(rt.state.prefs.tasks.briefs[&1].notes, "回归检查");
    rt.click("task-delete-confirm");
    rt.frame(0.05);
    assert!(rt.state.prefs.tasks.briefs.is_empty());
    assert!(!rt.state.sessions[id].meta.deleted);
}
