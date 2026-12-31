use super::{
    Active, ChatId, Phase, Progress, RECENT_JOBS, Rpc, State, Worker, protocol, wake_queue,
};
use crate::rpc::list;
use serde_json::{Value, json};
use std::io;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Request {
    Start(ChatId),
    Turn(ChatId),
    Name(ChatId),
    Interrupt,
    Unsubscribe,
}

impl Request {
    pub(crate) fn method(self) -> &'static str {
        match self {
            Self::Start(_) => "thread/start",
            Self::Turn(_) => "turn/start",
            Self::Name(_) => "thread/name/set",
            Self::Interrupt => "turn/interrupt",
            Self::Unsubscribe => "thread/unsubscribe",
        }
    }
}

fn interrupt(s: &mut State, thread: &str, turn: &str) {
    s.request(
        Rpc::AutoTitle(Request::Interrupt),
        json!({"threadId":thread, "turnId":turn}),
    );
}

fn unsubscribe(s: &mut State, thread: &str) {
    s.request(
        Rpc::AutoTitle(Request::Unsubscribe),
        json!({"threadId":thread}),
    );
}

fn retire(s: &mut State, worker: Worker, cancel: bool) {
    if cancel && let Some(turn) = &worker.turn {
        interrupt(s, &worker.thread, turn);
    }
    unsubscribe(s, &worker.thread);
    if s.rpc.ready {
        let retired = &mut s.auto_title.retired;
        retired.push_front(worker);
        retired.truncate(RECENT_JOBS);
    }
}

pub(super) fn stop(s: &mut State) {
    let active = s.auto_title.active.take().unwrap();
    match active.phase {
        Phase::Starting { announced } => {
            if let Some(thread) = announced {
                retire(
                    s,
                    Worker {
                        owner: active.job.id,
                        thread,
                        turn: None,
                    },
                    false,
                );
            }
        }
        Phase::Generating { worker, .. } => retire(s, worker, true),
        Phase::Saving { manual, .. } => {
            if !s.sessions[active.job.id].meta.deleted && !s.nav.deleting(active.job.id) {
                for (req, params) in manual {
                    s.request(req, params);
                }
            }
        }
    }
    wake_queue(s);
}

pub(crate) fn failed(s: &mut State, req: Request, error: &Value) {
    let owner = match req {
        Request::Start(id) | Request::Turn(id) | Request::Name(id) => Some(id),
        Request::Interrupt | Request::Unsubscribe => None,
    };
    tracing::error!(
        chat = owner.map(|id| id.0),
        method = req.method(),
        code = error["code"].as_i64(),
        error = error["message"].as_str(),
        "自动标题请求失败"
    );
    if let Some(active) = &s.auto_title.active
        && active.request() == req
    {
        if let Request::Name(id) = req {
            s.auto_title.echoes.retain(|(chat, _)| *chat != id);
        }
        stop(s);
    }
}

pub(crate) fn response(s: &mut State, req: Request, result: &Value) {
    match req {
        Request::Start(id) => started(s, id, result),
        Request::Turn(id) => {
            let turn = result["turn"]["id"].as_str().filter(|key| !key.is_empty());
            if let Some(Active {
                job,
                phase:
                    Phase::Generating {
                        worker, progress, ..
                    },
                ..
            }) = &mut s.auto_title.active
                && job.id == id
            {
                let Some(turn) = turn else {
                    tracing::warn!(chat = id.0, "标题生成响应缺少轮次 ID");
                    return stop(s);
                };
                if worker
                    .turn
                    .as_deref()
                    .is_some_and(|observed| observed != turn)
                {
                    tracing::warn!(chat = id.0, "标题生成轮次与通知不匹配");
                    stop(s);
                } else if matches!(progress, Progress::CompletedBeforeReply) {
                    finished(s);
                } else {
                    worker.turn = Some(turn.to_owned());
                    *progress = Progress::Accepted;
                }
            } else if let Some(turn) = turn
                && let Some(worker) = s
                    .auto_title
                    .retired
                    .iter_mut()
                    .find(|w| w.owner == id && w.turn.is_none())
            {
                // Cancellation raced with the turn/start acknowledgement.
                worker.turn = Some(turn.to_owned());
                let thread = worker.thread.clone();
                interrupt(s, &thread, turn);
            }
        }
        Request::Name(id) => {
            if let Some(active) = &s.auto_title.active
                && active.job.id == id
                && let Phase::Saving { title, manual } = &active.phase
            {
                if result.is_object() && manual.is_empty() && active.job.valid(s) {
                    s.sessions[id].meta.name.clone_from(title);
                    s.nav.invalidate();
                    tracing::info!(chat = id.0, "自动标题已保存");
                } else {
                    tracing::warn!(
                        chat = id.0,
                        valid_response = result.is_object(),
                        manual = !manual.is_empty(),
                        "跳过自动标题本地更新"
                    );
                }
                if !result.is_object() {
                    s.auto_title.echoes.retain(|(chat, _)| *chat != id);
                }
                stop(s);
            }
        }
        Request::Interrupt | Request::Unsubscribe => (),
    }
}

fn started(s: &mut State, id: ChatId, result: &Value) {
    let thread = &result["thread"];
    let key = thread["id"]
        .as_str()
        .filter(|key| !key.is_empty() && !s.sessions.threads.contains_key(*key));
    let Some(active) = s
        .auto_title
        .active
        .as_ref()
        .filter(|a| a.job.id == id && matches!(a.phase, Phase::Starting { .. }))
    else {
        if let Some(key) = key
            && !s.auto_title.retired.iter().any(|w| w.thread == key)
        {
            unsubscribe(s, key);
        }
        return;
    };
    let Some(key) = key else {
        tracing::warn!(chat = id.0, "标题会话 ID 缺失或已占用");
        stop(s);
        return;
    };
    // Older servers can silently ignore experimental flags. Only disclose
    // the prompt once the host confirms the isolated, ephemeral policy.
    let isolated = result["isolatedDynamicTools"] == true;
    let ephemeral = thread["ephemeral"] == true;
    let model_matches = result["model"] == active.job.prefs.model.trim();
    let valid = active.job.valid(s);
    let authorized = isolated && ephemeral && model_matches && valid;
    let active = s.auto_title.active.as_mut().unwrap();
    if authorized && let Some(params) = protocol::turn(&mut active.job, key, &s.config) {
        tracing::info!(chat = id.0, "提交标题生成请求");
        active.phase = Phase::Generating {
            worker: Worker {
                owner: id,
                thread: key.to_owned(),
                turn: None,
            },
            title: None,
            progress: Progress::Pending,
        };
        s.request(Rpc::AutoTitle(Request::Turn(id)), params);
    } else {
        tracing::warn!(
            chat = id.0,
            isolated,
            ephemeral,
            model_matches,
            valid,
            "标题会话校验失败或缺少有效输入"
        );
        stop(s);
        if !s.auto_title.retired.iter().any(|w| w.thread == key) {
            unsubscribe(s, key);
        }
    }
}

fn finished(s: &mut State) {
    let mut active = s.auto_title.active.take().unwrap();
    let Phase::Generating { worker, title, .. } = active.phase else {
        unreachable!()
    };
    retire(s, worker, false);
    let id = active.job.id;
    let has_title = title.is_some();
    if let Some(title) = title
        && s.rpc.ready
        && active.job.valid(s)
    {
        tracing::debug!(chat = id.0, "提交自动标题保存请求");
        let params = json!({"threadId":active.job.thread, "name":title});
        s.auto_title.echoes.push_front((id, title.clone()));
        s.auto_title.echoes.truncate(RECENT_JOBS);
        active.phase = Phase::Saving {
            title,
            manual: vec![],
        };
        s.auto_title.active = Some(active);
        s.request(Rpc::AutoTitle(Request::Name(id)), params);
    } else {
        tracing::warn!(
            chat = id.0,
            has_title,
            connected = s.rpc.ready,
            "未取得有效标题或目标会话已改变"
        );
    }
    wake_queue(s);
}

// Route auxiliary events before normal dispatch can register a chat, show
// an approval, play a sound, index history or schedule another title.
pub(crate) fn event(
    s: &mut State,
    method: &str,
    event: &Value,
    thread: Option<&str>,
) -> io::Result<bool> {
    let p = &event["params"];
    let Some(thread) = thread.or_else(|| p["thread"]["id"].as_str()) else {
        return Ok(false);
    };
    let retired = s.auto_title.retired.iter().any(|w| w.thread == thread);
    let phase = s.auto_title.active.as_mut().map(|a| &mut a.phase);
    if method == "thread/started"
        && p["thread"]["ephemeral"] == true
        && p["thread"]["threadSource"] == protocol::SOURCE
    {
        if !retired && let Some(Phase::Starting { announced }) = phase {
            *announced = Some(thread.to_owned());
        }
        return Ok(true);
    }
    let running = match phase.as_deref() {
        Some(Phase::Generating { worker, .. }) => worker.thread == thread,
        Some(Phase::Starting { announced }) => announced.as_deref() == Some(thread),
        _ => false,
    };
    if !running && !retired {
        return Ok(false);
    }
    if let Some(call) = event.get("id") {
        s.rpc.server.as_mut().unwrap().send(json!({"id":call,"error":{"code":-32601,"message":"No tools available for title generation"}}))?;
        if running {
            tracing::warn!("标题会话请求了不可用的工具，终止生成");
            stop(s);
        }
    } else if running && matches!(phase, Some(Phase::Generating { .. })) {
        notify(s, method, p);
    }
    Ok(true)
}

fn notify(s: &mut State, method: &str, p: &Value) {
    let Phase::Generating {
        worker,
        title,
        progress,
    } = &mut s.auto_title.active.as_mut().unwrap().phase
    else {
        unreachable!()
    };
    let turn = p["turnId"].as_str().or_else(|| p["turn"]["id"].as_str());
    if let Some(turn) = turn {
        if worker
            .turn
            .as_deref()
            .is_some_and(|expected| expected != turn)
        {
            return;
        }
        if worker.turn.is_none() {
            worker.turn = Some(turn.to_owned());
        }
    }
    match method {
        "item/completed" if turn.is_some() && protocol::answer(&p["item"]) => {
            *title = protocol::title(&p["item"]);
        }
        "turn/completed" if turn.is_some() => {
            if p["turn"]["status"] != "completed" {
                tracing::warn!(
                    chat = worker.owner.0,
                    status = p["turn"]["status"].as_str(),
                    error = p["turn"]["error"]["message"].as_str(),
                    "标题生成轮次未成功完成"
                );
                *title = None;
                return finished(s);
            }
            if let Some(item) = list(&p["turn"]["items"]).rfind(|item| protocol::answer(item)) {
                *title = protocol::title(item);
            }
            if matches!(progress, Progress::Accepted) {
                finished(s);
            } else {
                *progress = Progress::CompletedBeforeReply;
            }
        }
        "thread/closed" | "thread/deleted" => {
            tracing::warn!(chat = worker.owner.0, method, "标题会话提前关闭");
            s.auto_title.active = None;
            wake_queue(s);
        }
        "error" => {
            let retrying = p["willRetry"] == true;
            tracing::warn!(
                chat = worker.owner.0,
                retrying,
                error = p["error"]["message"].as_str(),
                "标题模型返回错误"
            );
            if !retrying {
                stop(s);
            }
        }
        _ => (),
    }
}
