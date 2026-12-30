use super::{diagnostics, experiments, layers, migration, warnings, windows};
use crate::{State, rpc};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Op {
    UserRead,
    ProjectRead,
    Write,
    Requirements,
    Profiles,
    Readiness,
    Setup,
    Features,
    SetFeature,
    Detect,
    Import,
    Diagnostics,
    Save,
    Upload,
}

#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub(super) op: Op,
    pub(super) serial: u64,
}
impl Request {
    pub fn method(self) -> &'static str {
        match self.op {
            Op::UserRead | Op::ProjectRead => "config/read",
            Op::Write => "config/batchWrite",
            Op::Requirements => "configRequirements/read",
            Op::Profiles => "permissionProfile/list",
            Op::Readiness => "windowsSandbox/readiness",
            Op::Setup => "windowsSandbox/setupStart",
            Op::Features => "experimentalFeature/list",
            Op::SetFeature => "experimentalFeature/enablement/set",
            Op::Detect => "externalAgentConfig/detect",
            Op::Import => "externalAgentConfig/import",
            Op::Diagnostics => "server/diagnostics",
            Op::Save => "feedback/save",
            Op::Upload => "feedback/upload",
        }
    }
}
#[derive(Default)]
pub(crate) struct Requests {
    serial: u64,
    pub(super) pending: HashMap<Op, u64>,
    errors: HashMap<Op, String>,
    cursors: HashMap<Op, HashSet<String>>,
}
impl Requests {
    pub fn busy(&self, op: Op) -> bool {
        self.pending.contains_key(&op)
    }
    pub fn error(&self, op: Op) -> Option<&str> {
        self.errors.get(&op).map(String::as_str)
    }
    fn accept(&mut self, req: Request) -> bool {
        if self.pending.get(&req.op) != Some(&req.serial) {
            return false;
        }
        self.pending.remove(&req.op);
        true
    }
}
pub(super) fn send(s: &mut State, op: Op, params: Value) {
    if !s.rpc.ready {
        problem(s, op, "请先连接 Codex".into());
        return;
    }
    let requests = &mut s.config.requests;
    if params["cursor"].is_null() {
        requests.cursors.remove(&op);
    }
    requests.errors.remove(&op);
    requests.serial += 1;
    let serial = requests.serial;
    requests.pending.insert(op, serial);
    s.request(rpc::Request::Settings(Request { op, serial }), params);
}
pub fn ready(s: &mut State) {
    refresh_settings(s);
    experiments::refresh(s);
    load_profiles(s);
}
pub fn disconnect(s: &mut State) {
    let old = std::mem::take(&mut s.config);
    s.config.requests.serial = old.requests.serial;
    s.config.warnings = old.warnings;
    s.config.diagnostics = old.diagnostics;
    s.config.diagnostics.interrupted();
    s.config.accent_input = old.accent_input;
    if old.migration.busy()
        || old.windows.running()
        || old.writing
        || old.requests.busy(Op::Upload)
        || old.requests.busy(Op::Save)
    {
        warnings::push(s, "连接中断，请核对上次操作结果后再重试".into());
    }
}
pub fn refresh_settings(s: &mut State) {
    if !s.rpc.ready {
        s.toast("请先连接 Codex");
        return;
    }
    send(s, Op::Requirements, Value::Null);
    layers::refresh(s);
    if cfg!(windows) {
        windows::refresh(s);
    }
}
pub fn load_profiles(s: &mut State) {
    let root = s.current().workspace.project.clone();
    let cfg = &mut s.config;
    if cfg.profiles_loading && cfg.profiles_cwd.as_ref() == Some(&root) {
        return;
    }
    cfg.profiles.clear();
    cfg.profiles_loading = true;
    cfg.profiles_error = None;
    cfg.profiles_cwd = Some(root.clone());
    send(s, Op::Profiles, json!({"cwd":root,"limit":100}));
}
fn page(s: &mut State, op: Op, r: &Value) -> Result<(), String> {
    let rows = r["data"].as_array().ok_or("列表响应缺少 data")?;
    let mut params = json!({"limit":100});
    if op == Op::Profiles {
        s.config.profiles_loading = false;
        if s.config.profiles_cwd.as_ref() != Some(&s.current().workspace.project) {
            s.config.profiles.clear();
            s.config.profiles_cwd = None;
            return Ok(());
        }
        params["cwd"] = json!(s.current().workspace.project);
        for row in rows {
            if !row["id"].is_string() || !row["allowed"].is_boolean() {
                return Err("无效的权限配置集".into());
            }
            s.config.profiles.push(row.clone());
        }
    } else {
        s.config.experiments.append(rows)?;
    }
    if let Some(cursor) = r["nextCursor"].as_str() {
        if !s
            .config
            .requests
            .cursors
            .entry(op)
            .or_default()
            .insert(cursor.into())
        {
            return Err("服务器重复返回同一页，请刷新列表".into());
        }
        params["cursor"] = json!(cursor);
        if op == Op::Profiles {
            s.config.profiles_loading = true;
        }
        send(s, op, params);
    }
    Ok(())
}
fn problem(s: &mut State, op: Op, message: String) {
    s.config.requests.errors.insert(op, message.clone());
    match op {
        Op::Write => {
            s.config.writing = false;
            s.notices.report(format!("配置保存失败，{message}"));
            if s.rpc.ready {
                layers::refresh(s);
            }
        }
        Op::Profiles => {
            s.config.profiles_loading = false;
            s.config.profiles_error = Some(message);
        }
        Op::Setup => s.config.windows.stop(),
        Op::Import => migration::failed(s),
        Op::Detect => (),
        Op::UserRead | Op::ProjectRead | Op::Requirements => {
            s.toast(format!("配置读取失败，{message}"))
        }
        _ => (),
    }
}
pub fn failed(s: &mut State, req: Request, error: &Value) {
    if s.config.requests.accept(req) {
        problem(
            s,
            req.op,
            error["message"]
                .as_str()
                .unwrap_or("请求失败，请重试")
                .to_owned(),
        );
    }
}
pub fn response(s: &mut State, req: Request, r: &Value) {
    if !s.config.requests.accept(req) {
        return;
    }
    let result = match req.op {
        Op::Write | Op::UserRead | Op::ProjectRead => layers::received(s, req.op, r),
        Op::Requirements => {
            s.config.requirements = r["requirements"].clone();
            Ok(())
        }
        Op::Profiles | Op::Features => page(s, req.op, r),
        Op::Readiness | Op::Setup => windows::received(s, req.op, r),
        Op::SetFeature => experiments::updated(s, r),
        Op::Detect | Op::Import => migration::received(s, req.op, r),
        Op::Diagnostics | Op::Upload | Op::Save => diagnostics::received(s, req.op, r),
    };
    if let Err(error) = result {
        problem(s, req.op, error);
    }
}
pub fn notify(s: &mut State, method: &str, p: &Value) {
    match method {
        "windowsSandbox/setupCompleted" => windows::completed(s, p),
        "externalAgentConfig/import/progress" | "externalAgentConfig/import/completed" => {
            migration::progress(s, p, method.ends_with("completed"))
        }
        _ => warnings::notify(s, method, p),
    }
}
