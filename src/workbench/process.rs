use super::*;
use crate::terminal::Size;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum Request {
    Spawn(u64),
    Write(u64),
    Resize(u64),
    Kill(u64),
    List(ChatId),
    Terminate(ChatId),
    Clean(ChatId),
}
impl Request {
    pub fn method(self) -> &'static str {
        match self {
            Self::Spawn(_) => "process/spawn",
            Self::Write(_) => "process/writeStdin",
            Self::Resize(_) => "process/resizePty",
            Self::Kill(_) => "process/kill",
            Self::List(_) => "thread/backgroundTerminals/list",
            Self::Terminate(_) => "thread/backgroundTerminals/terminate",
            Self::Clean(_) => "thread/backgroundTerminals/clean",
        }
    }
}
fn handle(id: u64) -> String {
    format!("ciel-{id}")
}

pub fn resize(s: &mut State, id: u64, size: Size) {
    let Some(term) = s.workbench.terminal(id) else {
        return;
    };
    if size != term.screen.size {
        term.screen.resize(size);
    } else if !matches!(term.status, Status::New) {
        return;
    }
    if let Some(local) = &term.local {
        local.resize(size);
        return;
    }
    if matches!(term.status, Status::Running) {
        send_resize(s, id, size);
        return;
    }
    if !matches!(term.status, Status::New) {
        return;
    }
    let env = match term.env() {
        Ok(env) => env,
        Err(error) => {
            term.finish(format!("Shell 初始化失败，{error}"));
            return;
        }
    };
    if s.prefs.workbench.local_pty {
        let wake = s
            .waker
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(|| {}));
        match crate::terminal::Local::start(term.profile, term.start_dir.clone(), env, size, wake) {
            Ok(local) => {
                term.status = Status::Running;
                if !term.pending.is_empty() {
                    local.write(std::mem::take(&mut term.pending));
                }
                term.local = Some(local);
            }
            Err(error) => term.finish(format!("启动失败，{error}")),
        }
    } else {
        term.status = Status::Starting;
        term.sent_size = size;
        let params = json!({
            "processHandle": handle(id),
            "command": term.profile.command(),
            "cwd": term.start_dir,
            "tty": true,
            "size": size,
            "timeoutMs": null,
            "outputBytesCap": null,
            "env": env
        });
        s.request(rpc::Request::Workbench(Request::Spawn(id)), params);
    }
}
fn send_resize(s: &mut State, id: u64, size: Size) {
    let term = s.workbench.terminal(id).unwrap();
    if term.resizing {
        return;
    }
    term.resizing = true;
    term.sent_size = size;
    s.request(
        rpc::Request::Workbench(Request::Resize(id)),
        json!({"processHandle":handle(id),"size":size}),
    );
}

// Keep writes ordered even when app-server dispatches RPCs concurrently.
pub fn write(s: &mut State, id: u64, text: String) {
    if text.is_empty() {
        return;
    }
    let Some(term) = s.workbench.terminal(id) else {
        return;
    };
    if let Some(local) = &term.local {
        local.write(text);
    } else if matches!(term.status, Status::New | Status::Starting) || term.writing {
        term.pending.push_str(&text);
    } else if matches!(term.status, Status::Running) {
        term.writing = true;
        s.request(
            rpc::Request::Workbench(Request::Write(id)),
            json!({"processHandle":handle(id),"deltaBase64":STANDARD.encode(text)}),
        );
    }
}

fn kill(s: &mut State, id: u64) {
    s.request(
        rpc::Request::Workbench(Request::Kill(id)),
        json!({"processHandle":handle(id)}),
    );
}

pub(super) fn retry_cleanup(s: &mut State, now: Instant, tx: &mut Tx) {
    let mut due = Vec::new();
    for (&id, term) in &mut s.workbench.terminals {
        if let Status::Reaping { retry_at, .. } = &mut term.status
            && let Some(at) = *retry_at
        {
            if at > now {
                tx.wake_after(at - now);
            } else {
                *retry_at = None;
                due.push(id);
            }
        }
    }
    for id in due {
        if !s.rpc.ready {
            break;
        }
        kill(s, id);
    }
}

pub(super) fn close(s: &mut State, chat: ChatId, id: u64) {
    let Some(term) = s.workbench.terminal(id) else {
        return;
    };
    if term.local.is_some() {
        s.workbench.terminals.remove(&id);
        return;
    }
    term.pending.clear();
    match term.status {
        Status::Starting => term.status = Status::Closing(chat),
        Status::Running => {
            term.status = Status::Closing(chat);
            kill(s, id);
        }
        _ => {
            s.workbench.terminals.remove(&id);
        }
    }
}

pub fn response(s: &mut State, req: Request, r: &Value) {
    match req {
        Request::List(chat) | Request::Terminate(chat) | Request::Clean(chat) => {
            activity::response(s, chat, req, r)
        }
        Request::Spawn(id) => {
            let Some(term) = s.workbench.terminal(id) else {
                return;
            };
            if matches!(term.status, Status::Closing(_)) {
                kill(s, id);
            } else if matches!(term.status, Status::Starting) {
                term.status = Status::Running;
                let text = std::mem::take(&mut term.pending);
                let size = term.screen.size;
                if term.sent_size != size {
                    send_resize(s, id, size);
                }
                write(s, id, text);
            }
        }
        Request::Write(id) => {
            if let Some(term) = s.workbench.terminal(id) {
                term.writing = false;
                let text = std::mem::take(&mut term.pending);
                write(s, id, text);
            }
        }
        Request::Resize(id) => {
            if let Some(term) = s.workbench.terminal(id) {
                term.resizing = false;
                let size = term.screen.size;
                if term.sent_size != size && matches!(term.status, Status::Running) {
                    send_resize(s, id, size);
                }
            }
        }
        Request::Kill(id) => {
            s.workbench.terminals.remove(&id);
            s.workbench.remove_terminal(id);
            s.notices.clear_error_from(req.method());
        }
    }
}

pub fn failed(s: &mut State, req: Request, error: &Value) {
    let message = error["message"].as_str().unwrap_or("请求失败");
    match req {
        Request::List(chat) | Request::Terminate(chat) | Request::Clean(chat) => {
            activity::failed(s, chat, message)
        }
        Request::Spawn(id) => {
            if let Some(term) = s.workbench.terminal(id) {
                if matches!(term.status, Status::Closing(_)) {
                    s.workbench.terminals.remove(&id);
                    s.workbench.remove_terminal(id);
                } else {
                    term.finish(format!("启动失败，{message}"));
                }
            }
        }
        Request::Resize(id) | Request::Write(id) => {
            if let Some(term) = s.workbench.terminal(id) {
                if matches!(req, Request::Resize(_)) {
                    term.resizing = false;
                } else {
                    term.writing = false;
                    term.pending.clear();
                }
                if matches!(term.status, Status::Running) {
                    s.notices.report_from(req.method(), message);
                }
            }
        }
        Request::Kill(id) => {
            let Some(term) = s.workbench.terminals.get_mut(&id) else {
                return;
            };
            if let Status::Reaping { retry_at, delay } = &mut term.status {
                *delay = (*delay * 2).min(Duration::from_secs(30));
                *retry_at = Some(Instant::now() + *delay);
                tracing::warn!(
                    terminal = id,
                    retry_secs = delay.as_secs(),
                    "重试关闭已删除会话的终端失败"
                );
                return;
            }
            let Status::Closing(chat) = term.status else {
                return;
            };
            if let Some(panel) = s.workbench.panels.get_mut(&chat) {
                term.status = Status::Running;
                panel.term.tabs.push(id);
                panel.term.selected.get_or_insert(id);
                panel.term.open = true;
                s.workbench.dirty.insert(chat, 0.);
                s.notices
                    .report_from(req.method(), format!("终端 {id} 关闭失败，{message}"));
            } else {
                let delay = Duration::from_secs(1);
                term.status = Status::Reaping {
                    retry_at: Some(Instant::now() + delay),
                    delay,
                };
                s.notices.report_from(
                    req.method(),
                    format!("终端 {id} 关闭失败，将自动重试，{message}"),
                );
            }
        }
    }
}

pub fn notify(s: &mut State, method: &str, p: &Value) -> bool {
    let Some(id) = p["processHandle"]
        .as_str()
        .and_then(|h| h.strip_prefix("ciel-"))
        .and_then(|n| n.parse().ok())
    else {
        return false;
    };
    let Some(term) = s.workbench.terminal(id) else {
        return false;
    };
    if term.local.is_some() {
        return false;
    }
    if matches!(term.status, Status::Closing(_) | Status::Reaping { .. }) {
        if method == "process/exited" {
            let retrying = matches!(term.status, Status::Reaping { .. });
            s.workbench.terminals.remove(&id);
            if retrying {
                s.notices.clear_error_from(Request::Kill(id).method());
                return true;
            }
        }
        return false;
    }
    match method {
        "process/outputDelta" => {
            let Some(data) = p["deltaBase64"]
                .as_str()
                .and_then(|data| STANDARD.decode(data).ok())
            else {
                s.notices.report("无法解码终端输出".to_owned());
                return true;
            };
            let reply = term.screen.feed(&data);
            write(s, id, reply);
        }
        "process/exited" => {
            term.finish(format!("已退出，退出码 {}", p["exitCode"]));
            return s.workbench.open(s.sessions.active) && !s.settings;
        }
        _ => return false,
    }
    s.workbench.active(s.sessions.active) == Some(id) && !s.settings
}

// Drain only during teardown. The normal RPC pump has stopped at this point.
pub fn shutdown_terminals(s: &mut State) {
    let Some(server) = s.rpc.server.as_mut() else {
        return;
    };
    let mut pending = std::collections::HashSet::new();
    for (&id, term) in &s.workbench.terminals {
        if term.local.is_none()
            && matches!(
                term.status,
                Status::Running | Status::Starting | Status::Closing(_) | Status::Reaping { .. }
            )
        {
            let token = handle(id);
            if server
                .send(json!({"id":token,"method":"process/kill","params":{"processHandle":token}}))
                .is_err()
            {
                return;
            }
            pending.insert(token);
        }
    }
    let deadline = Instant::now() + Duration::from_secs(1);
    while !pending.is_empty() && Instant::now() < deadline {
        let Ok(Ok(event)) = server
            .events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        else {
            break;
        };
        if let Some(token) = event["id"].as_str() {
            pending.remove(token);
        }
    }
}
