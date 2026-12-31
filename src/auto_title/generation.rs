use super::{
    Active, ChatId, Phase, Progress, RECENT_JOBS, Rpc, State, Worker, protocol, wake_queue,
};
use crate::rpc::list;
use serde_json::{Value, json};
use std::io;

#[derive(Clone, Copy)]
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
                let Some(turn) = turn else { return stop(s) };
                if worker
                    .turn
                    .as_deref()
                    .is_some_and(|observed| observed != turn)
                {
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
        stop(s);
        return;
    };
    // Older servers can silently ignore experimental flags. Only disclose
    // the prompt once the host confirms the isolated, ephemeral policy.
    let authorized = result["isolatedDynamicTools"] == true
        && thread["ephemeral"] == true
        && result["model"] == active.job.prefs.model.trim()
        && active.job.valid(s);
    let active = s.auto_title.active.as_mut().unwrap();
    if authorized && let Some(params) = protocol::turn(&mut active.job, key, &s.config) {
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
    if let Some(title) = title
        && s.rpc.ready
        && active.job.valid(s)
    {
        let id = active.job.id;
        let params = json!({"threadId":active.job.thread, "name":title});
        s.auto_title.echoes.push_front((id, title.clone()));
        s.auto_title.echoes.truncate(RECENT_JOBS);
        active.phase = Phase::Saving {
            title,
            manual: vec![],
        };
        s.auto_title.active = Some(active);
        s.request(Rpc::AutoTitle(Request::Name(id)), params);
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
            s.auto_title.active = None;
            wake_queue(s);
        }
        "error" if p["willRetry"] != true => stop(s),
        _ => (),
    }
}
