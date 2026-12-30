use super::{Op, State, Tx, decode, refresh, send};
use rune::TextEdit;
use rune_url::Url;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Sessions {
    pub supports_chatgpt_account_switching: bool,
    pub active_session_id: Option<String>,
    pub sessions: Vec<Session>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Session {
    pub session_id: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub is_active: bool,
    pub selected_workspace_account_id: Option<String>,
    pub workspaces: Vec<Workspace>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Workspace {
    pub account_id: String,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub is_deactivated: bool,
    pub can_access_with_session: Option<bool>,
}
impl Sessions {
    pub fn active(&self, session: &Session) -> bool {
        self.active_session_id
            .as_ref()
            .map_or(session.is_active, |id| id == &session.session_id)
    }
    pub fn active_workspace(&self) -> Option<&str> {
        self.sessions
            .iter()
            .find(|session| self.active(session))?
            .selected_workspace_account_id
            .as_deref()
    }
}

#[derive(Default)]
pub(super) enum Login {
    #[default]
    Idle,
    Key(Box<TextEdit>),
    Starting {
        cancel: bool,
        completed: Vec<(String, bool)>,
    },
    Waiting {
        id: String,
        url: String,
        code: Option<String>,
        open: bool,
        since: std::time::Instant,
    },
}
impl Login {
    pub fn close_editor(&mut self) {
        if matches!(self, Self::Key(_)) {
            *self = Self::Idle;
        }
    }
}

pub(super) fn edit_key(s: &mut State, tx: &mut Tx) {
    if !s.rpc.ready || s.account.busy() || !matches!(s.account.login, Login::Idle) {
        return;
    }
    let mut secret = TextEdit::new("");
    secret.set_secure(true);
    s.account.login = Login::Key(Box::new(secret));
    tx.focus_and_reveal("account-key", false);
}
pub(super) fn submit_key(s: &mut State) {
    let Login::Key(input) = &s.account.login else {
        return;
    };
    let key = input.text.trim();
    if key.is_empty() || key.chars().any(char::is_whitespace) {
        s.toast("请输入完整的 OpenAI API Key");
        return;
    }
    let params = json!({"type":"apiKey","apiKey":key});
    s.account.login = Login::Idle;
    start(s, Op::Start, params);
}
pub(super) fn start(s: &mut State, op: Op, params: Value) {
    if !s.rpc.ready {
        s.toast("请先连接 Codex 后再管理账户");
        return;
    }
    if s.account.busy() || !matches!(s.account.login, Login::Idle) {
        return;
    }
    s.account.errors.retain(|op, _| !op.mutation());
    if matches!(op, Op::Start | Op::Switch | Op::Add) && params["type"] != "apiKey" {
        s.account.login = Login::Starting {
            cancel: false,
            completed: vec![],
        };
    }
    send(s, op, params);
}

pub(super) fn switch(s: &mut State, session: &str, workspace: &str) {
    start(
        s,
        Op::Switch,
        json!({"sessionId":session,"accountId":workspace,"allowBrowserLogin":true}),
    );
}

pub(super) fn cancel(s: &mut State) {
    if s.account.pending.contains_key(&Op::Cancel) {
        return;
    }
    match &mut s.account.login {
        Login::Starting { cancel, .. } => *cancel = true,
        Login::Waiting { id, open, .. } => {
            *open = false;
            let params = json!({"loginId":id});
            send(s, Op::Cancel, params);
        }
        _ => s.account.login.close_editor(),
    }
}
fn finish(s: &mut State, success: bool) {
    s.account.pending.remove(&Op::Cancel);
    s.account.login = Login::Idle;
    s.account.errors.retain(|op, _| !op.mutation());
    if success {
        s.toast("登录成功");
    } else {
        s.toast("登录未完成，请重新授权");
    }
    refresh(s, false);
}

pub(super) fn completed(s: &mut State, p: &Value) {
    let Some(success) = p["success"].as_bool() else {
        return;
    };
    let Some(id) = p["loginId"].as_str() else {
        // API-key login has no ID. Its start response settles the request.
        if success && !s.account.busy() {
            refresh(s, false);
        }
        return;
    };
    match &mut s.account.login {
        Login::Starting { completed, .. } => completed.push((id.to_owned(), success)),
        Login::Waiting { id: expected, .. } if expected == id => finish(s, success),
        _ => (),
    }
}
fn field<'a>(r: &'a Value, key: &str) -> Result<&'a str, &'static str> {
    r[key]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or("授权信息不完整")
}
pub(super) fn official(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| {
            matches!(host, "openai.com" | "chatgpt.com")
                || host.ends_with(".openai.com")
                || host.ends_with(".chatgpt.com")
        })
}
pub(super) fn response(s: &mut State, op: Op, r: &Value) -> Result<(), &'static str> {
    match op {
        Op::Start if r["type"] == "apiKey" => finish(s, true),
        Op::Switch if r["sessions"].is_array() => {
            let sessions = decode(r)?;
            s.account.login = Login::Idle;
            refresh(s, false);
            s.account.sessions = Some(sessions);
            s.toast("已切换工作区");
        }
        Op::Start | Op::Add | Op::Switch => {
            let id = field(r, "loginId")?;
            let (url, code) = match (op, r["type"].as_str()) {
                (Op::Start, Some("chatgptDeviceCode")) => (
                    field(r, "verificationUrl")?,
                    Some(field(r, "userCode")?.to_owned()),
                ),
                (Op::Start, Some("chatgpt")) | (Op::Add | Op::Switch, _) => {
                    (field(r, "authUrl")?, None)
                }
                _ => return Err("授权类型不匹配"),
            };
            let Login::Starting {
                cancel: stop,
                completed,
            } = std::mem::take(&mut s.account.login)
            else {
                return Err("授权已结束");
            };
            if let Some((_, success)) = completed.iter().find(|(key, _)| key == id) {
                finish(s, *success);
                return Ok(());
            }
            let allowed = official(url);
            s.account.login = Login::Waiting {
                id: id.into(),
                url: url.into(),
                code,
                open: allowed && !stop,
                since: std::time::Instant::now(),
            };
            if stop || !allowed {
                cancel(s);
            }
            if !allowed {
                s.toast("授权地址无效，已请求取消登录");
            }
        }
        Op::Cancel => {
            match r["status"].as_str() {
                Some("canceled") => s.toast("已取消登录"),
                Some("notFound") => {
                    s.toast("授权已结束，正在刷新账户");
                    refresh(s, false);
                }
                _ => return Err("取消状态未知"),
            }
            s.account.login = Login::Idle;
        }
        Op::Logout => {
            s.account.login = Login::Idle;
            refresh(s, false);
            s.toast("已退出登录");
        }
        _ => unreachable!(),
    }
    Ok(())
}
pub(super) fn failed(s: &mut State, op: Op) {
    if matches!(op, Op::Start | Op::Add | Op::Switch) {
        s.account.login = Login::Idle;
    }
}
pub(super) fn open(s: &mut State, tx: &mut Tx) {
    if let Login::Waiting { url, .. } = &s.account.login
        && !s.account.pending.contains_key(&Op::Cancel)
        && official(url)
        && tx.open_url(url).is_err()
    {
        s.toast("打开浏览器失败，请在账户页重新打开授权页面");
    }
}
pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Login::Waiting {
        open: pending,
        since,
        ..
    } = &mut s.account.login
    else {
        return false;
    };
    let remaining = std::time::Duration::from_secs(15 * 60).saturating_sub(since.elapsed());
    if remaining.is_zero() {
        if !s.account.pending.contains_key(&Op::Cancel)
            && !s.account.errors.contains_key(&Op::Cancel)
        {
            cancel(s);
            s.toast("授权等待超时，正在取消登录");
            return true;
        }
        return false;
    }
    tx.wake_after(remaining);
    if std::mem::take(pending) {
        open(s, tx);
        return true;
    }
    false
}
