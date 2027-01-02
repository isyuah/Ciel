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

pub(crate) use generation::{Request, event, failed, response};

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
    pub(crate) fn in_progress(&self, id: ChatId) -> bool {
        self.first.contains_key(&id)
            || self.queue.iter().any(|job| job.id == id)
            || self
                .active
                .as_ref()
                .is_some_and(|active| active.job.id == id)
    }

    pub(crate) fn disconnect(&mut self) {
        if self.active.is_some() || !self.first.is_empty() || !self.queue.is_empty() {
            tracing::warn!(
                waiting = self.first.len(),
                queued = self.queue.len(),
                stage = self.active.as_ref().map(|active| active.request().method()),
                "Codex 连接断开，已取消标题任务"
            );
        }
        *self = Self::default();
    }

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

enum Destination {
    Thread(String),
    Commit(u64),
}

struct Job {
    id: ChatId,
    destination: Destination,
    prefs: Preferences,
    prompt: String,
    images: images::Images,
}

impl Job {
    fn valid(&self, s: &State) -> bool {
        let thread = match &self.destination {
            Destination::Commit(token) => return crate::git::generating(s, *token),
            Destination::Thread(thread) => thread,
        };
        let meta = &s.sessions[self.id].meta;
        self.prefs == s.prefs.auto_title
            && meta.thread.as_deref() == Some(thread.as_str())
            && s.sessions.threads.get(thread) == Some(&self.id)
            && !meta.deleted
            && !meta.archived
            && !meta.subagent
            && meta.name.trim().is_empty()
            && !s.nav.deleting(self.id)
            && !(s.sessions.active == self.id && s.menu == Some(Menu::Rename))
    }
}

struct Active {
    token: u64,
    job: Job,
    deadline: f64,
    phase: Phase,
}

impl Active {
    fn request(&self) -> Request {
        match self.phase {
            Phase::Starting { .. } => Request::Start(self.token),
            Phase::Generating { .. } => Request::Turn(self.token),
            Phase::Saving { .. } => Request::Name(self.job.id),
        }
    }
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
    token: u64,
    thread: String,
    turn: Option<String>,
}

// Only a user send through ChatRequest::Start reaches this point. Check the
// early thread/started slot before bind_thread folds it into the draft slot.
pub(crate) fn created(s: &mut State, id: ChatId, thread: &Value) {
    let prefs = &s.prefs.auto_title;
    let chat = &s.sessions[id];
    let key = thread["id"].as_str().unwrap();
    if !prefs.enabled || prefs.model.trim().is_empty() {
        tracing::debug!(
            chat = id.0,
            enabled = prefs.enabled,
            model_selected = !prefs.model.trim().is_empty(),
            "自动标题未启用或未选择模型"
        );
        return;
    }
    let linked = !thread["source"]["subAgent"].is_null()
        || !thread["parentThreadId"].is_null()
        || !thread["attachedToThreadId"].is_null()
        || !thread["forkedFromId"].is_null();
    let named = thread["name"]
        .as_str()
        .is_some_and(|name| !name.trim().is_empty());
    let has_turns = thread["turns"]
        .as_array()
        .is_some_and(|turns| !turns.is_empty());
    let ineligible_slot = s.sessions.threads.get(key).is_some_and(|&other| {
        let meta = &s.sessions[other].meta;
        meta.deleted
            || meta.archived
            || meta.subagent
            || !meta.name.is_empty()
            || s.nav.deleting(other)
    });
    let bound = chat.meta.thread.is_some();
    let stopping = chat.outbox.state.stopping();
    let ephemeral = thread["ephemeral"] == true;
    if bound || stopping || ephemeral || linked || named || has_turns || ineligible_slot {
        tracing::debug!(
            chat = id.0,
            bound,
            stopping,
            ephemeral,
            linked,
            named,
            has_turns,
            ineligible_slot,
            "会话不符合首次自动命名条件"
        );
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
        tracing::warn!(chat = id.0, model = %prefs.model, "标题模型没有可用的文字或图片输入");
        return;
    }
    tracing::info!(
        chat = id.0,
        model = %prefs.model,
        effort = prefs.effort.as_deref(),
        images = !images.is_empty(),
        "已登记标题任务，等待首轮完成"
    );
    let job = Job {
        id,
        destination: Destination::Thread(key.to_owned()),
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
    if s.auto_title.first.remove(&id).is_some() {
        tracing::warn!(chat = id.0, "首轮发送失败，取消标题任务");
    }
}

pub(crate) fn completed(s: &mut State, id: ChatId, turn: &str, success: bool) {
    let first = &mut s.auto_title.first;
    if !success {
        if first.remove(&id).is_some() {
            tracing::info!(chat = id.0, "首轮未成功完成，取消标题任务");
        }
    } else if first.get(&id).and_then(|f| f.accepted.as_deref()) == Some(turn) {
        tracing::debug!(chat = id.0, "首轮完成，标题任务入队");
        s.auto_title.queue.push_back(first.remove(&id).unwrap().job);
        wake_queue(s);
    } else if first.contains_key(&id) {
        tracing::debug!(chat = id.0, "正在等待首轮发送确认或对应轮次完成");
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
    cancel(s, id, "thread/name/updated");
    false
}

pub(crate) fn cancel(s: &mut State, id: ChatId, reason: &str) {
    let waiting = s.auto_title.first.remove(&id).is_some();
    let queued = s.auto_title.queue.len();
    s.auto_title
        .queue
        .retain(|job| job.id != id || matches!(job.destination, Destination::Commit(_)));
    if waiting || s.auto_title.queue.len() != queued {
        tracing::info!(chat = id.0, reason, "取消待处理的标题任务");
    }
    if let Some(active) = &s.auto_title.active
        && active.job.id == id
        && matches!(active.job.destination, Destination::Thread(_))
        && !matches!(active.phase, Phase::Saving { .. })
    {
        tracing::info!(
            chat = id.0,
            stage = active.request().method(),
            reason,
            "取消正在执行的标题任务"
        );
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
    cancel(s, id, "手动保存标题");
    if let Some(active) = &mut s.auto_title.active
        && active.job.id == id
        && let Phase::Saving { manual, .. } = &mut active.phase
    {
        manual.push((req, params.clone()));
        return true;
    }
    false
}

pub(crate) fn commit_message(s: &mut State, token: u64, model: String, prompt: String) {
    s.auto_title.queue.push_front(Job {
        id: s.sessions.active,
        destination: Destination::Commit(token),
        prefs: Preferences {
            model,
            ..Preferences::default()
        },
        prompt,
        images: images::Images::Ready(Vec::new()),
    });
    wake_queue(s);
}

pub(crate) fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    if !s.rpc.ready {
        return false;
    }
    let pending = s
        .auto_title
        .active
        .as_ref()
        .is_some_and(|a| matches!(a.job.destination, Destination::Commit(_)));
    let prefs = &s.prefs.auto_title;
    let unchanged = |job: &Job| {
        if matches!(job.destination, Destination::Commit(_)) || job.prefs == *prefs {
            return true;
        }
        tracing::info!(chat = job.id.0, "自动标题设置已更改，取消原任务");
        false
    };
    s.auto_title.first.retain(|_, first| unchanged(&first.job));
    s.auto_title.queue.retain(unchanged);
    if let Some(active) = &s.auto_title.active
        && (now >= active.deadline
            || (!matches!(active.phase, Phase::Saving { .. }) && !active.job.valid(s)))
    {
        tracing::warn!(
            chat = active.job.id.0,
            stage = active.request().method(),
            timeout = now >= active.deadline,
            "标题任务超时或会话状态已改变"
        );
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
            tracing::info!(chat = job.id.0, model = %job.prefs.model, "启动标题生成会话");
            let params = protocol::start(&job, &s.config);
            let token = s.rpc.serial + 1;
            s.auto_title.active = Some(Active {
                token,
                job,
                deadline: now + GENERATION_TIMEOUT,
                phase: Phase::Starting { announced: None },
            });
            s.request(Rpc::AutoTitle(Request::Start(token)), params);
        } else {
            tracing::warn!(
                chat = job.id.0,
                valid = job.valid(s),
                "跳过失效或输入为空的标题任务"
            );
        }
    }
    if let Some(active) = &s.auto_title.active {
        tx.wake_at(active.deadline);
    }
    !s.rpc.ready || pending && s.auto_title.active.is_none()
}
