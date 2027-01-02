mod connection;
mod dispatch;
mod health;
mod request;
#[cfg(test)]
mod tests;

use crate::ChatId;
use crate::{State, codex::Server};
use rune::Tx;
use serde_json::{Value, json};
use std::time::{Duration, Instant, SystemTime};
use std::{collections::HashMap, io, path::PathBuf, sync::mpsc::TryRecvError};

use crate::chat::Request as ChatRequest;
pub use request::Request;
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
    pending: HashMap<u64, (Request, Instant)>,
}
impl Connection {
    pub fn logs(&self) -> String {
        self.diagnostics.text()
    }
}
impl State {
    pub(crate) fn directory_request_pending(&self, id: ChatId) -> bool {
        use crate::sidebar::Request as Sidebar;
        self.rpc.pending.values().any(|(req,_)|matches!(req,Request::Sidebar(Sidebar::Assign(chat)|Sidebar::Lifecycle(chat,_)) if *chat==id))
    }
    pub fn fetching_history(&self, id: ChatId) -> bool {
        self.rpc.pending.values().any(|(req, _)| {
            matches!(req, Request::Chat(ChatRequest::Turns(chat, generation))
            if *chat == id && *generation == self.sessions[id].history.generation())
        })
    }
    pub fn poll_server(&mut self, tx: &mut Tx) -> bool {
        let mut selected = false;
        selected |= self.poll_usage();
        if let Some((source, thread)) = &self.sessions.open
            && let Some(&id) = self.sessions.threads.get(thread)
        {
            let restoring = std::mem::take(&mut self.sessions.open_restoring);
            if self.sessions.active == *source && !self.sessions[id].meta.deleted {
                self.sessions.restoring_select = restoring;
                self.select(id, tx);
                self.sessions.restoring_select = false;
                selected = true;
            }
            self.sessions.open = None;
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
            if self.rpc.focus_prompt || self.sessions.open.is_some() {
                tx.request_poll();
            }
            if let Some((source, branch)) = self.sessions.select_branch.take()
                && self.sessions.active == source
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

pub(crate) fn thread_page<'a>(
    response: &'a Value,
    cursor: Option<&str>,
) -> Result<(&'a [Value], Option<String>), &'static str> {
    let data = response["data"].as_array().ok_or("无法读取会话列表")?;
    if data.iter().any(|thread| !thread["id"].is_string()) {
        return Err("会话缺少 ID");
    }
    let next = match &response["nextCursor"] {
        Value::Null => None,
        Value::String(next) if Some(next.as_str()) == cursor => return Err("会话列表分页游标重复"),
        Value::String(next) if !next.is_empty() => Some(next.clone()),
        _ => return Err("会话列表分页游标无效"),
    };
    Ok((data, next))
}
