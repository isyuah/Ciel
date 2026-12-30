use crate::{State, codex::Server};
use serde_json::Value;
use std::sync::mpsc::Receiver;

pub fn attach_transport(state: &mut State) -> Receiver<Value> {
    let (server, requests) = Server::in_memory();
    state.rpc.server = Some(server);
    requests
}

pub fn connect(state: &mut State) -> Receiver<Value> {
    let requests = attach_transport(state);
    state.rpc.ready = true;
    requests
}

pub fn connected() -> (State, Receiver<Value>) {
    let mut state = State::new();
    let requests = connect(&mut state);
    (state, requests)
}
