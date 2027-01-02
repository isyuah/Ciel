use super::Preferences;
use crate::ChatId;
use crate::{chat::Chat, items::Kind};
use rune::{Taskbar, TaskbarProgress, Tx, WindowHandle};
use rune_notify::Notification;
use serde_json::Value;
use std::collections::HashMap;

const ERROR_SECONDS: f64 = 18.;

#[derive(Default)]
pub(super) struct Feedback {
    pub(super) chime: super::chime::Chime,
    threads: HashMap<String, Activity>,
    taskbar: Taskbar,
    wake_at: Option<f64>,
}

#[derive(Default)]
struct Activity {
    last_turn: Option<String>,
    results: Vec<Notice>,
    flags: Waiting,
    status_ended: bool,
    requests: Vec<Value>,
    error_until: Option<f64>,
    failed: bool,
    running: bool,
    waiting: Waiting,
    shown: Vec<Category>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Category {
    Complete,
    Waiting,
    Error,
}

impl Category {
    // A resolved approval must not take a concurrent completion out of the notification center.
    fn id(self, thread: &str) -> String {
        format!("ciel-{}-{self:?}-{thread}", std::process::id())
    }

    fn enabled(self, prefs: &Preferences) -> bool {
        if prefs.quiet {
            return false;
        }
        match self {
            Self::Complete => prefs.notify_complete,
            Self::Waiting => prefs.notify_approval,
            Self::Error => prefs.notify_error,
        }
    }
}

#[derive(Debug, PartialEq)]
struct Notice {
    category: Category,
    body: String,
}

impl Notice {
    fn new(category: Category, message: &str, fallback: &str) -> Self {
        let message = message.trim();
        let body = if message.is_empty() {
            fallback.into()
        } else {
            message.chars().take(140).collect()
        };
        Self { category, body }
    }

    fn notification(&self, chat: &Chat, thread: &str, sound: bool) -> Notification {
        let status = match self.category {
            Category::Complete => "任务完成",
            Category::Error => "运行出错",
            Category::Waiting => &self.body,
        };
        let title: String = chat.title().chars().take(64).collect();
        let mut notification =
            Notification::new(self.category.id(thread), format!("{status}：{title}"))
                .info("threadId", thread)
                .sound(sound);
        if self.category != Category::Waiting && self.body != status {
            notification = notification.body(&self.body);
        }
        notification
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
struct Waiting {
    approval: bool,
    question: bool,
}

impl Waiting {
    fn from_chat(chat: &Chat, flags: Self, status_ended: bool) -> Self {
        // Chat.status contains only the first active flag. The request queue
        // may arrive before the status, and also includes optional questions.
        let mut waiting = Self::default();
        if !status_ended
            && matches!(
                chat.meta.status.as_str(),
                "waitingOnApproval" | "waitingOnUserInput"
            )
        {
            waiting.approval = flags.approval || chat.meta.status == "waitingOnApproval";
            waiting.question = flags.question || chat.meta.status == "waitingOnUserInput";
        }
        for request in &chat.turn_state.approvals {
            if request.is_question() {
                waiting.question = true;
            } else {
                waiting.approval = true;
            }
        }
        waiting
    }

    fn any(self) -> bool {
        self.approval || self.question
    }

    fn new_request(self, previous: Self, added: bool) -> Option<Notice> {
        if !added && (!self.approval || previous.approval) && (!self.question || previous.question)
        {
            return None;
        }
        let body = match (self.approval, self.question) {
            (true, true) => "等待审批和回答",
            (true, false) => "等待审批",
            (false, true) => "等待回答",
            (false, false) => return None,
        };
        Some(Notice {
            category: Category::Waiting,
            body: body.into(),
        })
    }
}

impl Activity {
    fn error(&mut self, message: &str) {
        if !self.failed {
            self.results
                .push(Notice::new(Category::Error, message, "运行出错"));
            self.failed = true;
        }
    }

    fn reset_error(&mut self) {
        self.failed = false;
        self.error_until = None;
    }

    fn event(&mut self, chat: &Chat, method: &str, p: &Value) {
        match method {
            "turn/started" => {
                self.reset_error();
                self.status_ended = false;
            }
            "serverRequest/resolved"
                if chat.turn_state.approvals.is_empty()
                    && self.requests.contains(&p["requestId"]) =>
            {
                self.status_ended = true;
            }
            "thread/status/changed" => {
                self.status_ended = false;
                self.flags = Waiting::default();
                for flag in p["status"]["activeFlags"].as_array().into_iter().flatten() {
                    match flag.as_str() {
                        Some("waitingOnApproval") => self.flags.approval = true,
                        Some("waitingOnUserInput") => self.flags.question = true,
                        _ => (),
                    }
                }
                match p["status"]["type"].as_str() {
                    Some("systemError") => self.error(""),
                    Some("active") if !chat.turn_state.failed && chat.turn_state.id.is_none() => {
                        self.reset_error()
                    }
                    _ => (),
                }
            }
            "error" if p["willRetry"] == false => {
                if let Some(turn) = p["turnId"].as_str()
                    && chat
                        .turn_state
                        .id
                        .as_deref()
                        .is_none_or(|active| active == turn)
                    && self.last_turn.as_deref() != Some(turn)
                {
                    self.error(p["error"]["message"].as_str().unwrap_or_default());
                }
            }
            "turn/completed" => {
                let Some(turn) = p["turn"]["id"].as_str() else {
                    return;
                };
                if self.last_turn.as_deref() == Some(turn)
                    || chat
                        .turn_state
                        .id
                        .as_deref()
                        .is_some_and(|active| active != turn)
                {
                    return;
                }
                // The RPC layer clears the queue at completion. The last active
                // status may still be present until the next status notification.
                self.status_ended = true;
                self.last_turn = Some(turn.into());
                match p["turn"]["status"].as_str() {
                    Some("completed") => {
                        self.reset_error();
                        let reply = chat
                            .history
                            .items
                            .iter()
                            .rev()
                            .find(|item| {
                                item.kind == Kind::Reply
                                    && item.turn() == turn
                                    && !item.body.trim().is_empty()
                            })
                            .map_or("", |item| item.body.as_str());
                        self.results
                            .push(Notice::new(Category::Complete, reply, "任务完成"));
                    }
                    Some("failed") => {
                        self.error(p["turn"]["error"]["message"].as_str().unwrap_or_default())
                    }
                    _ => (),
                }
            }
            _ => (),
        }
    }

    fn observe(&mut self, chat: &Chat, now: f64) {
        // RPC send failures and disconnects can end live work without a
        // turn/completed event. A failure loaded from history is not new.
        if self.running && chat.turn_state.failed && !chat.busy() {
            self.error("");
        } else if !self.running && chat.busy() && !chat.turn_state.failed && self.results.is_empty()
        {
            self.reset_error();
        }
        self.running = chat.busy();
        let waiting = Waiting::from_chat(chat, self.flags, self.status_ended);
        // The status and the first request can come in separate RPC batches.
        // Subsequent requests can replace one another without an idle frame.
        let mut added = false;
        if !chat
            .turn_state
            .approvals
            .iter()
            .map(|entry| &entry.id)
            .eq(&self.requests)
        {
            added = !self.requests.is_empty()
                && chat
                    .turn_state
                    .approvals
                    .iter()
                    .any(|entry| !self.requests.contains(&entry.id));
            self.requests.clear();
            self.requests.extend(
                chat.turn_state
                    .approvals
                    .iter()
                    .map(|entry| entry.id.clone()),
            );
        }
        if let Some(request) = waiting.new_request(self.waiting, added) {
            self.results.push(request);
        }
        self.waiting = waiting;
        if self.results.iter().any(|n| n.category == Category::Error) {
            self.error_until = Some(now + ERROR_SECONDS);
        } else if self.error_until.is_some_and(|due| due <= now) {
            self.error_until = None;
        }
    }

    fn deliver(
        &mut self,
        visible: bool,
        prefs: &Preferences,
        mut send: impl FnMut(Category, Option<&Notice>) -> bool,
    ) {
        self.shown.retain(|&kind| {
            let keep = !visible
                && kind.enabled(prefs)
                && (kind != Category::Waiting || self.waiting.any());
            if !keep {
                send(kind, None);
            }
            keep
        });
        for notice in self.results.drain(..) {
            let kind = notice.category;
            if !visible
                && kind.enabled(prefs)
                && send(kind, Some(&notice))
                && !self.shown.contains(&kind)
            {
                self.shown.push(kind);
            }
        }
    }

    fn dismiss(self, thread: &str) {
        for kind in self.shown {
            rune_notify::remove(&[&kind.id(thread)]);
        }
    }
}

#[derive(Default)]
struct Summary {
    waiting: u32,
    busy: bool,
    error: bool,
}

impl Summary {
    fn taskbar(&self, progress: bool) -> Taskbar {
        let bar = if self.error {
            TaskbarProgress::Error
        } else if self.waiting > 0 {
            TaskbarProgress::Paused
        } else if self.busy && progress {
            TaskbarProgress::Busy
        } else {
            TaskbarProgress::None
        };
        let state = Taskbar::new().progress(bar);
        if self.waiting > 0 {
            state.badge(self.waiting, format!("{} 个会话等待处理", self.waiting))
        } else if self.error {
            state.dot("会话运行出错")
        } else if cfg!(target_os = "macos") && bar == TaskbarProgress::Busy {
            state.dot("会话运行中")
        } else {
            state
        }
    }
}

impl Feedback {
    pub(super) fn event(&mut self, thread: &str, chat: &Chat, method: &str, p: &Value) {
        self.threads
            .entry(thread.into())
            .or_default()
            .event(chat, method, p);
    }

    pub(super) fn update(
        &mut self,
        chats: &crate::sessions::Sessions,
        visible: Option<ChatId>,
        prefs: &Preferences,
        window: &WindowHandle,
        tx: &mut Tx,
    ) {
        let mut summary = Summary::default();
        let now = tx.clock();
        let mut next_wake: Option<f64> = None;
        for (id, chat) in chats.indexed() {
            if chat.meta.archived || chat.meta.deleted {
                if let Some(thread) = &chat.meta.thread
                    && let Some(state) = self.threads.remove(thread)
                {
                    state.dismiss(thread);
                }
                continue;
            }
            summary.busy |= chat.busy();
            let Some(thread) = chat.meta.thread.as_deref() else {
                continue;
            };
            if !self.threads.contains_key(thread) {
                if !chat.waiting() && !chat.busy() {
                    summary.busy |= chat.meta.status == "active";
                    continue;
                }
                self.threads.insert(thread.to_owned(), Activity::default());
            }
            let activity = self.threads.get_mut(thread).unwrap();
            activity.observe(chat, now);
            summary.busy |= !activity.status_ended && chat.meta.status == "active";
            summary.waiting += u32::from(activity.waiting.any());
            if let Some(due) = activity.error_until {
                summary.error = true;
                next_wake = Some(next_wake.map_or(due, |next| next.min(due)));
            }
            activity.deliver(visible == Some(id), prefs, |kind, notice| {
                if let Some(notice) = notice {
                    let sound = self.chime.system_sound(prefs.sound, prefs.volume, now);
                    rune_notify::post(&notice.notification(chat, thread, sound))
                } else {
                    rune_notify::remove(&[&kind.id(thread)]);
                    true
                }
            });
        }
        if self.wake_at != next_wake {
            self.wake_at = next_wake;
            if let Some(due) = next_wake {
                tx.wake_at(due);
            }
        }
        let next = summary.taskbar(prefs.taskbar_progress);
        if next != self.taskbar {
            window.set_taskbar(next.clone());
            self.taskbar = next;
        }
    }

    pub(super) fn clear(&mut self) {
        for (thread, activity) in self.threads.drain() {
            activity.dismiss(&thread);
        }
        self.taskbar = Taskbar::new();
        self.wake_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tick(
        activity: &mut Activity,
        chat: &Chat,
        now: f64,
        visible: bool,
        prefs: &Preferences,
    ) -> Vec<(Category, bool)> {
        let mut actions = vec![];
        activity.observe(chat, now);
        activity.deliver(visible, prefs, |kind, notice| {
            actions.push((kind, notice.is_some()));
            true
        });
        actions
    }

    #[test]
    fn retries_and_old_turns_are_quiet_and_a_terminal_error_is_reported_once() {
        let mut chat = Chat::default();
        chat.turn_state.id = Some("a".into());
        let mut activity = Activity::default();
        let prefs = Preferences::default();
        activity.event(&chat, "error", &json!({"turnId":"a", "willRetry":true}));
        activity.event(
            &chat,
            "turn/completed",
            &json!({"turn":{"id":"old", "status":"failed"}}),
        );
        assert!(tick(&mut activity, &chat, 0., false, &prefs).is_empty());
        activity.event(
            &chat,
            "error",
            &json!({"turnId":"a", "willRetry":false, "error":{"message":"failed"}}),
        );
        assert_eq!(
            tick(&mut activity, &chat, 1., false, &prefs),
            [(Category::Error, true)]
        );
        chat.turn_state.failed = true;
        chat.turn_state.completed = chat.turn_state.id.take();
        activity.event(
            &chat,
            "turn/completed",
            &json!({"turn":{"id":"a", "status":"failed"}}),
        );
        activity.event(
            &chat,
            "thread/status/changed",
            &json!({"status":{"type":"systemError"}}),
        );
        assert!(tick(&mut activity, &chat, 2., false, &prefs).is_empty());
        assert!(activity.error_until.is_some());
        assert!(tick(&mut activity, &chat, 1. + ERROR_SECONDS, false, &prefs).is_empty());
        assert!(activity.error_until.is_none());
    }

    #[test]
    fn foreground_and_disabled_notifications_are_consumed_without_replay() {
        let chat = Chat::default();
        let mut activity = Activity::default();
        let mut prefs = Preferences::default();
        for (turn, visible) in [("a", true), ("b", false)] {
            prefs.notify_complete = visible;
            activity.event(
                &chat,
                "turn/completed",
                &json!({"turn":{"id":turn, "status":"completed"}}),
            );
            assert!(tick(&mut activity, &chat, 0., visible, &prefs).is_empty());
        }
        prefs.notify_complete = true;
        activity.event(
            &chat,
            "turn/completed",
            &json!({"turn":{"id":"b", "status":"completed"}}),
        );
        activity.event(
            &chat,
            "turn/completed",
            &json!({"turn":{"id":"c", "status":"interrupted"}}),
        );
        assert!(tick(&mut activity, &chat, 1., false, &prefs).is_empty());
    }

    #[test]
    fn resolving_a_request_does_not_dismiss_a_concurrent_result() {
        let mut chat = Chat::default();
        let mut activity = Activity::default();
        let prefs = Preferences::default();
        activity.event(
            &chat,
            "turn/completed",
            &json!({"turn":{"id":"a","status":"completed"}}),
        );
        let status =
            json!({"type":"active", "activeFlags":["waitingOnApproval","waitingOnUserInput"]});
        chat.update_status(&status);
        activity.event(&chat, "thread/status/changed", &json!({"status":status}));
        assert_eq!(
            tick(&mut activity, &chat, 0., false, &prefs),
            [(Category::Complete, true), (Category::Waiting, true)]
        );
        assert!(activity.waiting.approval && activity.waiting.question);
        assert!(tick(&mut activity, &chat, 1., false, &prefs).is_empty());
        chat.meta.status = "idle".into();
        assert_eq!(
            tick(&mut activity, &chat, 2., false, &prefs),
            [(Category::Waiting, false)]
        );
        assert_eq!(
            tick(&mut activity, &chat, 3., true, &prefs),
            [(Category::Complete, false)]
        );
    }

    #[test]
    fn a_disabled_wait_prompt_does_not_hide_completion_or_clear_the_taskbar() {
        let mut chat = Chat::default();
        let mut activity = Activity::default();
        let mut prefs = Preferences {
            notify_approval: false,
            ..Default::default()
        };
        activity.event(
            &chat,
            "turn/completed",
            &json!({"turn":{"id":"one", "status":"completed"}}),
        );
        let status = json!({"type":"active", "activeFlags":["waitingOnUserInput"]});
        chat.update_status(&status);
        activity.event(&chat, "thread/status/changed", &json!({"status":status}));
        assert_eq!(
            tick(&mut activity, &chat, 0., false, &prefs),
            [(Category::Complete, true)]
        );
        assert!(activity.waiting.question);
        prefs.notify_approval = true;
        assert!(tick(&mut activity, &chat, 1., false, &prefs).is_empty());
        chat.meta.status = "idle".into();
        assert!(tick(&mut activity, &chat, 2., false, &prefs).is_empty());
        chat.meta.status = "waitingOnApproval".into();
        assert_eq!(
            tick(&mut activity, &chat, 3., false, &prefs),
            [(Category::Waiting, true)]
        );
    }

    #[test]
    fn completion_retires_waiting_before_the_idle_status_arrives() {
        let mut chat = Chat::default();
        let mut activity = Activity::default();
        let prefs = Preferences::default();
        chat.meta.status = "waitingOnApproval".into();
        assert_eq!(
            tick(&mut activity, &chat, 0., false, &prefs),
            [(Category::Waiting, true)]
        );
        activity.event(
            &chat,
            "turn/completed",
            &json!({"turn":{"id":"a","status":"completed"}}),
        );
        assert_eq!(
            tick(&mut activity, &chat, 1., false, &prefs),
            [(Category::Waiting, false), (Category::Complete, true)]
        );
        assert!(!activity.waiting.any());
        assert!(tick(&mut activity, &chat, 2., false, &prefs).is_empty());
        let status = json!({"type":"active","activeFlags":["waitingOnApproval"]});
        activity.event(&chat, "thread/status/changed", &json!({"status":status}));
        assert_eq!(
            tick(&mut activity, &chat, 3., false, &prefs),
            [(Category::Waiting, true)]
        );
    }

    #[test]
    fn pending_and_error_survive_the_running_progress_switch() {
        let mut state = Summary {
            busy: true,
            ..Default::default()
        };
        assert_eq!(state.taskbar(true).progress, TaskbarProgress::Busy);
        assert_eq!(state.taskbar(false), Taskbar::default());
        state.waiting = 2;
        assert_eq!(state.taskbar(false).progress, TaskbarProgress::Paused);
        state.error = true;
        assert_eq!(state.taskbar(false).progress, TaskbarProgress::Error);
        assert_eq!(state.taskbar(false).count(), 2);
    }
}
