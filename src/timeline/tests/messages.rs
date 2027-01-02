use super::*;

#[test]
fn visually_long_prompt_folds_without_truncating_history() {
    let mut rt = crate::app().headless_runtime((1080., 850.), rune::Env::new(true, 1.));
    let text = "详细的日志内容 1234567890 ".repeat(100);
    let item = Item::parse(
        "t",
        &serde_json::json!({"type":"userMessage","id":"u","content":[{"type":"text","text":text}]}),
        false,
    )
    .unwrap();
    rt.state.sessions[ChatId(0)].history.snapshot(item);
    rt.frame(0.);
    rt.frame(0.1);
    assert!(rt.state.current().history.items[0].long_prompt);
    rt.click("prompt-fold-0");
    rt.frame(0.2);
    assert!(rt.state.current().history.items[0].expanded);
    assert_eq!(rt.state.current().history.items[0].body, text);
    rt.settle_all();
    rt.update(|_, tx| tx.scroll_into_view("prompt-fold-0"));
    rt.frame(0.1);
    rt.settle_all();
    rt.click("prompt-fold-0");
    // Closing from below the first screen rebases the viewport before folding.
    rt.frame(1. / 60.);
    assert!(!rt.state.current().history.items[0].expanded);
    assert_eq!(rt.state.current().history.items[0].body, text);
}

#[test]
fn long_prompt_expands_and_collapses_with_a_visible_row_anchor() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1040., 760.), rune::Env::new(true, 1.));
    let h = &mut rt.state.sessions[ChatId(0)].history;
    let reply = |i| {
        Item::parse(
            "t",
            &json!({"type":"agentMessage","id":format!("a{i}"),"text":"回复"}),
            false,
        )
        .unwrap()
    };
    for i in 0..20 {
        h.snapshot(reply(i));
    }
    let prompt = "详细的日志内容 1234567890 ".repeat(240);
    h.snapshot(
        Item::parse(
            "t",
            &json!({"type":"userMessage","id":"u","content":[{"type":"text","text":prompt}]}),
            false,
        )
        .unwrap(),
    );
    for i in 20..48 {
        h.snapshot(reply(i));
    }
    rt.frame(0.);
    rt.settle_all();
    let key = "message-t/u";
    let button = "prompt-fold-20";
    rt.update(|_, tx| tx.scroll_key_to(key, 90.));
    // Mount the virtual row, then deliver its layout observer and commit the disclosure.
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
    rt.settle_all();
    assert!(rt.state.current().history.items[20].long_prompt);
    assert_eq!(rt.scroll_pinned("timeline"), Some(false));
    let view = rt.presented("timeline").unwrap().0;
    let initial = rt.presented(key).unwrap().0;
    let (x, y) = rt.find(button).unwrap();
    assert!((view[1]..view[1] + view[3]).contains(&y));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    let mut expanded_heights = [0.; 54];
    for height in &mut expanded_heights {
        rt.frame(1. / 60.);
        *height = rt.presented(key).unwrap().0[3];
    }
    let expanded = rt.presented(key).unwrap().0;
    assert!(
        (expanded[1] - view[1]).abs() < 1. && expanded[3] > view[3],
        "{expanded:?} {view:?}"
    );
    assert!(
        expanded_heights
            .windows(2)
            .filter(|pair| pair[1] > pair[0] + 1.)
            .count()
            >= 5,
        "{expanded_heights:?}"
    );

    // Scroll through the message to its lower edge, leaving later replies below it.
    let distance = expanded[3] - view[3] + 140.;
    rt.wheel(view[0] + view[2] / 2., view[1] + 240., -distance);
    rt.frame(1. / 60.);
    let (x, y) = rt.find(button).unwrap();
    assert!(rt.presented(key).unwrap().0[1] < view[1] - view[3]);
    assert!((view[1]..view[1] + view[3]).contains(&y), "{y} {view:?}");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    let mut collapsed_heights = [0.; 54];
    for height in &mut collapsed_heights {
        rt.frame(1. / 60.);
        let rect = rt.presented(key).unwrap().0;
        assert!((rect[1] - view[1]).abs() < 1., "{rect:?} {view:?}");
        *height = rect[3];
    }
    assert!(
        collapsed_heights
            .windows(2)
            .filter(|pair| pair[1] < pair[0] - 1.)
            .count()
            >= 5,
        "{collapsed_heights:?}"
    );
    let view = rt.presented("timeline").unwrap().0;
    let collapsed = rt.presented(key).unwrap().0;
    assert!(
        (collapsed[1] - view[1]).abs() < 1.,
        "{collapsed:?} {view:?}"
    );
    assert!((collapsed[3] - initial[3]).abs() < 1.);
    let next = rt.presented("message-t/a20").unwrap().0;
    assert!((next[1] - collapsed[1] - collapsed[3]).abs() < 1.);
}

#[test]
fn short_attachment_rows_align_right_and_overflow_keeps_first_card_reachable() {
    let mut rt = rune::Runtime::new(
        State::new(),
        |s, _| {
            let files = [
                UserPart::Audio("one.wav".into()),
                UserPart::Audio("two.wav".into()),
            ];
            col()
                .w_full()
                .child(crate::media::parts(s, &files[..1], "one", true))
                .child(crate::media::parts(s, &files, "both", true))
        },
        (550., 240.),
        rune::Env::new(true, 1.),
    );
    rt.frame(0.);
    let short = rt.presented("audio-one-0").unwrap().0;
    let single = rt.presented("parts-one").unwrap().0;
    let viewport = rt.presented("parts-both").unwrap().0;
    let first = rt.presented("audio-both-0").unwrap().0;
    assert!((short[0] + short[2] - single[0] - single[2]).abs() < 1.);
    assert!((first[0] - viewport[0]).abs() < 1.);
    let (max, _) = rt.scroll_max_f64("parts-both").unwrap();
    assert!(max > 0.);
    rt.update(|_, tx| tx.scroll_to_x_f64("parts-both", max));
    rt.frame(0.);
    assert_eq!(rt.scroll_offset_f64("parts-both").unwrap().0, max);
    let last = rt.presented("audio-both-1").unwrap().0;
    assert!((last[0] + last[2] - viewport[0] - viewport[2]).abs() < 1.);
}

#[test]
fn optimistic_message_shows_spinner_and_in_place_retry() {
    let mut rt = crate::app().headless_runtime((1200., 800.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    rt.state.sessions[ChatId(0)].meta.thread = Some("t".into());
    rt.state.sessions.threads.insert("t".into(), ChatId(0));
    rt.state.sessions[ChatId(0)].session.subscription = crate::chat::Subscription::Subscribed;
    rt.state.sessions[ChatId(0)].session.generative = Some(rt.state.prefs.generative);
    rt.state.sessions[ChatId(0)]
        .input
        .draft
        .text
        .insert("帮我看看这段代码");
    rt.state
        .submit(crate::chat::SendMode::Queue, &mut Tx::default());
    let first = requests.try_recv().unwrap();
    rt.frame(0.);
    assert!(rt.find("sending-spinner").is_some());
    assert!(rt.find("retry-failed-send").is_none());
    // Simulate send failure: spinner becomes an in-place retry button.
    rt.update(|s, _| s.sessions[ChatId(0)].fail_send("network timeout"));
    rt.frame(0.);
    assert!(rt.find("sending-spinner").is_none());
    assert!(rt.find("retry-failed-send").is_some());
    // Drain any background health probe before clicking retry.
    while requests.try_recv().is_ok() {}
    // Click retry in place: re-sends and restores the spinner without creating a second bubble.
    rt.click("retry-failed-send");
    rt.frame(0.);
    let retry = std::iter::from_fn(|| requests.try_recv().ok())
        .find(|req| req["method"] == "turn/start")
        .expect("expected turn/start on retry");
    assert_eq!(
        retry["params"]["input"][0]["text"],
        first["params"]["input"][0]["text"]
    );
    assert!(rt.find("sending-spinner").is_some());
    assert!(rt.find("retry-failed-send").is_none());
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| e.key.as_deref() == Some("optimistic-bubble"))
            .count(),
        1
    );
    assert!(rt.state.sessions[ChatId(0)].history.items.is_empty());
}

#[test]
fn user_message_preserves_single_line_breaks() {
    let measure = |body: &str| {
        let mut rt = crate::app().headless_runtime((1100., 760.), rune::Env::new(true, 1.));
        let item = Item::parse(
            "t",
            &serde_json::json!({"id":"u","type":"userMessage","content":[{"type":"text","text":body}]}),
            false,
        )
        .unwrap();
        rt.state.sessions[ChatId(0)].history.snapshot(item);
        let row_key = Row::Message(0).key(&rt.state.sessions[ChatId(0)].history);
        rt.frame(0.);
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(row_key.as_str()))
            .expect("user message row")
            .rect[3]
    };
    let single = measure("第一行 第二行");
    let multiline = measure("第一行\n第二行");
    assert!(
        multiline > single + 15.,
        "single newline in user message should render as a line break: single={single}, multiline={multiline}"
    );
}

#[test]
fn failed_optimistic_message_can_edit_back_into_composer_or_discard() {
    let mut rt = crate::app().headless_runtime((1200., 800.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    let chat = &mut rt.state.sessions[ChatId(0)];
    chat.meta.thread = Some("t".into());
    chat.session.subscription = crate::chat::Subscription::Subscribed;
    chat.session.generative = Some(rt.state.prefs.generative);
    chat.input.options.model = Some("gpt-5.4".into());
    chat.input
        .draft
        .files
        .push(crate::attachments::Attachment::File("notes.md".into()));
    chat.input.draft.text.insert("发送失败的消息");
    rt.state.sessions.threads.insert("t".into(), ChatId(0));
    rt.state
        .submit(crate::chat::SendMode::Queue, &mut Tx::default());
    let _ = requests.try_recv().unwrap();
    rt.update(|s, _| s.sessions[ChatId(0)].fail_send("network timeout"));
    rt.frame(0.);

    assert!(rt.find("retry-failed-send").is_some());
    assert!(rt.find("edit-failed-send").is_some());
    assert!(rt.find("discard-failed-send").is_some());

    // Non-empty composer draft must not be silently overwritten.
    rt.update(|s, _| {
        s.sessions[ChatId(0)]
            .input
            .draft
            .text
            .insert("已有新草稿");
    });
    rt.frame(0.);
    rt.click("edit-failed-send");
    rt.frame(0.);
    assert_eq!(rt.state.current().input.draft.text.text, "已有新草稿");
    assert!(matches!(
        rt.state.current().outbox.delivery,
        crate::chat::Delivery::Failed(_)
    ));

    // When composer is empty, edit-failed-send restores draft/attachments/options and focuses prompt.
    rt.update(|s, _| {
        s.sessions[ChatId(0)].input.draft = Default::default();
        s.sessions[ChatId(0)].input.options.model = None;
    });
    rt.frame(0.);
    rt.click("edit-failed-send");
    rt.frame(0.02);
    assert!(matches!(
        rt.state.current().outbox.delivery,
        crate::chat::Delivery::Idle
    ));
    assert_eq!(rt.state.current().input.draft.text.text, "发送失败的消息");
    assert_eq!(rt.state.current().input.draft.files.len(), 1);
    assert_eq!(
        rt.state.current().input.options.model.as_deref(),
        Some("gpt-5.4")
    );
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
    assert!(rt.find("retry-failed-send").is_none());

    // Re-send, fail again, and discard cleanly.
    rt.update(|s, tx| s.submit(crate::chat::SendMode::Queue, tx));
    while requests.try_recv().is_ok() {}
    rt.update(|s, _| s.sessions[ChatId(0)].fail_send("still failing"));
    rt.frame(0.);
    assert!(rt.find("discard-failed-send").is_some());
    rt.click("discard-failed-send");
    rt.frame(0.);
    assert!(matches!(
        rt.state.current().outbox.delivery,
        crate::chat::Delivery::Idle
    ));
    assert!(rt.state.current().input.draft.empty());
    assert!(rt.find("optimistic-bubble").is_none());
    assert!(rt.find("discard-failed-send").is_none());
}

#[test]
fn formula_copy_bar_collects_only_display_math_and_ignores_inline_spans() {
    assert!(super::markdown::formulas("设 $x = 1$ 且 $y = 2$，可得 \\(x + y = 3\\)。").is_empty());
    assert!(
        super::markdown::formulas("# 标题 $x$\n\n| 列 |\n|---|\n| $a+b$ |\n").is_empty()
    );
    assert_eq!(
        super::markdown::formulas(
            "行内 $x$ 和 $y$ 不应生成按钮：\n\n$$\nE = mc^2\n$$\n\n以及：\n\n\\[\n\\int_0^1 x\\,dx\n\\]\n\n```math\na^2 + b^2 = c^2\n```"
        ),
        vec![
            "E = mc^2".to_owned(),
            r"\int_0^1 x\,dx".to_owned(),
            "a^2 + b^2 = c^2".to_owned(),
        ]
    );

    let mut rt = crate::app().headless_runtime((1100., 760.), rune::Env::new(true, 1.));
    let inline_only = Item::parse(
        "t",
        &serde_json::json!({
            "id": "a1",
            "type": "agentMessage",
            "text": "若 $x > 0$ 且 $y > 0$，则 $x + y > 0$。"
        }),
        false,
    )
    .unwrap();
    rt.state.sessions[ChatId(0)].history.snapshot(inline_only);
    rt.frame(0.);
    assert!(rt.find("copy-formula-0").is_none());

    let mixed = Item::parse(
        "t",
        &serde_json::json!({
            "id": "a2",
            "type": "agentMessage",
            "text": "其中 $x$ 为变量：\n\n$$\nE = mc^2\n$$"
        }),
        false,
    )
    .unwrap();
    rt.update(|s, _| {
        s.sessions[ChatId(0)].history.snapshot(mixed);
    });
    rt.frame(0.05);
    assert!(rt.find("copy-formula-0").is_some());
    assert!(rt.find("copy-formula-1").is_none());
}
