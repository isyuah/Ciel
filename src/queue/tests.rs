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
