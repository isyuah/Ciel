use super::*;
use matching::context;

#[test]
fn search_reveals_each_match_in_an_offscreen_multiscreen_message() {
    let mut rt = crate::app().headless_runtime((1040., 720.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    let thread = json!({"id":"found", "name":"长回答", "cwd":std::env::current_dir().unwrap()});
    rt.state.register(&thread);
    let id = rt.state.sessions.threads["found"];
    let history = &mut rt.state.sessions[id].history;
    history.loaded = true;
    for i in 0..90 {
        let text = if i == 12 {
            format!(
                "## 目标甲\n\n{}**目标乙**\n\n{}",
                "多行内容\n\n".repeat(92),
                "结尾\n\n".repeat(40)
            )
        } else {
            format!("回复 {i}")
        };
        history.snapshot(
            crate::items::Item::parse(
                "turn",
                &json!({
                    "type":"agentMessage", "id":i.to_string(), "text":text
                }),
                false,
            )
            .unwrap(),
        );
    }
    rt.frame(0.);
    rt.update(|s, tx| s.select(id, tx));
    rt.update(crate::workbench::new_terminal);
    rt.frame(0.016);
    rt.settle_all();
    rt.click("workbench-maximize");
    rt.frame(0.016);
    rt.settle_all();
    assert!(rt.find("timeline").is_none());
    rt.update(|s, _| s.global_search("目标".into()));
    let stream = requests
        .try_iter()
        .find(|r| r["method"] == "thread/search/stream")
        .unwrap();
    rt.state
        .receive(
            json!({"id":stream["id"],"result":{"data":[{"thread":thread, "snippet":"目标乙"}]}}),
        )
        .unwrap();
    rt.update_if(poll);
    rt.frame(0.016);
    rt.settle_all();
    rt.key(Key::Enter.into());
    rt.frame(0.016);
    assert_eq!(rt.presented_focus_key(), Some("find-text"));
    let request = requests
        .try_iter()
        .find(|r| r["method"] == "thread/searchOccurrences")
        .unwrap();
    rt.state
        .receive(json!({"id":request["id"],"result":{"data":[{"turnId":"turn", "itemId":"12"}]}}))
        .unwrap();
    rt.update_if(poll);
    for step in 0..3 {
        if step != 0 {
            let mut enter: rune::KeyEvent = Key::Enter.into();
            enter.mods.shift = step == 2;
            rt.key(enter);
        }
        rt.frame(0.016);
        rt.settle_all();
        let view = rt.presented("timeline").unwrap().0;
        let row = rt.presented("message-turn/12");
        let key = format!("find-12-{}", rt.state.search.local.matches[step % 2].1);
        let mark = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(&key));
        let hit = mark
            .unwrap_or_else(|| panic!("step {step} missing {key}, row {row:?}, view {view:?}"))
            .rect;
        assert!(
            hit[1] >= view[1] && hit[1] + hit[3] <= view[1] + view[3],
            "step {step}: {hit:?} {view:?}"
        );
        assert!(rt.state.search.local.source_row.is_none());
    }
}

#[test]
fn hidden_link_destination_shows_source_hit() {
    let mut rt = crate::app().headless_runtime((1040., 720.), rune::Env::new(true, 1.));
    rt.state.sessions[ChatId(0)].history.snapshot(
        crate::items::Item::parse(
            "turn",
            &json!({
                "type":"agentMessage", "id":"a", "text":"[链接](https://example.org/hidden)"
            }),
            false,
        )
        .unwrap(),
    );
    rt.frame(0.);
    rt.update(|s, tx| {
        s.search.local.query = TextEdit::new("hidden");
        open(s, tx);
    });
    rt.frame(0.016);
    // Source-only matches are revealed after Markdown layout reports no span.
    rt.frame(0.016);
    rt.settle_all();
    assert!(rt.elements().iter().any(|e| {
        e.key
            .as_deref()
            .is_some_and(|k| k.starts_with("source-find-"))
    }));
}

#[test]
fn unicode_case_and_offsets() {
    assert_eq!(matches("İ中文A", "中文a", false), vec![2..9]);
    assert!(matches("a", "A", true).is_empty());
}
#[test]
fn stale_partial_results_are_ignored() {
    let mut s = State::new();
    s.search.global.stream = Some(5);
    notify(
        &mut s,
        "thread/search/partial",
        &json!({"requestId":4,"data":[{"thread":{"id":"old"}}]}),
    );
    assert!(s.search.global.results.is_empty());
}
#[test]
fn context_shows_late_unicode_hits_and_keeps_highlight_ranges_valid() {
    let body = format!("{}\n通道 Rust 语言", "前文".repeat(200));
    let line = context(&body, "RUST");
    assert!(line.starts_with('…'));
    assert_eq!(&line[matches(&line, "rust", false)[0].clone()], "Rust");
}
