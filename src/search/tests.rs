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
fn combined_search_keeps_archive_cursors_and_ignores_late_events() {
    let (mut s, requests) = crate::test_support::connected();
    s.search.global.scope = 2;
    s.global_search("test".into());
    let live = requests.try_recv().unwrap();
    let archived = requests.try_recv().unwrap();
    assert_eq!(archived["params"]["archived"], true);
    notify(
        &mut s,
        "thread/search/partial",
        &json!({"requestId":live["id"],"data":[
            {"thread":{"id":"old"}}, {"thread":{"id":"preview"}},
            {"thread":{"id":"new"},"snippet":"interim"}
        ]}),
    );
    assert_eq!(s.search.global.snippets.len(), 3);
    for (request, id, at) in [(&archived, "old", 1), (&live, "new", 2)] {
        s.receive(json!({"id":request["id"],"result":{
            "data":[{"thread":{"id":id,"cwd":"D:/Ciel","recencyAt":at},"snippet":"final"}],
            "nextCursor":id
        }}))
        .unwrap();
    }
    let new = s.sessions.threads["new"];
    assert_eq!(s.search.global.results, [new, s.sessions.threads["old"]]);
    assert_eq!(s.search.global.snippets.len(), 2);
    assert_eq!(s.search.global.snippets[&new], "final");
    assert_eq!(s.search.global.sources[1].cursor.as_deref(), Some("old"));
    assert!(s.sessions[s.sessions.threads["old"]].meta.archived);
    s.global_search("new term".into());
    notify(
        &mut s,
        "thread/search/partial",
        &json!({"requestId":archived["id"],"data":[{"thread":{"id":"late"}}]}),
    );
    assert!(s.search.global.snippets.is_empty());
}
#[test]
fn stale_partial_results_are_ignored() {
    let mut s = State::new();
    s.search.global.sources[0].stream = Some(5);
    notify(
        &mut s,
        "thread/search/partial",
        &json!({"requestId":4,"data":[{"thread":{"id":"old"}}]}),
    );
    assert!(s.search.global.snippets.is_empty());
}
#[test]
fn context_shows_late_unicode_hits_and_keeps_highlight_ranges_valid() {
    let body = format!("{}\n通道 Rust 语言", "前文".repeat(200));
    let line = context(&body, "RUST");
    assert!(line.starts_with('…'));
    assert_eq!(&line[matches(&line, "rust", false)[0].clone()], "Rust");
}

#[test]
fn earlier_results_page_by_query_and_locate_repeated_case_sensitive_hits() {
    let (mut s, requests) = crate::test_support::connected();
    let mut tx = Tx::default();
    s.register(&json!({"id":"long"}));
    let id = s.sessions.threads["long"];
    s.sessions.active = id;
    s.sessions[id].history.loaded = true;
    s.sessions[id].history.cursor = Some("older".into());
    s.search.local.query = TextEdit::new("Ab");
    s.search.local.case = true;
    open(&mut s, &mut tx);
    let v = s.search.local.query_id;
    let hit =
        json!({"turnId":"t","itemId":"m","snippet":"😀Ab","snippetMatchRange":{"start":2,"end":4}});
    response(
        &mut s,
        Request::Occurrences(id, v - 1),
        &json!({"data":[hit]}),
    );
    assert!(s.search.local.earlier.hits.is_empty());
    response(
        &mut s,
        Request::Occurrences(id, v),
        &json!({"data":[hit],"nextCursor":"more"}),
    );
    let next = requests
        .try_iter()
        .find(|r| r["method"] == "thread/searchOccurrences")
        .unwrap();
    assert_eq!(next["params"]["cursor"], "more");
    let mut other = hit.clone();
    other["snippet"] = json!("😀ab");
    s.receive(json!({"id":next["id"],"result":{"data":[other,hit]}}))
        .unwrap();
    assert_eq!(s.search.local.earlier.hits.len(), 2);
    local::next(&mut s, true, &mut tx);
    poll(&mut s, &mut tx);
    let page = requests
        .try_iter()
        .find(|r| r["method"] == "thread/turns/list")
        .unwrap();
    s.receive(json!({"id":page["id"],"result":{"data":[{"id":"t","items":[{"type":"agentMessage","id":"m","text":"Ab ab Ab"}]}]}})).unwrap();
    poll(&mut s, &mut tx);
    assert_eq!(s.search.local.pos, 1);
    assert!(s.search.local.earlier.hits.is_empty());
}

#[test]
fn empty_filtered_page_requests_the_next_cursor() {
    let (mut s, requests) = crate::test_support::connected();
    s.search.global.path = TextEdit::new("other");
    s.global_search("test".into());
    let req = requests.try_recv().unwrap();
    s.receive(json!({"id":req["id"],"result":{"data":[{"thread":{"id":"first","cwd":"D:/Ciel"}}],"nextCursor":"next"}})).unwrap();
    assert_eq!(requests.try_recv().unwrap()["params"]["cursor"], "next");
}

#[test]
fn global_search_header_closes_and_strips_extended_windows_prefix() {
    let mut rt = crate::app().headless_runtime((1040., 720.), rune::Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    rt.update(|s, _| s.global_search("hello".into()));
    let stream = requests
        .try_iter()
        .find(|r| r["method"] == "thread/search/stream")
        .unwrap();
    rt.state
        .receive(json!({
            "id": stream["id"],
            "result": {
                "data": [{
                    "thread": {"id": "win", "name": "Windows Thread", "cwd": r"\\?\E:\Proj\Ciel"},
                    "snippet": "hello world"
                }]
            }
        }))
        .unwrap();
    rt.frame(0.05);
    assert!(rt.find("global-search-header").is_some());
    assert!(
        rt.elements()
            .iter()
            .all(|e| e.text.as_deref().is_none_or(|t| !t.starts_with(r"\\?\")))
    );
    rt.click("global-search-close");
    assert_eq!(rt.state.menu, None);
}
