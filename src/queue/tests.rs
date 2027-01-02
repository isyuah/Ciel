use super::*;

#[test]
fn undo_restores_original_chat_order_options_and_attachments() {
    let mut s = State::new();
    let mut tx = Tx::default();
    s.sessions[ChatId(0)].turn_state.id = Some("busy".into());
    for n in 1..=3 {
        let c = &mut s.sessions[ChatId(0)];
        c.input.draft.text.insert(&n.to_string());
        c.input.options.model = Some(format!("model-{n}"));
        c.input
            .draft
            .files
            .push(Attachment::Audio(format!("{n}.wav").into()));
        s.submit(crate::chat::SendMode::Queue, &mut tx);
    }
    s.remove_pending(2, &mut tx);
    s.sessions.push(Chat::default());
    s.sessions.active = ChatId(1);
    undo(&mut s);
    let q = &s.sessions[ChatId(0)].outbox.queue;
    assert_eq!(q.iter().map(|m| m.id).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(q[1].options.model.as_deref(), Some("model-2"));
    assert_eq!(q[1].draft.files[0].name(), "2.wav");
    s.sessions.active = ChatId(0);
    s.remove_pending(2, &mut tx);
    assert!(expire(&mut s, 6., &mut tx));
    undo(&mut s);
    assert_eq!(s.sessions[ChatId(0)].outbox.queue.len(), 2);
}

#[test]
fn clear_queue_is_undoable_and_restores_all_messages_in_order() {
    let mut s = State::new();
    let mut tx = Tx::default();
    s.sessions[ChatId(0)].turn_state.id = Some("busy".into());
    for n in 1..=3 {
        let c = &mut s.sessions[ChatId(0)];
        c.input.draft.text.insert(&format!("msg-{n}"));
        c.input.options.model = Some(format!("model-{n}"));
        c.input
            .draft
            .files
            .push(Attachment::Audio(format!("{n}.wav").into()));
        s.submit(SendMode::Queue, &mut tx);
    }
    s.sessions[ChatId(0)].promote(1);
    assert_eq!(
        s.sessions[ChatId(0)]
            .outbox
            .queue
            .iter()
            .map(|m| (m.id, m.mode == SendMode::Steer))
            .collect::<Vec<_>>(),
        vec![(2, true), (1, false), (3, false)]
    );

    s.clear_queue(&mut tx);
    assert!(s.sessions[ChatId(0)].outbox.queue.is_empty());
    assert_eq!(s.notices.removed.len(), 1);

    undo(&mut s);
    let q = &s.sessions[ChatId(0)].outbox.queue;
    assert_eq!(
        q.iter()
            .map(|m| (m.id, m.mode == SendMode::Steer))
            .collect::<Vec<_>>(),
        vec![(2, true), (1, false), (3, false)]
    );
    assert_eq!(q[0].options.model.as_deref(), Some("model-2"));
    assert_eq!(q[2].draft.files[0].name(), "3.wav");

    // Prior single removals stay on the undo stack underneath a subsequent clear.
    s.sessions[ChatId(0)].outbox.state.pause();
    s.remove_pending(3, &mut tx);
    s.clear_queue(&mut tx);
    assert_eq!(s.notices.removed.len(), 2);
    undo(&mut s);
    assert_eq!(
        s.sessions[ChatId(0)]
            .outbox
            .queue
            .iter()
            .map(|m| m.id)
            .collect::<Vec<_>>(),
        vec![2, 1]
    );
    undo(&mut s);
    assert_eq!(
        s.sessions[ChatId(0)]
            .outbox
            .queue
            .iter()
            .map(|m| m.id)
            .collect::<Vec<_>>(),
        vec![2, 1, 3]
    );
}

#[test]
fn paused_queue_displays_reason_for_failed_turn_and_manual_pause() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    let mut tx = Tx::default();
    let chat = ChatId(0);
    rt.state.sessions[chat].turn_state.id = Some("busy".into());
    rt.state.sessions[chat].input.draft.text.insert("queued");
    rt.state.submit(SendMode::Queue, &mut tx);
    rt.state.sessions[chat].turn_state.id = None;
    rt.state.sessions[chat].outbox.state.pause();

    rt.frame(0.);
    assert!(rt.find("queue-paused-badge").is_some());
    assert!(rt.find("queue-pause-reason").is_some());
    assert!(
        rt.elements()
            .into_iter()
            .filter_map(|e| e.text)
            .any(|t| t.contains("队列已暂停"))
    );

    rt.update(|s, _| {
        s.sessions[chat].turn_state.failed = true;
        s.sessions[chat].turn_state.issue = Some(crate::turn_error::Problem::new(
            &serde_json::json!({"message":"HTTP 503 Service Unavailable"}),
            false,
        ));
    });
    rt.frame(0.02);
    assert!(
        rt.elements()
            .into_iter()
            .filter_map(|e| e.text)
            .any(|t| t.contains("上一轮执行失败") && t.contains("503"))
    );
}
