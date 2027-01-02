use super::*;

#[test]
fn referenced_screenshot_follows_the_pill_through_removal_undo_and_send() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use references::{WebContent, WebReference};
    let mut rt = crate::app().headless_runtime((1060., 760.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    let generative = rt.state.prefs.generative;
    let chat = rt.state.sessions.current_mut();
    chat.meta.thread = Some("thread".into());
    chat.session.subscription = crate::chat::Subscription::Subscribed;
    chat.session.generative = Some(generative);
    let url = format!("data:image/png;base64,{}", STANDARD.encode(crate::ui::LOGO));
    let web = WebReference {
        title: "工作台".into(),
        url: "http://localhost:5000/".into(),
        content: WebContent::Element {
            selector: "#save".into(),
            tag: "button".into(),
            text: "保存\n文件".into(),
            size: [80, 32],
            styles: None,
            screenshot: Some(url.clone()),
        },
    };
    let edit = &mut chat.input.draft.text;
    web.insert(edit, 0..0);
    let id = edit.pills().next().unwrap().1.to_owned();
    assert!(!edit.text.contains('\n'));
    assert!(!references::copy(&id).unwrap().contains("base64"));
    rt.frame(0.);
    rt.update(|s, tx| preview::toggle(s, &id, tx));
    rt.frame(0.05);
    assert!(rt.find("reference-screenshot").is_some());
    rt.click("reference-remove");
    rt.frame(0.1);
    assert!(rt.state.current().input.draft.empty());
    assert!(rt.state.current().input.draft.user_parts().is_empty());
    rt.state.sessions.current_mut().input.draft.text.undo();
    let draft = &rt.state.current().input.draft;
    assert_eq!(draft.user_parts().len(), 1);
    assert!(draft.files.is_empty());
    // Undo restores the selection over the removed pill. Append after it.
    let edit = &mut rt.state.sessions.current_mut().input.draft.text;
    edit.set_caret(edit.text.len());
    rt.update(|s, tx| crate::workbench::quote(s, "build failed".into(), tx));
    rt.update(|s, tx| s.submit_prompt(crate::chat::SendMode::Queue, tx));
    let sent = requests
        .try_iter()
        .find(|r| r["method"] == "turn/start")
        .unwrap();
    let parts = sent["params"]["input"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0]["text"], format!("{}\nbuild failed", web.prompt()));
    assert_eq!(parts[1]["url"].as_str(), Some(url.as_str()));
}

#[test]
fn completing_inline_tokens_respects_chinese_text_and_caret_moves() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    rt.frame(0.);
    rt.click("prompt");
    rt.paste("请看@文");
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Files));
    let root = rt.state.current().workspace.project.clone();
    rt.state.suggest.choices = vec![Choice::Reference {
        reference: Reference::file(&root.join("文 档.md")),
        source: None,
        description: String::new(),
    }];
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    rt.paste("，调用$rev");
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Skills));
    rt.state.suggest.choices = vec![Choice::Reference {
        reference: Reference {
            kind: references::Kind::Skill,
            name: "review".into(),
            path: "review/SKILL.md".into(),
        },
        source: Some("项目".into()),
        description: String::new(),
    }];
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

#[test]
fn up_moves_through_visual_lines_then_to_start_before_recalling() {
    let mut rt = crate::app().headless_runtime((900., 700.), rune::Env::new(true, 1.));
    let item = serde_json::json!({"type":"userMessage","id":"q","content":[{"type":"text","text":"上一条"}]});
    rt.state
        .sessions
        .current_mut()
        .history
        .snapshot(crate::items::Item::parse("t", &item, false).unwrap());
    rt.frame(0.);
    rt.click("prompt");
    let draft = "编辑中文草稿".repeat(9);
    rt.paste(&draft);
    rt.frame(0.05);
    rt.key(Key::Up.into());
    rt.frame(0.05);
    let pos = rt.state.current().input.draft.text.focus;
    assert!(pos > 0 && pos < draft.len());
    rt.key(Key::Up.into());
    rt.frame(0.05);
    assert_eq!(rt.state.current().input.draft.text.focus, 0);
    assert_eq!(rt.state.current().input.draft.text.text, draft);
    rt.key(Key::Up.into());
    rt.frame(0.05);
    assert_eq!(rt.state.current().input.draft.text.text, "上一条");
    rt.key(Key::Down.into());
    rt.frame(0.05);
    assert_eq!(rt.state.current().input.draft.text.text, draft);
}

#[test]
fn zero_match_command_menu_does_not_swallow_enter_or_tab() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    let generative = rt.state.prefs.generative;
    let chat = rt.state.sessions.current_mut();
    chat.meta.thread = Some("thread".into());
    chat.session.subscription = crate::chat::Subscription::Subscribed;
    chat.session.generative = Some(generative);
    rt.frame(0.);
    rt.click("prompt");

    // Mid-sentence slash path opens Menu::Commands with zero matches.
    rt.paste("请检查 /api/v1/users");
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Commands));
    assert!(rt.state.suggest.choices.is_empty());

    // Tab must close Menu::Commands and not be swallowed.
    let tab_handled = rt
        .state
        .input_key(&Key::Tab.into(), &mut Tx::default());
    assert!(!tab_handled);
    assert_eq!(rt.state.menu, None);

    // Re-trigger zero-match Commands menu; Enter must close menu and submit prompt.
    rt.paste("/profile");
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Commands));
    assert!(rt.state.suggest.choices.is_empty());
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    assert_eq!(rt.state.menu, None);
    let sent = requests
        .try_iter()
        .find(|r| r["method"] == "turn/start")
        .expect("Enter on zero-match slash menu should submit prompt");
    assert_eq!(sent["params"]["input"][0]["text"], "请检查 /api/v1/users/profile");

    // Matching slash command still selects via Enter.
    rt.state.config.collaboration = true;
    rt.paste("/plan");
    rt.frame(0.02);
    assert_eq!(rt.state.menu, Some(Menu::Commands));
    assert!(!rt.state.suggest.choices.is_empty());
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    assert!(rt.state.current().input.options.plan);
    assert!(rt.state.current().input.draft.text.text.is_empty());
}

#[test]
fn text_and_terminal_pills_single_click_preview_and_double_click_expand() {
    use references::Inline;
    let mut rt = crate::app().headless_runtime((1060., 760.), rune::Env::new(true, 1.));
    rt.frame(0.);

    // 1. Pasted long text pill: single-click previews, slow click closes, double-click expands.
    let body = (1..=30)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let edit = &mut rt.state.sessions.current_mut().input.draft.text;
    assert!(editing::insert_text(edit, &body));
    let text_id = edit.pills().next().unwrap().1.to_owned();
    let pt = rune::PointerPress { x: 40., y: 40. };

    rt.frame(1.0);
    rt.update(|s, tx| assert!(editing::expand(s, &text_id, pt, tx)));
    rt.frame(0.02);
    assert!(rt.find("reference-preview").is_some());
    assert!(rt.find("reference-expand").is_some());
    assert!(rt.find("reference-remove").is_some());
    assert_eq!(
        rt.state.suggest.preview.as_ref().unwrap().title(),
        "粘贴文本（30 行）"
    );
    assert_eq!(rt.state.current().input.draft.text.pills().count(), 1);

    // Clicking again after double-click interval toggles preview closed without expanding.
    rt.frame(0.6);
    rt.update(|s, tx| assert!(editing::expand(s, &text_id, pt, tx)));
    rt.frame(0.02);
    assert!(rt.find("reference-preview").is_none());
    assert_eq!(rt.state.current().input.draft.text.pills().count(), 1);

    // Double-clicking within double-click interval expands inline and closes preview.
    rt.frame(0.6);
    rt.update(|s, tx| assert!(editing::expand(s, &text_id, pt, tx)));
    rt.frame(0.15);
    rt.update(|s, tx| assert!(editing::expand(s, &text_id, pt, tx)));
    rt.frame(0.02);
    assert!(rt.find("reference-preview").is_none());
    assert_eq!(rt.state.current().input.draft.text.pills().count(), 0);
    assert_eq!(rt.state.current().input.draft.text.text, body);

    // 2. @diff pill: preview shows clean label + line count, "转为文本" button expands inline.
    rt.state.sessions.current_mut().input.draft.text = TextEdit::new("");
    let diff_body = "diff --git a/a b/a\n+hello";
    Inline::Text(diff_body).insert(
        &mut rt.state.sessions.current_mut().input.draft.text,
        0..0,
        "@Git 变更",
    );
    let diff_id = rt
        .state
        .current()
        .input
        .draft
        .text
        .pills()
        .next()
        .unwrap()
        .1
        .to_owned();
    rt.frame(0.6);
    rt.update(|s, tx| assert!(editing::expand(s, &diff_id, pt, tx)));
    rt.frame(0.02);
    assert_eq!(
        rt.state.suggest.preview.as_ref().unwrap().title(),
        "Git 变更（2 行）"
    );
    rt.click("reference-expand");
    rt.frame(0.02);
    assert!(rt.find("reference-preview").is_none());
    assert_eq!(rt.state.current().input.draft.text.text, diff_body);

    // 3. Terminal pill: single-click previews, double-click expands inline.
    rt.state.sessions.current_mut().input.draft.text = TextEdit::new("");
    let term_body = "cargo test\nok";
    Inline::Terminal(term_body).insert(
        &mut rt.state.sessions.current_mut().input.draft.text,
        0..0,
        "终端输出（2 行）",
    );
    let term_id = rt
        .state
        .current()
        .input
        .draft
        .text
        .pills()
        .next()
        .unwrap()
        .1
        .to_owned();
    rt.frame(0.6);
    rt.update(|s, tx| assert!(editing::expand(s, &term_id, pt, tx)));
    rt.frame(0.02);
    assert!(rt.find("reference-preview").is_some());
    rt.frame(0.15);
    rt.update(|s, tx| assert!(editing::expand(s, &term_id, pt, tx)));
    rt.frame(0.02);
    assert!(rt.find("reference-preview").is_none());
    assert_eq!(rt.state.current().input.draft.text.text, term_body);
}
