use super::*;

#[derive(Default)]
pub struct ThreadMeta {
    pub thread: Option<String>,
    pub parent: Option<String>,
    pub subagent: bool,
    pub agent_role: String,
    pub nickname: String,
    pub name: String,
    pub preview: String,
    pub updated: i64,
    pub metadata_updated: i64,
    pub status: String,
    pub unread: bool,
    pub archived: bool,
    pub deleted: bool,
}
#[derive(Default)]
pub struct Workspace {
    pub project: PathBuf,
    pub switched: bool,
    pub origins: Option<std::collections::HashMap<String, PathBuf>>,
    pub(super) change: Option<Box<super::directory::Change>>,
    pub loose: bool,
    pub branch: String,
    pub server_project: Option<String>,
    pub project_id: Option<String>,
    pub section: Value,
}
#[derive(Default)]
pub struct SessionPolicy {
    pub browser: Option<crate::workbench::browser::agent::Mode>,
    pub subscription: Subscription,
    pub config: Value,
    pub(super) pending_config: Value,
    pub access: Option<Box<crate::controls::AccessPolicy>>,
    pub generative: Option<crate::preferences::Generative>,
}
#[derive(Default)]
pub struct DraftState {
    pub draft: Draft,
    pub prompt_height: Option<f32>,
    pub measured_prompt: f32,
    pub options: Options,
    pub history_edit: Option<crate::history_actions::HistoryEdit>,
}
#[derive(Default)]
pub struct ModelRuntime {
    pub usage: Option<TokenUsage>,
    pub metrics: StreamMetrics,
    pub provider: Option<String>,
    pub route: Option<crate::magpie::Route>,
    pub route_seq: u64,
    pub route_fetched: bool,
    pub rollout_path: Option<PathBuf>,
    pub usage_loaded: bool,
    pub resolved_model: Option<String>,
}
impl ModelRuntime {
    pub(super) fn clear_observations(&mut self) {
        self.usage = None;
        self.usage_loaded = false;
        self.metrics = Default::default();
        self.route = None;
        self.route_seq = 0;
        self.route_fetched = false;
    }
}
#[derive(Default)]
pub struct TurnState {
    pub approvals: VecDeque<crate::requests::Pending>,
    pub has_diff: bool,
    pub after_revert: Option<crate::history_actions::Resend>,
    pub plan: crate::plan::Plan,
    pub id: Option<String>,
    pub model: Option<String>,
    pub completed: Option<String>,
    pub failed: bool,
    pub issue: Option<crate::turn_error::Problem>,
    pub retry: Option<Options>,
    pub compacting: bool,
}
#[derive(Default)]
pub struct Outbox {
    pub queue: VecDeque<Outgoing>,
    pub editing: Option<crate::queue::Edit>,
    pub next_message: u64,
    pub delivery: Delivery,
    pub state: QueueState,
}
