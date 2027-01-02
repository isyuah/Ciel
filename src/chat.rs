mod delivery;
mod directory;
mod events;
mod metadata;
mod recovery;
mod request;
mod response;
use crate::rpc::{list, string};
use crate::{State, attachments::Attachment, config::Config, items::History, turn_error::Problem};
use delivery::FailedSend;
pub use delivery::{Delivery, Outgoing, QueueState, SendMode};
pub use request::Request;
use rune::{TextEdit, Tx};
use serde_json::{Value, json};
use std::io;
use std::{collections::VecDeque, path::PathBuf, time::Instant};

mod compact;
mod draft;
mod send;
mod state;
mod subscription;
pub(crate) use subscription::Subscription;
#[cfg(test)]
mod tests;
mod title;
mod usage;
mod workspace;

pub use draft::{Draft, Options};
use state::*;
pub use usage::StreamMetrics;
pub use usage::TokenUsage;
pub use workspace::WorkspaceKind;
#[derive(Default)]
pub struct Chat {
    pub(crate) local_id: std::cell::OnceCell<String>,
    pub meta: ThreadMeta,
    pub workspace: Workspace,
    pub session: SessionPolicy,
    pub input: DraftState,
    pub runtime: ModelRuntime,
    pub turn_state: TurnState,
    pub outbox: Outbox,
    pub history: History,
}
impl Chat {
    pub fn new(project: PathBuf, kind: WorkspaceKind) -> Self {
        Self {
            workspace: Workspace {
                project,
                loose: kind == WorkspaceKind::Loose,
                ..Default::default()
            },
            ..Self::default()
        }
    }
    pub fn reset_after_revert(&mut self) {
        self.session.generative = None;
        self.runtime.clear_observations();
        self.turn_state.completed = None;
        self.turn_state.retry = None;
        self.turn_state.failed = false;
        self.turn_state.issue = None;
        self.outbox.delivery.clear_echo();
        self.outbox.delivery.clear_failed();
    }
    pub fn resumed_from(&mut self, response: &Value) {
        // Warm resumes keep turn overrides on the server. Preserve the original
        // policy so clearing an override still restores the user's defaults.
        if self.session.subscription == Subscription::Inactive || self.session.access.is_none() {
            self.session.access = Some(Box::new(crate::controls::AccessPolicy::read(response)));
        }
        self.session.config = self.session.pending_config.take();
        self.session.subscription = Subscription::Subscribed;
        self.runtime.resolved_model = response["model"].as_str().map(str::to_owned);
    }
    pub fn clear_retry_notice(&mut self) {
        self.turn_state.issue.take_if(|issue| issue.retrying);
    }
    pub fn busy(&self) -> bool {
        self.turn_state.id.is_some() || self.outbox.delivery.sending().is_some()
    }
    pub fn has_optimistic_message(&self) -> bool {
        !matches!(self.outbox.delivery, Delivery::Idle)
    }
    pub fn fail_send(&mut self, error: impl Into<String>) {
        if let Some(mut msg) = self.outbox.delivery.cancel() {
            msg.mode = SendMode::Queue;
            self.outbox.delivery = Delivery::Failed(FailedSend {
                message: msg,
                error: error.into(),
            });
        }
        self.outbox.state.pause();
        self.turn_state.failed = true;
        self.outbox.state.finish_stop();
    }
    pub fn waiting(&self) -> bool {
        !self.turn_state.approvals.is_empty()
            || self.meta.status == "waitingOnApproval"
            || self.meta.status == "waitingOnUserInput"
    }
    pub fn update_status(&mut self, status: &Value) {
        self.meta.status = status["activeFlags"][0]
            .as_str()
            .or_else(|| status["type"].as_str())
            .unwrap_or_default()
            .to_owned();
    }
    pub fn restore(&mut self) {
        if let Some(mut msg) = self.outbox.delivery.cancel() {
            if self.outbox.editing.is_none() && self.input.draft.empty() {
                self.input.draft = msg.draft;
                self.input.options = msg.options;
            } else {
                msg.mode = SendMode::Queue;
                self.outbox.queue.push_front(msg);
            }
        }
        self.outbox.state.pause();
        self.turn_state.failed = true;
        self.outbox.state.finish_stop();
    }
}
impl State {
    pub fn current(&self) -> &Chat {
        &self.sessions[self.sessions.active]
    }
    pub fn model_name(&self) -> &str {
        self.current()
            .input
            .options
            .model
            .as_deref()
            .or_else(|| self.current().runtime.resolved_model.as_deref())
            .unwrap_or_else(|| self.config.default_model())
    }
}
