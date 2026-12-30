use super::{Op, send};
use crate::State;
use serde_json::{Value, json};

#[derive(Default)]
pub(crate) struct Sandbox {
    pub(crate) status: Option<String>,
    mode: Option<&'static str>,
    pub(crate) result: Option<String>,
}
impl Sandbox {
    pub fn running(&self) -> bool {
        self.mode.is_some()
    }
    pub fn stop(&mut self) {
        self.mode = None;
    }
}
pub(crate) fn refresh(s: &mut State) {
    send(s, Op::Readiness, Value::Null);
}
pub(crate) fn allowed(s: &State, mode: &str) -> bool {
    s.config.requirements["allowedWindowsSandboxImplementations"]
        .as_array()
        .is_none_or(|list| list.iter().any(|v| v == mode))
}
pub(crate) fn start(s: &mut State, mode: &'static str) {
    if !allowed(s, mode) || s.config.windows.running() {
        return;
    }
    s.config.windows.mode = Some(mode);
    s.config.windows.result = None;
    let mut params = json!({"mode":mode});
    if !s.current().workspace.loose {
        params["cwd"] = json!(s.current().workspace.project);
    }
    send(s, Op::Setup, params);
}
pub(super) fn received(s: &mut State, op: Op, r: &Value) -> Result<(), String> {
    if op == Op::Setup {
        if r["started"] != true {
            return Err("沙箱初始化未启动，请重试".into());
        }
    } else {
        let status = r["status"].as_str().ok_or("未收到沙箱状态")?;
        s.config.windows.status = Some(status.into());
    }
    Ok(())
}
pub(super) fn completed(s: &mut State, p: &Value) {
    let Some(mode) = s.config.windows.mode else {
        return;
    };
    if p["mode"] != mode {
        return;
    }
    s.config.requests.pending.remove(&Op::Setup);
    s.config.windows.stop();
    let msg = if p["success"] == true {
        "Windows 沙箱已初始化".to_owned()
    } else {
        format!(
            "沙箱初始化失败，{}",
            p["error"].as_str().unwrap_or("请重试")
        )
    };
    s.config.windows.result = Some(msg.clone());
    s.toast(msg);
    refresh(s);
}
