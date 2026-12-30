mod connection;
mod dispatch;
mod health;
mod request;
#[cfg(test)]
mod tests;

use crate::{State, codex::Server};
use rune::Tx;
use serde_json::{Value, json};
use std::time::{Duration, SystemTime};
use std::{collections::HashMap, io, path::PathBuf, sync::mpsc::TryRecvError};

use crate::chat::Request as ChatRequest;
pub use request::Request;
pub(crate) struct UsageProbe {
    pub(crate) chat: usize,
    pub(crate) thread: String,
    pub(crate) job: rune::Latest<Option<crate::chat::TokenUsage>>,
}
#[derive(Default)]
pub struct Connection {
    pub server: Option<Server>,
    pub ready: bool,
    pub diagnostics: crate::codex::Logs,
    pub serial: u64,
    pub version: String,
    pub focus_prompt: bool,
    restore_done: bool,
    next_check: Option<SystemTime>,
    probe: Option<SystemTime>,
    handshake: Option<SystemTime>,
    pub open: Option<(usize, String)>,
    pub open_restoring: bool,
    pub restoring_select: bool,
    pub(crate) reading: HashMap<String, usize>,
    pending: HashMap<u64, Request>,
    pub threads: HashMap<String, usize>,
    pub cursor: Option<String>,
    pub loading: bool,
    pub select_branch: Option<(usize, usize)>,
    pub(crate) usage_probe: Option<UsageProbe>,
}
impl Connection {
    pub fn logs(&self) -> String {
        self.diagnostics.text()
    }
}
impl State {
    pub fn fetching_history(&self, id: usize) -> bool {
        self.rpc.pending.values().any(|req| {
            matches!(req, Request::Chat(ChatRequest::Turns(chat, generation))
            if *chat == id && *generation == self.chats[id].history.generation())
        })
    }
    pub fn poll_server(&mut self, tx: &mut Tx) -> bool {
        let mut selected = false;
        selected |= self.poll_usage();
        if let Some((source, thread)) = &self.rpc.open
            && let Some(&id) = self.rpc.threads.get(thread)
        {
            let restoring = std::mem::take(&mut self.rpc.open_restoring);
            if self.active == *source && !self.chats[id].meta.deleted {
                self.rpc.restoring_select = restoring;
                self.select(id, tx);
                self.rpc.restoring_select = false;
                selected = true;
            }
            self.rpc.open = None;
        }
        if self.rpc.focus_prompt {
            self.rpc.focus_prompt = false;
            tx.focus("prompt", false);
            selected = true;
        }
        let start = std::time::Instant::now();
        for n in 0..128 {
            if n != 0 && start.elapsed() >= Duration::from_millis(3) {
                break;
            }
            let Some(server) = self.rpc.server.as_ref() else {
                self.ensure_usage();
                return selected;
            };
            let event = match server.events.try_recv() {
                Ok(v) => v,
                Err(TryRecvError::Empty) => {
                    self.ensure_usage();
                    return self.health(SystemTime::now(), tx) || selected;
                }
                Err(TryRecvError::Disconnected) => Err(io::Error::other("本地进程已退出")),
            };
            if let Err(e) = event.and_then(|v| self.receive(v).map(|changed| selected |= changed)) {
                self.disconnect(e);
                return true;
            }
            if self.rpc.focus_prompt || self.rpc.open.is_some() {
                tx.request_poll();
            }
            if let Some((source, branch)) = self.rpc.select_branch.take()
                && self.active == source
                && !self.settings
                && self.viewer.is_none()
            {
                self.select(branch, tx);
                selected = true;
            }
        }
        self.ensure_usage();
        tx.request_poll();
        selected
    }
}

pub(crate) fn string(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}
pub(crate) fn list(v: &Value) -> impl DoubleEndedIterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
