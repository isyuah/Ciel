mod connection;
mod delivery;
mod history;
mod plan;
mod streaming;

use super::*;
use crate::ChatId;
use crate::attachments::Attachment;
use crate::chat::SendMode;
use crate::items::Item;
use std::sync::mpsc::Receiver;

fn connected() -> (State, Receiver<Value>) {
    let (mut state, requests) = crate::test_support::connected();
    state.sessions.threads.insert("thread".into(), ChatId(0));
    state.sessions[ChatId(0)].meta.thread = Some("thread".into());
    state.sessions[ChatId(0)].session.subscription = crate::chat::Subscription::Subscribed;
    state.sessions[ChatId(0)].session.generative = Some(state.prefs.generative);
    state.config.models = vec![
        json!({"model":"voice","inputModalities":["audio","text"]}),
        json!({"model":"simple","inputModalities":["text"]}),
    ];
    (state, requests)
}

fn send(state: &mut State, msg: &str, mode: SendMode) {
    state.sessions[ChatId(0)].input.draft.text.insert(msg);
    state.submit(mode, &mut Tx::default());
}

fn accept(state: &mut State, request: &Value, turn: &str) {
    state
        .receive(json!({"id":request["id"],"result":{"turn":{"id":turn}}}))
        .unwrap();
}
fn complete(state: &mut State, turn: &str) {
    state.receive(json!({"method":"turn/completed","params":{"threadId":"thread","turn":{"id":turn,"status":"completed"}}})).unwrap();
}
