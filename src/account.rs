mod login;
mod quota;
#[cfg(test)]
mod tests;
mod view;

use crate::{State, rpc::Request as Rpc};
use login::{Login, Sessions};
use quota::{Quota, Usage};
use rune::Tx;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
pub use view::{menu_header, sidebar_quota, view};

const ACTIVE_REFRESH: Duration = Duration::from_secs(60);
const IDLE_REFRESH: Duration = Duration::from_secs(300);
const MENU_FRESHNESS: Duration = Duration::from_secs(15);
const TURN_SETTLE: Duration = Duration::from_secs(3);
const MIN_TURN_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Op {
    Read,
    Sessions,
    Limits,
    Usage,
    Messages,
    Start,
    Add,
    Switch,
    Cancel,
    Logout,
}
impl Op {
    fn mutation(self) -> bool {
        matches!(
            self,
            Self::Start | Self::Add | Self::Switch | Self::Cancel | Self::Logout
        )
    }
    fn label(self) -> &'static str {
        match self {
            Self::Read => "读取账户",
            Self::Sessions => "获取账户列表",
            Self::Limits => "获取配额",
            Self::Usage => "获取用量",
            Self::Messages => "获取工作区消息",
            Self::Start => "登录",
            Self::Add => "添加账户",
            Self::Switch => "切换工作区",
            Self::Cancel => "取消登录",
            Self::Logout => "退出登录",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Request {
    op: Op,
    serial: u64,
}
impl Request {
    pub fn method(self) -> &'static str {
        match self.op {
            Op::Read => "account/read",
            Op::Sessions => "accountSession/list",
            Op::Limits => "account/rateLimits/read",
            Op::Usage => "account/usage/read",
            Op::Messages => "account/workspaceMessages/read",
            Op::Start => "account/login/start",
            Op::Add => "accountSession/add",
            Op::Switch => "accountSession/switch",
            Op::Cancel => "account/login/cancel",
            Op::Logout => "account/logout",
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum Identity {
    #[serde(rename = "apiKey")]
    ApiKey,
    #[serde(rename = "chatgpt", rename_all = "camelCase")]
    Chatgpt {
        email: Option<String>,
        plan_type: String,
        workspace_name: Option<String>,
    },
    #[serde(rename = "amazonBedrock")]
    Bedrock,
    #[serde(rename = "gcp")]
    Gcp,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    account: Option<Identity>,
    requires_openai_auth: bool,
    workspace_routing: Option<Routing>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Routing {
    chatgpt_account_id: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Messages {
    feature_enabled: bool,
    gateway: Option<Gateway>,
    messages: Vec<Message>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Gateway {
    dismissed_message_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    message_type: String,
    message_body: String,
    message_id: String,
    created_at: Option<i64>,
    archived_at: Option<i64>,
}

struct Pending {
    serial: u64,
    since: Instant,
}
struct LimitsRefresh {
    requested: Instant,
    due: Instant,
    inspecting: bool,
    foreground: bool,
}

#[derive(Default)]
pub struct Account {
    serial: u64,
    pending: HashMap<Op, Pending>,
    errors: HashMap<Op, String>,
    profile: Option<Profile>,
    sessions: Option<Sessions>,
    login: Login,
    quota: Option<Quota>,
    usage: Option<Usage>,
    local: view::local::Local,
    messages: Option<Messages>,
    now: i64,
    next_refresh: Option<Instant>,
    limits_refresh: Option<LimitsRefresh>,
    pub(crate) confirm_logout: bool,
}
impl Account {
    fn busy(&self) -> bool {
        self.pending.keys().any(|op| op.mutation())
    }
    fn active_workspace(&self) -> Option<&str> {
        self.profile
            .as_ref()?
            .workspace_routing
            .as_ref()
            .map(|r| r.chatgpt_account_id.as_str())
            .or_else(|| self.sessions.as_ref()?.active_workspace())
    }
    fn clear_reads(&mut self) {
        self.pending.retain(|op, _| op.mutation());
        self.errors.retain(|op, _| op.mutation());
        self.profile = None;
        self.sessions = None;
        self.quota = None;
        self.usage = None;
        self.messages = None;
        self.next_refresh = None;
        self.limits_refresh = None;
        self.confirm_logout = false;
    }
    fn accepted(&mut self, req: Request) -> bool {
        if self
            .pending
            .get(&req.op)
            .is_none_or(|p| p.serial != req.serial)
        {
            return false;
        }
        self.pending.remove(&req.op);
        true
    }
    fn chatgpt(&self) -> bool {
        matches!(
            self.profile.as_ref().and_then(|p| p.account.as_ref()),
            Some(Identity::Chatgpt { .. })
        )
    }
    fn active_session(&self) -> Option<&login::Session> {
        let list = self.sessions.as_ref()?;
        list.sessions.iter().find(|session| list.active(session))
    }
    fn local_chatgpt_session(&self) -> Option<&login::Session> {
        let profile = self.profile.as_ref()?;
        if profile.account.is_some() || profile.requires_openai_auth {
            return None;
        }
        self.active_session()
    }
    fn has_chatgpt(&self) -> bool {
        self.chatgpt() || self.local_chatgpt_session().is_some()
    }
    pub(crate) fn needs_login(&self, config: &crate::config::Config) -> bool {
        if self.busy() || !matches!(self.login, Login::Idle) {
            return false;
        }
        let Some(profile) = &self.profile else {
            return false;
        };
        if self.pending.contains_key(&Op::Read) || self.pending.contains_key(&Op::Sessions) {
            return false;
        }
        if profile.account.is_some() || self.local_chatgpt_session().is_some() {
            return false;
        }
        if profile.requires_openai_auth {
            return true;
        }
        let external_provider = config.values["model_provider"]
            .as_str()
            .is_some_and(|v| !v.is_empty() && v != "openai");
        !external_provider
    }
}

fn send(s: &mut State, op: Op, params: Value) {
    if !s.rpc.ready {
        return;
    }
    let account = &mut s.account;
    account.serial += 1;
    let serial = account.serial;
    account.errors.remove(&op);
    account.pending.insert(
        op,
        Pending {
            serial,
            since: Instant::now(),
        },
    );
    s.request(Rpc::Account(Request { op, serial }), params);
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn ready(s: &mut State) {
    s.account.now = now();
    refresh(s, false);
}
pub fn disconnect(s: &mut State) {
    s.account = Account {
        serial: s.account.serial,
        ..Default::default()
    };
}
fn refresh(s: &mut State, manual: bool) {
    s.account.clear_reads();
    send(s, Op::Read, json!({"refreshToken":false}));
    send(s, Op::Sessions, json!({"refreshWorkspaceMetadata":manual}));
}
fn inspecting_quota(s: &State) -> bool {
    s.menu == Some(crate::Menu::User) || (s.settings && s.panel.tab == crate::config::Tab::Account)
}

fn load_limits(s: &mut State, now: Instant) {
    let inspecting = inspecting_quota(s);
    let active = inspecting || s.sessions.iter().any(|chat| chat.busy());
    s.account.limits_refresh = Some(LimitsRefresh {
        requested: now,
        due: now + if active { ACTIVE_REFRESH } else { IDLE_REFRESH },
        inspecting,
        foreground: s.desktop.focused != Some(false),
    });
    send(s, Op::Limits, json!({}));
}

fn load_usage(s: &mut State, now: Instant) {
    s.account.next_refresh = Some(now + IDLE_REFRESH);
    load_limits(s, now);
    send(s, Op::Usage, json!({}));
    send(s, Op::Messages, Value::Null);
}
fn decode<T: serde::de::DeserializeOwned>(r: &Value) -> Result<T, &'static str> {
    T::deserialize(r).map_err(|_| "响应格式异常")
}
fn receive(s: &mut State, op: Op, r: &Value) -> Result<(), &'static str> {
    match op {
        Op::Read => {
            let profile: Profile = decode(r)?;
            s.account.profile = Some(profile);
            if s.account.has_chatgpt() && !s.account.pending.contains_key(&Op::Limits) {
                load_usage(s, Instant::now());
            }
        }
        Op::Sessions => {
            s.account.sessions = Some(decode(r)?);
            if !s.account.matches_quota() {
                s.account.quota = None;
                load_limits(s, Instant::now());
            } else if s.account.local_chatgpt_session().is_some()
                && s.account.quota.is_none()
                && !s.account.pending.contains_key(&Op::Limits)
            {
                load_usage(s, Instant::now());
            }
        }
        Op::Limits => s.account.replace_quota(r)?,
        Op::Usage => {
            let mut usage: Usage = decode(r)?;
            if let Some(days) = &mut usage.daily_usage_buckets {
                days.sort_by(|a, b| a.start_date.cmp(&b.start_date));
            }
            s.account.usage = Some(usage);
        }
        Op::Messages => {
            let mut data: Messages = decode(r)?;
            let dismissed = data
                .gateway
                .as_ref()
                .and_then(|g| g.dismissed_message_id.as_ref());
            data.messages.retain(|m| {
                m.archived_at.is_none()
                    && Some(&m.message_id) != dismissed
                    && !m.message_body.trim().is_empty()
            });
            data.messages
                .sort_by_key(|m| std::cmp::Reverse(m.created_at));
            s.account.messages = Some(data);
        }
        _ => login::response(s, op, r)?,
    }
    Ok(())
}
pub fn response(s: &mut State, req: Request, r: &Value) {
    if s.account.accepted(req)
        && let Err(reason) = receive(s, req.op, r)
    {
        problem(s, req.op, reason);
    }
}
fn problem(s: &mut State, op: Op, reason: &str) {
    // RPC messages can echo credentials or an entire callback URL. Only surface local labels.
    let message = format!("{}失败，{reason}", op.label());
    if op.mutation() {
        login::failed(s, op);
        s.toast(message.clone());
    }
    if op == Op::Limits {
        tracing::warn!(stage = "quota_refresh", reason, "读取账户额度失败");
    }
    s.account.errors.insert(op, message);
}
pub fn failed(s: &mut State, req: Request, error: &Value) {
    if !s.account.accepted(req) {
        return;
    }
    let reason = match error["code"].as_i64() {
        Some(-32601) => "当前 Codex 版本未提供此功能",
        Some(-32602) => "请检查输入与 Codex 版本",
        Some(401 | 403) => "请检查登录状态和工作区权限",
        Some(429) => "请求过于频繁，请稍后重试",
        _ if req.op == Op::Start => "请检查登录凭据或重新授权",
        _ => "请稍后重试",
    };
    problem(s, req.op, reason);
}

pub fn notify(s: &mut State, method: &str, p: &Value) {
    match method {
        "account/updated" => refresh(s, false),
        "account/login/completed" => login::completed(s, p),
        "account/rateLimits/updated" if s.account.has_chatgpt() => {
            // A push during a snapshot needs one follow-up read after the older reply.
            if s.account.pending.contains_key(&Op::Limits)
                || s.account.quota.is_none()
                || s.account.merge_limit(&p["rateLimits"]).is_err()
            {
                if let Some(refresh) = &mut s.account.limits_refresh {
                    refresh.due = Instant::now();
                }
            } else {
                s.account.errors.remove(&Op::Limits);
            }
        }
        "turn/started" | "turn/completed" => {
            if let Some(refresh) = &mut s.account.limits_refresh {
                // Give usage time to settle and coalesce completions across parallel chats.
                let due = if method == "turn/completed" {
                    (Instant::now() + TURN_SETTLE).max(refresh.requested + MIN_TURN_INTERVAL)
                } else {
                    refresh.requested + ACTIVE_REFRESH
                };
                refresh.due = refresh.due.min(due);
            }
        }
        _ => (),
    }
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let local = view::local::poll(s);
    if !s.rpc.ready {
        return local;
    }
    let mut changed = login::poll(s, tx) | local;
    let window_visible = tx.window_visible() && s.desktop.tray.visible();
    let visible = s.settings && s.panel.tab == crate::config::Tab::Account && window_visible;
    if !visible && matches!(s.account.login, Login::Key(_)) {
        s.account.login.close_editor();
        changed = true;
    }
    if !visible && s.account.confirm_logout {
        s.account.confirm_logout = false;
        changed = true;
    }
    let expired = s
        .account
        .pending
        .iter()
        .filter(|(_, p)| p.since.elapsed() >= Duration::from_secs(45))
        .map(|(op, _)| *op)
        .collect::<Vec<_>>();
    for op in expired {
        s.account.pending.remove(&op);
        problem(s, op, "请求超时，请刷新后重试");
        changed = true;
    }
    if !s.account.pending.is_empty() {
        tx.wake_after(Duration::from_secs(1));
    }
    if !window_visible {
        if let Some(refresh) = &mut s.account.limits_refresh {
            refresh.foreground = false;
        }
        return changed;
    }
    let instant = Instant::now();
    if s.account.has_chatgpt() {
        let time = now();
        let previous = s.account.now;
        if time != previous {
            s.account.now = time;
            changed |= visible;
        }
        // The user menu also shows quota. Only the settings page needs a ticking countdown.
        if let Some(reset) = s
            .account
            .quota
            .as_ref()
            .and_then(|q| q.next_reset(previous))
        {
            if reset <= time {
                if let Some(refresh) = &mut s.account.limits_refresh {
                    refresh.due = instant;
                }
            } else if !visible {
                tx.wake_after(Duration::from_secs((reset - time) as u64));
            }
        }
        if visible {
            tx.wake_after(Duration::from_secs(1));
        }
    }
    changed | poll_usage(s, tx, instant, visible)
}

fn poll_usage(s: &mut State, tx: &mut Tx, now: Instant, account_page: bool) -> bool {
    if !s.account.has_chatgpt() || s.account.busy() || s.account.pending.contains_key(&Op::Limits) {
        return false;
    }
    let inspecting = inspecting_quota(s);
    let foreground = s.desktop.focused != Some(false);
    let Some(refresh) = &mut s.account.limits_refresh else {
        return false;
    };
    let opened = inspecting && !refresh.inspecting;
    let resumed = foreground && !refresh.foreground;
    if (opened && now >= refresh.requested + MENU_FRESHNESS)
        || (resumed && now >= refresh.requested + ACTIVE_REFRESH)
    {
        refresh.due = now;
    }
    refresh.foreground = foreground;
    refresh.inspecting = inspecting;
    if inspecting {
        refresh.due = refresh.due.min(refresh.requested + ACTIVE_REFRESH);
    }
    // Preserve the last snapshot and back off even when more turns finish or the menu reopens.
    if s.account.errors.contains_key(&Op::Limits) && now < refresh.requested + IDLE_REFRESH {
        tx.wake_after(refresh.requested + IDLE_REFRESH - now);
        return false;
    }
    if account_page && s.account.next_refresh.is_some_and(|due| now >= due) {
        load_usage(s, now);
    } else if now >= refresh.due {
        load_limits(s, now);
    } else {
        tx.wake_after(refresh.due - now);
        return false;
    }
    tx.wake_after(Duration::from_secs(1));
    true
}
