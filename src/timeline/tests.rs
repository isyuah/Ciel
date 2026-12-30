use super::*;
use crate::ChatId;

#[test]
fn active_group_keeps_the_completed_thought_until_the_next_step() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1040., 760.), rune::Env::new(true, 1.));
    progress_demo(&mut rt.state);
    let title = |rt: &rune::Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("group-demo/2") && !e.exiting)
            .unwrap()
            .label
            .unwrap()
    };
    rt.frame(0.);
    assert_eq!(title(&rt), "Designing image fallback");
    for (item, expected) in [
        (
            json!({"type":"reasoning","id":"5"}),
            "Designing image fallback",
        ),
        (
            json!({"type":"commandExecution","id":"6","command":"git status"}),
            "正在思考…",
        ),
    ] {
        rt.update(move |s, _| {
            s.sessions[ChatId(0)]
                .history
                .snapshot(Item::parse("demo", &item, false).unwrap());
        });
        rt.frame(1. / 60.);
        assert_eq!(title(&rt), expected);
    }
}

#[test]
fn expanding_work_reveals_the_output_without_losing_its_start() {
    use serde_json::json;
    for (group, pinned, offset, lines) in [
        (false, false, 460., 6),
        (false, false, 110., 60),
        (false, true, 0., 60),
        (false, true, 0., 6),
        (true, false, 470., 6),
        (true, true, 0., 60),
        (false, false, 33., 60),
        (true, false, 0., 60),
    ] {
        let mut rt = crate::app().headless_runtime((1040., 760.), rune::Env::new(true, 1.));
        let history = &mut rt.state.sessions[ChatId(0)].history;
        for i in 0..26 {
            history.snapshot(
                Item::parse(
                    "t",
                    &json!({"id":i.to_string(),"type":"agentMessage","text":"before"}),
                    false,
                )
                .unwrap(),
            );
        }
        let summary = format!("**标题**\n{}", "正文\n\n".repeat(lines));
        let reasoning = json!({"id":"r","type":"reasoning","summary":[summary]});
        let mut item = Item::parse("t", &reasoning, false).unwrap();
        item.group_open = !group;
        item.expanded = group;
        history.snapshot(item);
        if !pinned {
            for i in 30..58 {
                history.snapshot(
                    Item::parse(
                        "t",
                        &json!({"id":i.to_string(),"type":"agentMessage","text":"after"}),
                        false,
                    )
                    .unwrap(),
                );
            }
        }
        rt.frame(0.);
        rt.settle_all();
        let key = if group { "group-t/r" } else { "detail-t/r" };
        if !pinned {
            rt.update(|_, tx| tx.scroll_key_to(key, offset));
        }
        rt.frame(1. / 60.);
        assert_eq!(rt.scroll_pinned("timeline"), Some(pinned));
        let view = rt.presented("timeline").unwrap().0;
        let top = view[1] + if group { 0. } else { 33. };
        let initial = rt.presented(key).unwrap().0[1];
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        let mut positions = [0.; 54];
        for position in &mut positions {
            rt.frame(1. / 60.);
            *position = rt.presented(key).unwrap().0[1];
        }
        let output = rt.presented("output-t/r").unwrap().0;
        let header = rt.presented(key).unwrap().0;
        assert!(
            (positions[0] - initial).abs() < 1.,
            "{key} {pinned} {lines} {initial} -> {positions:?}"
        );
        assert!(
            positions.windows(2).all(|p| p[1] <= p[0] + 0.5),
            "{key}: {positions:?}"
        );
        if initial > top + 1. {
            assert!(positions.windows(2).filter(|p| p[0] - p[1] > 0.5).count() >= 5);
        }
        assert!(header[1] >= top - 1. && output[1] >= header[1] + header[3] - 1.);
        if lines > 10 {
            assert!((header[1] - top).abs() < 1.);
        } else {
            let gap = view[1] + view[3] - (output[1] + output[3]);
            assert!((-1.0..=14.0).contains(&gap), "{key}: {gap}");
        }
    }
}

#[test]
fn scrolling_during_reveal_takes_over_the_timeline() {
    let mut rt = crate::app().headless_runtime((1040., 760.), rune::Env::new(true, 1.));
    sticky_demo(&mut rt.state);
    rt.frame(0.);
    rt.settle_all();
    let key = "detail-demo/5";
    rt.update(|_, tx| tx.scroll_key_to(key, 420.));
    rt.frame(1. / 60.);
    let (x, y) = rt.find(key).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..5 {
        rt.frame(1. / 60.);
    }
    let moving = rt.find(key).unwrap().1;
    assert!(moving < y);
    rt.wheel(x, y, 60.);
    for _ in 0..54 {
        rt.frame(1. / 60.);
    }
    assert!(rt.find(key).unwrap().1 > moving);
}

#[test]
fn unpinned_disclosures_animate_after_the_previous_fold_has_settled() {
    let mut rt = crate::app().headless_runtime((1040., 760.), rune::Env::new(true, 1.));
    sticky_demo(&mut rt.state);
    rt.frame(0.);
    rt.settle_all();
    rt.frame(1. / 60.);
    assert_eq!(rt.scroll_pinned("timeline"), Some(true));
    rt.update(|_, tx| tx.scroll_key_to("detail-demo/5", 100.));
    rt.frame(1. / 60.);
    let stuck = |rt: &rune::Runtime<State>, key: &str| {
        rt.elements()
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap()
            .stuck
    };
    assert!(stuck(&rt, "group-demo/2") > 0.);

    // Measure the space opened below the header, including exiting rows on collapse.
    let animate = |rt: &mut rune::Runtime<State>, header: &str, next: &str, opening: bool| {
        assert_eq!(rt.scroll_pinned("timeline"), Some(false));
        let (x, y) = rt.find(header).unwrap();
        let start = rt.find(next).unwrap().1;
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        // Run past the spring's invisible tail before clicking the same row again.
        let mut distances = [0.; 72];
        for distance in &mut distances {
            rt.frame(1. / 60.);
            assert!(
                (rt.find(header).unwrap().1 - y).abs() < 1.,
                "{header} jumped"
            );
            let delta = rt.find(next).unwrap().1 - start;
            *distance = if opening { delta } else { -delta };
        }
        let end = *distances.last().unwrap();
        assert!(
            end > 0. && distances[0] < end,
            "{header}: {} to {end}",
            distances[0]
        );
        let steps = distances.windows(2).filter(|d| d[1] - d[0] > 0.5).count();
        assert!(steps >= 5, "{header}: {distances:?}");
    };
    animate(&mut rt, "detail-demo/6", "end-demo/2", true);
    animate(&mut rt, "detail-demo/6", "end-demo/2", false);
    animate(&mut rt, "detail-demo/6", "end-demo/2", true);
    animate(&mut rt, "detail-demo/5", "detail-demo/6", true);

    // Collapsing a stuck step or group must reposition the rows in the same frame.
    for (header, removed) in [
        ("detail-demo/3", "output-demo/3"),
        ("group-demo/2", "detail-demo/3"),
    ] {
        assert!(stuck(&rt, header) > 0.);
        let (x, y) = rt.find(header).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        assert!((rt.find(header).unwrap().1 - y).abs() < 1.);
        assert!(rt.presented(removed).is_none(), "ghost of {removed}");
    }
    animate(&mut rt, "group-demo/2", "gallery-demo/7", true);
}

#[test]
fn disclosure_time_is_independent_of_output_length() {
    let frames_to_open = |lines| {
        let mut rt = crate::app().headless_runtime((1040., 2300.), rune::Env::new(true, 1.));
        sticky_demo(&mut rt.state);
        let history = &mut rt.state.sessions[ChatId(0)].history;
        history.items[2].expanded = false;
        history.items[2].body = "output\n".repeat(lines);
        history.layout();
        rt.frame(0.);
        rt.settle_all();
        let next = "detail-demo/5";
        let start = rt.find(next).unwrap().1;
        let (x, y) = rt.find("detail-demo/3").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        let mut positions = vec![];
        for _ in 0..36 {
            rt.frame(1. / 60.);
            positions.push(rt.find(next).unwrap().1);
        }
        rt.settle_all();
        rt.frame(1. / 60.);
        let distance = rt.find(next).unwrap().1 - start;
        assert!(distance > 0.);
        positions
            .iter()
            .position(|y| y - start >= distance * 0.95)
            .unwrap()
            + 1
    };
    let short = frames_to_open(2);
    let tall = frames_to_open(64);
    assert!(
        (5..=22).contains(&tall) && short.abs_diff(tall) <= 3,
        "{short} vs {tall}"
    );
}

#[test]
fn mcp_summary_names_distinct_integrations_without_counting_them_as_tools() {
    let s = State::new();
    let steps = ["Context7", "Context7", "Docs"].map(|name| {
        Item::parse("t", &serde_json::json!({"id":name,"type":"mcpToolCall","server":"tools","appContext":{"appName":name,"connectorId":name}}),false).unwrap()
    });
    assert_eq!(
        work::summary(&s, &steps).0,
        "已使用 Context7 集成，已使用 Docs 集成"
    );
}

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
    let (short, _) = rt.find("audio-one-0").unwrap();
    let (first, _) = rt.find("audio-both-0").unwrap();
    assert!((short + 174. - 550.).abs() < 1., "{short}");
    assert!((first - 174.).abs() < 1., "{first}");
    let (max, _) = rt.scroll_max_f64("parts-both").unwrap();
    assert!((max - 152.).abs() < 1., "{max}");
    rt.update(|_, tx| tx.scroll_to_x_f64("parts-both", max));
    rt.frame(0.);
    assert_eq!(rt.scroll_offset_f64("parts-both").unwrap().0, max);
    let (last, _) = rt.find("audio-both-1").unwrap();
    assert!((last + 174. - 550.).abs() < 1., "{last}");
}

#[test]
fn gutter_wheel_scrolls_centered_timeline() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1440., 800.), rune::Env::new(true, 1.));
    rt.state.prefs.reading_width = 0;
    for i in 0..24 {
        let user = json!({"id":format!("u{i}"),"type":"userMessage","content":[{"type":"text","text":format!("问题 {i}")}]});
        let reply = json!({"id":format!("a{i}"),"type":"agentMessage","text":format!("回复内容 {i}\n\n{}", "详细说明。".repeat(24))});
        rt.state.sessions[ChatId(0)]
            .history
            .snapshot(Item::parse(&format!("t{i}"), &user, false).unwrap());
        rt.state.sessions[ChatId(0)]
            .history
            .snapshot(Item::parse(&format!("t{i}"), &reply, false).unwrap());
    }
    rt.frame(0.);
    rt.update(|_, tx| tx.scroll_to_bottom_instant("timeline"));
    rt.frame(0.);
    let timeline_rect = rt.presented("timeline").unwrap().0;
    let rows_rect = rt.presented("rows-0").unwrap().0;
    assert!(
        timeline_rect[2] > rows_rect[2] + 150.,
        "expected wide scroller gutter: timeline={timeline_rect:?} rows={rows_rect:?}"
    );
    let before = rt.scroll_offset_f64("timeline").unwrap().1;
    assert!(before > 200., "{before}");
    // Wheel in the right blank gutter outside the centered reading column.
    let right_gutter_x = rows_rect[0] + rows_rect[2] + 40.;
    let mid_y = timeline_rect[1] + timeline_rect[3] / 2.;
    rt.wheel(right_gutter_x, mid_y, 240.);
    rt.frame(1. / 60.);
    let after_right = rt.scroll_offset_f64("timeline").unwrap().1;
    assert!(
        after_right < before - 50.,
        "right gutter wheel did not scroll: before={before} after={after_right}"
    );
    // Wheel in the left blank gutter (avoiding the 28px rail on the far left).
    let left_gutter_x = rows_rect[0] - 40.;
    rt.wheel(left_gutter_x, mid_y, 240.);
    rt.frame(1. / 60.);
    let after_left = rt.scroll_offset_f64("timeline").unwrap().1;
    assert!(
        after_left < after_right - 50.,
        "left gutter wheel did not scroll: before={after_right} after={after_left}"
    );
}

#[test]
fn optimistic_message_shows_spinner_and_in_place_retry() {
    let mut rt = crate::app().headless_runtime((1200., 800.), rune::Env::new(true, 1.));
    let (server, requests) = crate::codex::Server::in_memory();
    rt.state.rpc.server = Some(server);
    rt.state.rpc.ready = true;
    rt.state.sessions[ChatId(0)].meta.thread = Some("t".into());
    rt.state.sessions.threads.insert("t".into(), ChatId(0));
    rt.state.sessions[ChatId(0)].session.resumed = true;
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
