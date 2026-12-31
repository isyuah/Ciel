mod generation;
mod images;
mod protocol;
#[cfg(test)]
mod tests;

use crate::{ChatId, Menu, State, rpc::Request as Rpc};
use rune::Tx;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};

pub(crate) use generation::{Request, event, response};

const GENERATION_TIMEOUT: f64 = 60.;
const RECENT_JOBS: usize = 16;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Preferences {
    pub enabled: bool,
    pub model: String,
    pub effort: Option<String>,
    pub images: bool,
}

pub(crate) struct Modalities {
    pub text: bool,
    pub images: bool,
}

impl Modalities {
    pub(crate) fn for_model(model: &Value) -> Self {
        let modes = model["inputModalities"]
            .as_array()
            .filter(|m| !m.is_empty());
        Self {
            text: modes.is_none_or(|m| m.iter().any(|v| v == "text")),
            images: modes.is_some_and(|m| m.iter().any(|v| v == "image")),
        }
    }
}

#[derive(Default)]
pub(crate) struct Titles {
    first: HashMap<ChatId, FirstTurn>,
    queue: VecDeque<Job>,
    active: Option<Active>,
    // The server may still send notifications after unsubscribe or a name/set reply.
    retired: VecDeque<Worker>,
    echoes: VecDeque<(ChatId, String)>,
    recent_requests: VecDeque<u64>,
}

impl Titles {
    // Keep late replies routable for cleanup even after cancellation, but
    // bound pending RPCs if a server repeatedly drops individual responses.
    pub(crate) fn track_request(&mut self, serial: u64) -> Option<u64> {
        self.recent_requests.push_back(serial);
        if self.recent_requests.len() > RECENT_JOBS * 4 {
            return self.recent_requests.pop_front();
        }
        None
    }
}

struct FirstTurn {
    job: Job,
    accepted: Option<String>,
}

struct Job {
    id: ChatId,
    thread: String,
    prefs: Preferences,
    prompt: String,
    images: images::Images,
}

impl Job {
    fn valid(&self, s: &State) -> bool {
        let meta = &s.sessions[self.id].meta;
        self.prefs == s.prefs.auto_title
            && meta.thread.as_deref() == Some(&self.thread)
            && s.sessions.threads.get(&self.thread) == Some(&self.id)
            && !meta.deleted
            && !meta.archived
            && !meta.subagent
            && meta.name.trim().is_empty()
            && !s.nav.deleting(self.id)
            && !(s.sessions.active == self.id && s.menu == Some(Menu::Rename))
    }
}

struct Active {
    job: Job,
    deadline: f64,
    phase: Phase,
}

enum Phase {
    Starting {
        announced: Option<String>,
    },
    Generating {
        worker: Worker,
        title: Option<String>,
        progress: Progress,
    },
    Saving {
        title: String,
        manual: Vec<(Rpc, Value)>,
    },
}

enum Progress {
    Pending,
    Accepted,
    CompletedBeforeReply,
}

struct Worker {
    owner: ChatId,
    thread: String,
    turn: Option<String>,
}

// Only a user send through ChatRequest::Start reaches this point. Check the
// early thread/started slot before bind_thread folds it into the draft slot.
pub(crate) fn created(s: &mut State, id: ChatId, thread: &Value) {
    let prefs = &s.prefs.auto_title;
    let chat = &s.sessions[id];
    let key = thread["id"].as_str().unwrap();
    if !prefs.enabled
        || prefs.model.trim().is_empty()
        || chat.meta.thread.is_some()
        || chat.outbox.state.stopping()
        || thread["ephemeral"] == true
        || !thread["source"]["subAgent"].is_null()
        || !thread["parentThreadId"].is_null()
        || !thread["attachedToThreadId"].is_null()
        || !thread["forkedFromId"].is_null()
        || thread["name"]
            .as_str()
            .is_some_and(|name| !name.trim().is_empty())
        || thread["turns"]
            .as_array()
            .is_some_and(|turns| !turns.is_empty())
        || s.sessions.threads.get(key).is_some_and(|&other| {
            let meta = &s.sessions[other].meta;
            meta.deleted
                || meta.archived
                || meta.subagent
                || !meta.name.is_empty()
                || s.nav.deleting(other)
        })
    {
        return;
    }
    let draft = &chat.outbox.delivery.sending().unwrap().draft;
    let modes = Modalities::for_model(s.config.model(&prefs.model));
    let text = if modes.text {
        draft.text.text.trim()
    } else {
        ""
    };
    let images = if prefs.images && modes.images {
        images::Images::load(s.cache.as_deref().unwrap(), &draft.files)
    } else {
        images::Images::Ready(Vec::new())
    };
    if text.is_empty() && images.is_empty() {
        return;
    }
    let job = Job {
        id,
        thread: key.to_owned(),
        prefs: prefs.clone(),
        prompt: text.chars().take(1024).collect(),
        images,
    };
    s.auto_title.first.insert(
        id,
        FirstTurn {
            job,
            accepted: None,
        },
    );
}

pub(crate) fn accepted(s: &mut State, id: ChatId, turn: &str) {
    if let Some(first) = s.auto_title.first.get_mut(&id) {
        first.accepted.get_or_insert_with(|| turn.to_owned());
        // A fast turn may already have completed before turn/start replied.
        if s.sessions[id].turn_state.completed.as_deref() == Some(turn) {
            completed(s, id, turn, true);
        }
    }
}

pub(crate) fn send_failed(s: &mut State, id: ChatId) {
    s.auto_title.first.remove(&id);
}

pub(crate) fn completed(s: &mut State, id: ChatId, turn: &str, success: bool) {
    let first = &mut s.auto_title.first;
    if !success {
        first.remove(&id);
    } else if first.get(&id).and_then(|f| f.accepted.as_deref()) == Some(turn) {
        s.auto_title.queue.push_back(first.remove(&id).unwrap().job);
        wake_queue(s);
    }
}

// RPC events can arrive after the title poll for this frame.
fn wake_queue(s: &State) {
    if s.auto_title.active.is_none()
        && !s.auto_title.queue.is_empty()
        && let Some(wake) = &s.waker
    {
        wake();
    }
}

pub(crate) fn name_echo(s: &mut State, id: ChatId, name: &Value) -> bool {
    let echoes = &mut s.auto_title.echoes;
    if let Some(index) = echoes
        .iter()
        .position(|(chat, title)| *chat == id && name == title)
    {
        echoes.remove(index);
        return true;
    }
    cancel(s, id);
    false
}

pub(crate) fn cancel(s: &mut State, id: ChatId) {
    s.auto_title.first.remove(&id);
    s.auto_title.queue.retain(|job| job.id != id);
    if let Some(active) = &s.auto_title.active
        && active.job.id == id
        && !matches!(active.phase, Phase::Saving { .. })
    {
        generation::stop(s);
    }
}

// Both rename entry points use thread/name/set. Serialize a manual write
// behind an already submitted automatic write so the manual name wins.
pub(crate) fn manual(s: &mut State, req: Rpc, params: &Value) -> bool {
    let Some(&id) = params["threadId"]
        .as_str()
        .and_then(|key| s.sessions.threads.get(key))
    else {
        return false;
    };
    cancel(s, id);
    if let Some(active) = &mut s.auto_title.active
        && active.job.id == id
        && let Phase::Saving { manual, .. } = &mut active.phase
    {
        manual.push((req, params.clone()));
        return true;
    }
    false
}

pub(crate) fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    if !s.rpc.ready {
        return false;
    }
    let prefs = &s.prefs.auto_title;
    s.auto_title
        .first
        .retain(|_, first| first.job.prefs == *prefs);
    s.auto_title.queue.retain(|job| job.prefs == *prefs);
    if let Some(active) = &s.auto_title.active
        && (now >= active.deadline
            || (!matches!(active.phase, Phase::Saving { .. }) && !active.job.valid(s)))
    {
        generation::stop(s);
    }
    // Prepare images independently so a slow file never blocks other chats.
    for job in &mut s.auto_title.queue {
        job.images.poll(s.waker.as_ref(), now, tx);
    }
    // Keep only one auxiliary turn in flight across all chats.
    while s.rpc.ready && s.auto_title.active.is_none() {
        let Some(index) = s.auto_title.queue.iter().position(|job| job.images.ready()) else {
            break;
        };
        let job = s.auto_title.queue.remove(index).unwrap();
        if job.valid(s) && (!job.prompt.is_empty() || !job.images.is_empty()) {
            let params = protocol::start(&job, &s.config);
            let id = job.id;
            s.auto_title.active = Some(Active {
                job,
                deadline: now + GENERATION_TIMEOUT,
                phase: Phase::Starting { announced: None },
            });
            s.request(Rpc::AutoTitle(Request::Start(id)), params);
        }
    }
    if let Some(active) = &s.auto_title.active {
        tx.wake_at(active.deadline);
    }
    !s.rpc.ready
}
