use super::*;

pub struct Outgoing {
    pub id: u64,
    pub draft: Draft,
    pub options: Options,
    pub mode: SendMode,
}
pub struct FailedSend {
    pub message: Outgoing,
    pub error: String,
}
pub struct PendingEcho {
    pub id: u64,
    pub draft: Draft,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SendMode {
    Queue,
    Steer,
}

#[derive(Default)]
pub enum Delivery {
    #[default]
    Idle,
    Sending {
        message: Outgoing,
        echoed: bool,
    },
    AwaitingEcho(PendingEcho),
    Failed(FailedSend),
}
impl Delivery {
    pub fn sending(&self) -> Option<&Outgoing> {
        if let Self::Sending { message, .. } = self {
            Some(message)
        } else {
            None
        }
    }
    pub fn unsaved(&self) -> Option<&Outgoing> {
        match self {
            Self::Failed(f) => Some(&f.message),
            _ => self.sending(),
        }
    }
    pub fn begin(&mut self, message: Outgoing) {
        *self = Self::Sending {
            message,
            echoed: false,
        };
    }
    pub fn observe_echo(&mut self) {
        match self {
            Self::Sending { echoed, .. } => *echoed = true,
            Self::AwaitingEcho(_) => *self = Self::Idle,
            _ => {}
        }
    }
    pub fn acknowledge(&mut self) -> Option<Options> {
        let (message, echoed) = match std::mem::take(self) {
            Self::Sending { message, echoed } => (message, echoed),
            other => {
                *self = other;
                return None;
            }
        };
        if !echoed {
            *self = Self::AwaitingEcho(PendingEcho {
                id: message.id,
                draft: message.draft,
            });
        }
        Some(message.options)
    }
    pub fn clear_echo(&mut self) {
        if matches!(self, Self::AwaitingEcho(_)) {
            *self = Self::Idle;
        }
    }
    pub fn clear_failed(&mut self) {
        if matches!(self, Self::Failed(_)) {
            *self = Self::Idle;
        }
    }
    pub fn take_failed(&mut self) -> Option<FailedSend> {
        match std::mem::take(self) {
            Self::Failed(f) => Some(f),
            other => {
                *self = other;
                None
            }
        }
    }
    pub fn cancel(&mut self) -> Option<Outgoing> {
        match std::mem::take(self) {
            Self::Sending { message, .. } => Some(message),
            Self::Failed(f) => {
                *self = Self::Failed(f);
                None
            }
            _ => None,
        }
    }
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum QueueState {
    #[default]
    Running,
    Paused,
    Stopping {
        resume: bool,
    },
}
impl QueueState {
    pub fn stopping(self) -> bool {
        matches!(self, Self::Stopping { .. })
    }
    pub fn paused(self) -> bool {
        matches!(self, Self::Paused | Self::Stopping { resume: false })
    }
    pub fn pause(&mut self) {
        *self = if self.stopping() {
            Self::Stopping { resume: false }
        } else {
            Self::Paused
        };
    }
    pub fn resume(&mut self) {
        *self = if self.stopping() {
            Self::Stopping { resume: true }
        } else {
            Self::Running
        };
    }
    pub fn stop(&mut self) {
        *self = Self::Stopping { resume: false };
    }
    pub fn finish_stop(&mut self) {
        if let Self::Stopping { resume } = *self {
            *self = if resume { Self::Running } else { Self::Paused };
        }
    }
}

impl Outgoing {
    pub(super) fn params(&self, c: &Chat, cfg: &Config) -> Value {
        let model = if self.mode == SendMode::Steer {
            c.turn_state.model.as_deref()
        } else {
            self.options
                .model
                .as_deref()
                .or(c.runtime.resolved_model.as_deref())
        }
        .unwrap_or_else(|| cfg.default_model());
        let mut params =
            json!({"threadId":c.meta.thread,"input":self.draft.input(cfg.model(model))});
        if self.mode == SendMode::Steer {
            params["expectedTurnId"] = json!(c.turn_state.id);
            return params;
        }
        if c.workspace.switched {
            params["cwd"] = json!(c.workspace.project);
        }
        if let Some(m) = &self.options.model {
            params["model"] = json!(m);
        }
        if let Some(e) = &self.options.effort {
            params["effort"] = json!(e);
        }
        if let Some(speed) = &self.options.speed {
            params["serviceTierForTurn"] = json!(speed);
        }
        crate::controls::apply(&mut params, &self.options, c.session.access.as_deref(), cfg);
        if !model.is_empty() && (cfg.collaboration || self.options.plan) {
            let mode = if self.options.plan { "plan" } else { "default" };
            let effort = self
                .options
                .effort
                .as_deref()
                .or_else(|| cfg.values["model_reasoning_effort"].as_str());
            params["collaborationMode"] = json!({"mode":mode,"settings":{"model":model,"reasoning_effort":effort,"developer_instructions":null}});
        }
        params
    }
}
