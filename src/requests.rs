mod approval;
mod ask;
mod guardian;
mod history;
mod inline;
mod mcp;
mod panel;
mod preview;
#[cfg(test)]
mod tests;

use crate::ChatId;
use crate::{State, ui};
use rune::{Color, El, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::Instant,
};

pub use guardian::{Request, failed, notify, response};
pub use history::restore;
pub use inline::inline;
use panel::{button, choice, detail, input};
pub use panel::{key, view, visible};

#[derive(Default)]
pub struct Panel {
    sequence: u64,
    shown: Option<u64>,
    timed: HashSet<ChatId>,
    reviews: guardian::Reviews,
    replies: HashMap<(ChatId, String), inline::Reply>,
    journal: history::Journal,
}

pub struct Pending {
    pub id: Value,
    params: Value,
    kind: Kind,
    // Server ids can be reused on reconnect. Bind UI actions to this occurrence.
    token: u64,
    selected: bool,
    collapsed: bool,
}

enum Kind {
    Ask(ask::Ask),
    Mcp(mcp::Elicitation),
    Command(Vec<approval::Decision>),
    Files(Vec<approval::Decision>, preview::Preview),
    Permissions(approval::Grant),
}

impl Pending {
    pub fn is_question(&self) -> bool {
        matches!(self.kind, Kind::Ask(_) | Kind::Mcp(_))
    }
    pub fn turn(&self) -> Option<&str> {
        self.params["turnId"].as_str()
    }
    fn title(&self) -> &'static str {
        match &self.kind {
            Kind::Ask(a) if a.blocking => "等待回答",
            Kind::Ask(_) => "可选回答",
            Kind::Mcp(_) => "MCP 请求",
            Kind::Command(_) => match self.params["kind"].as_str() {
                Some("writeStdin") => "向终端输入",
                Some("humanCommand") => "命令 · 需人工确认",
                _ => "命令执行审批",
            },
            Kind::Files(..) => "文件修改审批",
            Kind::Permissions(_) => "权限扩展审批",
        }
    }
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

pub fn receive(s: &mut State, id: ChatId, call: &Value, method: &str, p: &Value) -> bool {
    let kind = match method {
        "item/tool/requestUserInput" => Kind::Ask(ask::Ask::new(p)),
        "mcpServer/elicitation/request" => Kind::Mcp(mcp::Elicitation::new(p)),
        "item/commandExecution/requestApproval" | "execCommandApproval" => {
            Kind::Command(approval::decisions(method, p))
        }
        "item/fileChange/requestApproval" | "applyPatchApproval" => {
            Kind::Files(approval::decisions(method, p), preview::Preview::new(p))
        }
        "item/permissions/requestApproval" => Kind::Permissions(Default::default()),
        _ => return false,
    };
    s.nav.activity_changed();
    let queue = &mut s.sessions[id].turn_state.approvals;
    if queue.iter().any(|entry| entry.id == *call) {
        return true;
    }
    if matches!(&kind, Kind::Ask(a) if a.deadline.is_some()) {
        s.requests.timed.insert(id);
    }
    s.requests.sequence += 1;
    queue.push_back(Pending {
        id: call.clone(),
        params: p.clone(),
        kind,
        token: s.requests.sequence,
        selected: false,
        collapsed: false,
    });
    true
}

fn index(queue: &VecDeque<Pending>) -> usize {
    queue.iter().position(|r| r.selected).unwrap_or(0)
}
pub fn composing(s: &State) -> bool {
    current(s).is_some_and(|e| matches!(&e.kind, Kind::Ask(ask) if ask.composing()))
}
fn current(s: &State) -> Option<&Pending> {
    let queue = &s.current().turn_state.approvals;
    queue.get(index(queue))
}
fn pending(s: &mut State, token: u64) -> Option<&mut Pending> {
    let queue = &mut s.sessions.current_mut().turn_state.approvals;
    let i = index(queue);
    queue.get_mut(i).filter(|p| p.token == token)
}

fn focus(s: &mut State, tx: &mut Tx) {
    s.requests.shown = current(s).map(|p| p.token);
    if let Some(Pending {
        kind: Kind::Ask(a),
        collapsed: false,
        ..
    }) = current(s)
    {
        a.focus(tx);
    } else {
        tx.focus("prompt", false);
    }
}

// Only remove the exact callback whose result was accepted by the writer.
fn send(s: &mut State, id: ChatId, token: u64, result: Value) -> Option<Pending> {
    s.nav.activity_changed();
    let queue = &mut s.sessions[id].turn_state.approvals;
    let i = queue.iter().position(|entry| entry.token == token)?;
    let server = s.rpc.server.as_mut()?;
    let mut message = json!({"id":queue[i].id});
    message["result"] = result;
    if let Err(e) = server.send(message) {
        s.disconnect(e);
        return None;
    }
    queue.remove(i)
}
fn finish(s: &mut State, token: u64, result: Value, tx: &mut Tx) {
    if pending(s, token).is_none() {
        return;
    }
    let answered = result["answers"].as_object().is_some_and(|m| !m.is_empty());
    if let Some(entry) = send(s, s.sessions.active, token, result) {
        if answered && let Kind::Ask(a) = &entry.kind {
            history::record(s, &entry.params, &a.transcript());
        }
        focus(s, tx);
    }
}

pub fn disconnect(s: &mut State) {
    s.requests.reviews = Default::default();
    s.requests.timed.clear();
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let now = Instant::now();
    let mut changed = false;
    let mut expired = vec![];
    let shown = current(s).map(|entry| entry.token);
    s.requests.timed.retain(|&id| {
        let mut active = false;
        for entry in &mut s.sessions[id].turn_state.approvals {
            if let Kind::Ask(a) = &mut entry.kind
                && let Some(deadline) = a.deadline
            {
                if deadline <= now {
                    expired.push((id, entry.token));
                    continue;
                }
                active = true;
                let remaining = deadline - now;
                let seconds = remaining.as_millis().div_ceil(1000);
                let visible = shown == Some(entry.token);
                changed |= visible && a.seconds != seconds;
                a.seconds = seconds;
                tx.wake_after(if visible {
                    remaining.min(std::time::Duration::from_secs(1))
                } else {
                    remaining
                });
            }
        }
        active
    });
    for (id, token) in expired {
        changed |= send(s, id, token, json!({"answers":{}})).is_some();
    }
    let shown = current(s).map(|p| p.token);
    if s.requests.shown != shown {
        if !s.settings
            && s.active_task().is_none()
            && s.menu.is_none()
            && s.viewer.is_none()
            && (tx.focus_within("interaction")
                || tx.focused().is_none()
                || (tx.focused() == Some("prompt") && s.current().input.draft.empty()))
        {
            focus(s, tx);
        } else {
            s.requests.shown = shown;
        }
        changed = true;
    }
    changed
}
