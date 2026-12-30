use super::*;

#[test]
fn completing_inline_tokens_respects_chinese_text_and_caret_moves() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    rt.frame(0.);
    rt.click("prompt");
    rt.paste("请看@文");
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Files));
    let root = rt.state.current().workspace.project.clone();
    rt.state.suggest.choices = vec![Choice::Reference(
        Reference::file(&root.join("文 档.md")),
        String::new(),
    )];
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    rt.paste("，调用$rev");
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Skills));
    rt.state.suggest.choices = vec![Choice::Reference(
        Reference {
            kind: references::Kind::Skill,
            name: "review".into(),
            path: "review/SKILL.md".into(),
        },
        String::new(),
    )];
    rt.state.suggest.picked = 0;
    rt.key(Key::Tab.into());
    rt.frame(0.02);
    let draft = &rt.state.current().input.draft;
    assert_eq!(draft.text.text, "请看@文 档.md，调用$review");
    assert!(draft.files.is_empty());
    assert_eq!(draft.text.pills().count(), 2);
    rt.paste("@draft");
    rt.frame(0.02);
    rt.key(Key::Left.into());
    rt.frame(0.02);
    assert_eq!(rt.state.menu, None);
}

#[test]
fn prompt_resize_tracks_top_edge_and_resets_after_send() {
    let mut rt = crate::app().headless_runtime((1080., 800.), rune::Env::new(true, 1.));
    rt.frame(0.);
    let (x, y) = rt.find("prompt-resize").unwrap();
    let old = rt.state.current().input.measured_prompt;
    rt.pointer_down(x, y);
    rt.pointer_move(x, y - 100.);
    rt.pointer_up(x, y - 100.);
    rt.frame(0.2);
    assert!(rt.state.current().input.prompt_height.unwrap() > old + 80.);
    rt.state.sessions[ChatId(0)].turn_state.id = Some("running".into());
    rt.state.sessions[ChatId(0)].input.draft.text.insert("test");
    rt.state
        .submit(crate::chat::SendMode::Queue, &mut Tx::default());
    assert!(rt.state.current().input.prompt_height.is_none());
}
#[test]
fn blank_space_and_picker_actions_return_focus_to_the_prompt() {
    let mut rt = crate::app().headless_runtime((1170., 840.), rune::Env::new(true, 1.));
    crate::picker::demo(&mut rt.state);
    rt.state.menu = None;
    rt.state.sessions[ChatId(0)].input.prompt_height = Some(110.);
    rt.frame(0.);
    rt.click("search-threads");
    let (x, y) = rt.find("prompt-area").unwrap();
    rt.pointer_down(x, y + 38.);
    rt.pointer_up(x, y + 38.);
    rt.frame(0.02);
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
    rt.click("search-threads");
    rt.click("controls-space");
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
    rt.click("permission");
    rt.click("access-read-only");
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
    rt.key(Key::Escape.into());
    rt.click("model");
    rt.click("model-gpt-6.2");
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
    assert_eq!(
        rt.state.current().input.options.model.as_deref(),
        Some("gpt-6.2")
    );
}
