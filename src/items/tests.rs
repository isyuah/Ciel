use super::*;

#[test]
fn nested_headers_stop_before_the_answer() {
    use serde_json::json;
    let mut h = History::default();
    for (i, t) in [
        "userMessage",
        "reasoning",
        "commandExecution",
        "agentMessage",
    ]
    .iter()
    .enumerate()
    {
        h.snapshot(Item::parse("turn", &json!({"id":i.to_string(),"type":t}), true).unwrap());
    }
    h.items[1].group_open = true;
    h.items[1].expanded = true;
    h.layout();
    assert_eq!(h.headers, [(1, 0), (2, 1), (3, 2), (4, 1), (5, 0)]);
    assert_eq!(h.rows[6], Row::Message(3));
    h.delta("turn", "3", "hello");
    h.snapshot(
        Item::parse(
            "turn",
            &json!({"id":"3","type":"agentMessage","text":"hello!"}),
            false,
        )
        .unwrap(),
    );
    assert_eq!(h.items[3].body, "hello!");
}

#[test]
fn user_message_keeps_markdown_and_separates_manifest_attachments() {
    use serde_json::json;

    let item = Item::parse(
        "turn",
        &json!({
            "id": "user",
            "type": "userMessage",
            "content": [{"type": "text", "text": "\r\n# Files mentioned by the user:\r\n\r\n## first.png: E:\\Temp\\first.png\r\nImage attachment: true\r\n\r\n## second.png:\r\nE:\\Temp\\second.png\r\nImage attachment: true\r\n\r\n## My request:\r\n\r\n    保留这个缩进\r\n正文"}]
        }),
        false,
    )
    .unwrap();

    assert_eq!(item.body, "    保留这个缩进\n正文");
    assert_eq!(
        item.user_parts,
        vec![
            UserPart::Image("E:\\Temp\\first.png".into()),
            UserPart::Image("E:\\Temp\\second.png".into()),
        ]
    );
}

#[test]
fn manifest_removal_keeps_inline_reference_ranges_relative_to_the_message() {
    let text = "请看@D:/项目/说明.md";
    let input = serde_json::json!({"type":"userMessage", "id":"u", "content":[
        {"type":"text", "text":"# Files pasted by the user:\r\n## 图.png: D:/图.png\r\n## My request:\r\n"},
        {"type":"text", "text":text, "text_elements":[{
            "placeholder":"@说明.md", "byteRange":{"start":"请看".len(),"end":text.len()}
        }]},
        {"type":"mention", "path":"D:/项目/说明.md", "name":"说明.md"}
    ]});
    let item = Item::parse("turn", &input, false).unwrap();
    assert_eq!(item.user_parts, [UserPart::Image("D:/图.png".into())]);
    assert_eq!(item.body, "请看@说明.md");
    assert_eq!(&item.body[item.references[0].0.clone()], "@说明.md");
}

#[test]
fn user_message_accepts_structured_image_and_audio_urls() {
    use serde_json::json;

    let item = Item::parse(
        "turn",
        &json!({
            "id": "user",
            "type": "userMessage",
            "content": [
                {"type": "text", "text": "普通 Markdown"},
                {"type": "image", "image_url": {"url": "data:image/png;base64,aGVsbG8="}},
                {"type": "audio", "audio_url": {"url": "C:/Temp/voice.wav"}}
            ]
        }),
        false,
    )
    .unwrap();

    assert_eq!(item.body, "普通 Markdown");
    assert!(
        matches!(item.user_parts[0], UserPart::ImageData(ref bytes) if bytes.as_ref() == b"hello")
    );
    assert_eq!(
        item.user_parts[1],
        UserPart::Audio("C:/Temp/voice.wav".into())
    );
}

#[test]
fn embedded_image_replaces_its_manifest_entry() {
    let item = Item::parse("turn",&serde_json::json!({"type":"userMessage","id":"u","content":[
        {"type":"image","url":"data:image/png;base64,aGVsbG8="},
        {"type":"text","text":"# Files mentioned by the user:\n## pic.png: E:/Temp/pic.png\nImage attachment: true\n## My request:\n这张图"}
    ]}),false).unwrap();
    assert_eq!(item.body, "这张图");
    assert!(matches!(
        item.user_parts.as_slice(),
        [UserPart::ImageData(_)]
    ));
}
#[test]
fn reasoning_titles_survive_empty_sections_and_sparse_completion() {
    use serde_json::json;
    let mut h = History::default();
    let data = json!({"id":"r","type":"reasoning"});
    h.snapshot(Item::parse("t", &data, true).unwrap());
    assert_eq!(h.items[0].activity_text(), "正在思考…");
    h.event(
        "item/reasoning/textDelta",
        &json!({"turnId":"t","itemId":"r","contentIndex":0,"delta":"# 检查请求\n原始内容"}),
        false,
    );
    assert_eq!(h.items[0].activity_text(), "原始内容");
    assert_eq!(
        h.items[0].reasoning_sections().collect::<Vec<_>>(),
        ["# 检查请求\n原始内容"]
    );
    h.progress(
        "t",
        "r",
        &json!({"summaryIndex":0,"delta":"**分析请求**\n\n第一段正文"}),
    );
    h.progress("t", "r", &json!({"summaryIndex":1}));
    assert_eq!(h.items[0].activity_text(), "原始内容");
    h.progress("t", "r", &json!({"summaryIndex":1,"delta":"**"}));
    assert_eq!(h.items[0].activity_text(), "原始内容");
    h.progress(
        "t",
        "r",
        &json!({"summaryIndex":1,"delta":"验证结果**\n第二段正文"}),
    );
    h.snapshot(Item::parse("t", &data, false).unwrap());
    assert_eq!(h.items[0].activity_text(), "第二段正文");
    assert_eq!(
        h.items[0]
            .reasoning_sections()
            .map(str::trim)
            .collect::<Vec<_>>(),
        [
            "**分析请求**\n\n第一段正文\n\n**验证结果**\n第二段正文",
            "# 检查请求\n原始内容"
        ]
    );

    let title_only = Item::parse(
        "t",
        &json!({"id":"r","type":"reasoning","summary":["**检查**"],"content":["**检查**"]}),
        false,
    )
    .unwrap();
    assert_eq!(title_only.reasoning_sections().count(), 0);
    let inline = Item::parse(
        "t",
        &json!({"id":"r","type":"reasoning","summary":["**检查** 同行正文"]}),
        false,
    )
    .unwrap();
    assert_eq!(
        inline.reasoning_sections().next(),
        Some("**检查** 同行正文")
    );
}

#[test]
fn starts_of_replies_and_plans_fold_only_automatic_work() {
    use serde_json::json;
    for kind in ["agentMessage", "plan", "imageView"] {
        for manual in [false, true] {
            let mut h = History::default();
            let work = json!({"turnId":"t","item":{"id":"work","type":"commandExecution"}});
            h.snapshot(Item::parse("t", &work["item"], true).unwrap());
            h.event("item/started", &work, true);
            if manual {
                h.expand(0);
            }
            h.snapshot(Item::parse("t", &work["item"], false).unwrap());
            h.event("item/completed", &work, true);
            assert!(h.items[0].expanded && h.items[0].group_open);
            let next = json!({"turnId":"t","item":{"id":"next","type":kind,"path":"a.png"}});
            h.snapshot(Item::parse("t", &next["item"], true).unwrap());
            h.event("item/started", &next, true);
            assert_eq!(h.items[0].group_open, manual);
            assert_eq!(h.items[0].expanded, manual);
        }
    }
}

#[test]
fn follow_tracks_new_work_without_overwriting_manual_choices() {
    use serde_json::json;
    let mut h = History::default();
    let start = |h: &mut History, id: &str, kind: &str| {
        let item = json!({"id":id,"type":kind});
        h.snapshot(Item::parse("t", &item, true).unwrap());
        h.event("item/started", &json!({"turnId":"t","item":item}), true);
    };
    start(&mut h, "a", "commandExecution");
    assert!(h.items[0].expanded && h.items[0].group_open);
    start(&mut h, "b", "commandExecution");
    assert!(!h.items[0].expanded && h.items[1].expanded);
    h.toggle_work(0, false);
    h.toggle_work(0, true);
    start(&mut h, "c", "commandExecution");
    assert!(h.items[0].expanded && !h.items[0].group_open && !h.items[1].expanded);
    start(&mut h, "d", "agentMessage");
    start(&mut h, "e", "commandExecution");
    assert!(h.items[4].group_open && h.items[4].expanded);
    h.toggle_work(4, false);
    h.toggle_work(4, false);
    h.toggle_work(4, true);
    h.toggle_work(4, true);
    h.finish_turn("t");
    assert!(h.items[4].group_open && h.items[4].expanded);
    let rows = h.rows.clone();
    let headers = h.headers.clone();
    h.layout();
    assert_eq!(h.rows, rows);
    assert_eq!(h.headers, headers);
}
#[test]
fn patch_title_survives_sparse_completion() {
    use serde_json::json;
    let mut h = History::default();
    let p = json!({"id":"f","type":"fileChange"});
    h.snapshot(Item::parse("t", &p, true).unwrap());
    assert_eq!(h.items[0].title, "正在修改文件…");
    let add = json!({"path":"src/app.rs","kind":{"type":"add"},"diff":"x\ny\n"});
    h.patch_updated("t", "f", &json!([add]));
    assert_eq!(h.items[0].title, "新建 app.rs +2 −0");
    h.patch_updated(
        "t",
        "f",
        &json!([add,{"path":"a","kind":{"type":"delete"},"diff":"z"}]),
    );
    h.snapshot(Item::parse("t", &p, false).unwrap());
    assert_eq!(h.items[0].activity_text(), "修改 app.rs 等 2 个文件 +2 −1");
}

#[test]
fn thought_line_streams_then_samples_the_latest_visible_line() {
    use serde_json::json;
    let mut h = History::default();
    h.snapshot(Item::parse("t", &json!({"id":"r","type":"reasoning"}), true).unwrap());
    for (text, title) in [
        ("正在", "正在"),
        ("检查", "正在检查"),
        ("\n下一行\n**验证**\n**未完成", "正在检查"),
    ] {
        h.progress("t", "r", &json!({"summaryIndex":0,"delta":text}));
        assert_eq!(h.items[0].activity_text(), title);
    }
    let now = std::time::Instant::now();
    let mut tx = rune::Tx::default();
    assert!(!h.poll_thoughts("t", now, &mut tx));
    assert!(h.poll_thoughts("t", now + std::time::Duration::from_millis(3500), &mut tx));
    assert_eq!(h.items[0].activity_text(), "验证");
    h.progress("t", "r", &json!({"summaryIndex":0,"delta":"**"}));
    h.finish_turn("t");
    assert_eq!(h.items[0].activity_text(), "未完成");
}
