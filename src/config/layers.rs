use super::{Config, FIELDS, Op, Scope, send};
use crate::State;
use rune::Tx;
use serde_json::{Value, json};
use std::{collections::HashMap, fs, io, path::Path};

#[derive(Default)]
pub(super) struct Layer {
    pub values: Value,
    overrides: Value,
    file: Option<std::path::PathBuf>,
    origins: HashMap<String, String>,
    version: Option<String>,
    disabled: Option<String>,
}

fn same_folder(folder: &str, expected: &Path) -> bool {
    if cfg!(windows) {
        let normalized = |s: &str| {
            s.trim_start_matches(r"\\?\")
                .replace('\\', "/")
                .trim_end_matches('/')
                .to_lowercase()
        };
        normalized(folder) == normalized(&expected.to_string_lossy())
    } else {
        Path::new(folder) == expected
    }
}
fn field<'a>(v: &'a Value, key: &str) -> &'a Value {
    key.split('.').fold(v, |v, part| &v[part])
}
impl Layer {
    pub fn read(r: &Value, root: Option<&Path>) -> Self {
        let config = &r["config"];
        let layers = r["layers"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let folder = root.map(|p| p.join(".codex"));
        let target = layers.iter().find(|l| {
            let name = &l["name"];
            match &folder {
                None => name["type"] == "user" && name["profile"].is_null(),
                Some(folder) => {
                    name["type"] == "project"
                        && name["dotCodexFolder"]
                            .as_str()
                            .is_some_and(|p| same_folder(p, folder))
                }
            }
        });
        let mut values = json!({"sandbox_workspace_write":config["sandbox_workspace_write"]});
        let mut origins = HashMap::new();
        let mut overrides = json!({});
        for key in FIELDS.iter().map(|f| f.key).chain([
            "model_provider",
            "default_permissions",
            "model_catalog_json",
        ]) {
            values[key] = field(config, key).clone();
            if let Some(layer) = target {
                overrides[key] = field(&layer["config"], key).clone();
            }
            let origins_map = &r["origins"];
            let declared = origins_map.get(key).or_else(|| {
                key.split_once('.')
                    .and_then(|(parent, _)| origins_map.get(parent))
            });
            let name = declared.map(|o| &o["name"]).or_else(|| {
                layers
                    .iter()
                    .rev()
                    .find(|l| l["disabledReason"].is_null() && !field(&l["config"], key).is_null())
                    .map(|l| &l["name"])
            });
            if let Some(name) = name
                && let Some(kind) = name["type"].as_str()
            {
                let source = if kind == "user" && name["profile"].is_string() {
                    "profile"
                } else {
                    kind
                };
                origins.insert(key.into(), source.into());
            }
        }
        Self {
            values,
            overrides,
            file: target
                .and_then(|l| l["name"]["file"].as_str())
                .map(Into::into),
            origins,
            version: target
                .and_then(|l| l["version"].as_str())
                .filter(|v| !v.is_empty())
                .map(str::to_owned),
            disabled: target
                .and_then(|l| l["disabledReason"].as_str())
                .map(str::to_owned),
        }
    }
}
impl Config {
    pub fn file(&self) -> Option<std::path::PathBuf> {
        match self.scope {
            Scope::Project => self
                .project_root
                .as_ref()
                .map(|p| p.join(".codex").join("config.toml")),
            Scope::User => self.user_file(),
        }
    }
    pub(super) fn user_file(&self) -> Option<std::path::PathBuf> {
        self.user.file.clone().or_else(|| {
            self.home
                .clone()
                .or_else(|| std::env::var_os("CODEX_HOME").map(std::path::PathBuf::from))
                .or_else(|| std::env::home_dir().map(|p| p.join(".codex")))
                .map(|p| p.join("config.toml"))
        })
    }
    fn layer(&self) -> &Layer {
        match self.scope {
            Scope::User => &self.user,
            Scope::Project => &self.project,
        }
    }
    pub fn explicit_value(&self, key: &str) -> &Value {
        &self.layer().overrides[key]
    }
    fn origin(&self, key: &str) -> &str {
        self.layer()
            .origins
            .get(key)
            .map(String::as_str)
            .unwrap_or("packagedDefaults")
    }
    pub fn source(&self, key: &str) -> &'static str {
        if self.locked(key).is_some() {
            return "管理员锁定";
        }
        match self.origin(key) {
            "user" => "用户全局",
            "profile" => "用户配置集",
            "project" => "项目配置",
            "sessionFlags" => "会话参数",
            "system" => "系统配置",
            _ => "默认",
        }
    }
    fn allowed(&self, key: &str) -> Option<&Vec<Value>> {
        let name = match key {
            "approval_policy" => "allowedApprovalPolicies",
            "sandbox_mode" => "allowedSandboxModes",
            "approvals_reviewer" => "allowedApprovalsReviewers",
            "web_search" => "allowedWebSearchModes",
            _ => return None,
        };
        self.requirements[name].as_array()
    }
    pub fn permits(&self, key: &str, value: &str) -> bool {
        self.allowed(key)
            .is_none_or(|options| options.iter().any(|v| v == value))
    }
    pub fn locked(&self, key: &str) -> Option<String> {
        if matches!(
            self.origin(key),
            "enterpriseManaged"
                | "mdm"
                | "legacyManagedConfigTomlFromFile"
                | "legacyManagedConfigTomlFromMdm"
        ) {
            return Some("此项由管理员配置统一管理".into());
        }
        if let Some(allowed) = self.allowed(key) {
            if allowed.is_empty() {
                return Some("管理员已禁用此项".into());
            }
            if allowed.len() == 1 {
                return Some(format!(
                    "管理员限定为 {}",
                    allowed[0].as_str().unwrap_or("自定义审批规则")
                ));
            }
        }
        if key == "sandbox_workspace_write.network_access"
            && self.requirements["network"]["enabled"] == false
        {
            return Some("管理员已禁用网络访问".into());
        }
        let name = match key {
            "model" => "model",
            "model_reasoning_effort" => "modelReasoningEffort",
            "service_tier" => "serviceTier",
            _ => return None,
        };
        self.requirements["models"]["newThread"][name]
            .as_str()
            .map(|v| format!("管理员指定新会话使用 {v}"))
    }
    pub fn can_edit(&self, s: &State) -> Result<(), &str> {
        if !s.rpc.ready {
            return Err("请先连接 Codex");
        }
        if self.writing || self.requests.busy(Op::Write) {
            return Err("正在保存配置…");
        }
        if self.scope == Scope::Project
            && (s.current().workspace.loose
                || self.project_root.as_ref() != Some(&s.current().workspace.project))
        {
            return Err("项目已切换，请重新读取当前项目配置");
        }
        if self.requests.busy(Op::ProjectRead) && self.scope == Scope::Project
            || self.requests.busy(Op::UserRead) && self.scope == Scope::User
        {
            return Err("正在读取配置…");
        }
        if let Some(reason) = self.layer().disabled.as_deref() {
            return Err(reason);
        }
        if self.layer().version.is_none() {
            return Err("尚未取得配置版本，请刷新配置");
        }
        Ok(())
    }
    pub(super) fn write_params(&self, values: &[(&str, Value)]) -> Result<Value, String> {
        let version = self
            .layer()
            .version
            .as_deref()
            .ok_or("缺少配置版本，请刷新配置")?;
        if let Some(reason) = &self.layer().disabled {
            return Err(reason.clone());
        }
        let mut edits = Vec::new();
        for &(key, ref value) in values {
            if !FIELDS.iter().any(|f| f.key == key) {
                return Err(format!("此配置项只读，{key}"));
            }
            if let Some(reason) = self.locked(key) {
                return Err(reason);
            }
            if !value.is_null() && self.allowed(key).is_some_and(|list| !list.contains(value)) {
                return Err(format!("{key} 的选项受管理员限制"));
            }
            edits.push(json!({"keyPath":key,"value":value,"mergeStrategy":"replace"}));
        }
        let mut params = json!({"edits":edits,"expectedVersion":version,"reloadUserConfig":true});
        if self.scope == Scope::Project {
            let root = self.project_root.as_ref().ok_or("请先选择项目")?;
            params["filePath"] = json!(root.join(".codex").join("config.toml"));
        }
        Ok(params)
    }
}

pub(super) fn refresh(s: &mut State) {
    if s.config.requests.busy(Op::Write) {
        return;
    }
    match s.config.scope {
        Scope::User => send(s, Op::UserRead, json!({"includeLayers":true})),
        Scope::Project => {
            s.config.project = Layer::default();
            s.config.project_root = None;
            if s.current().workspace.loose {
                return;
            }
            let root = s.current().workspace.project.clone();
            s.config.project_root = Some(root.clone());
            send(s, Op::ProjectRead, json!({"includeLayers":true,"cwd":root}));
        }
    }
}
pub(crate) fn select(s: &mut State, scope: Scope) {
    if s.config.writing || s.config.requests.busy(Op::Write) {
        return;
    }
    s.config.scope = scope;
    s.menu = None;
    refresh(s);
}
pub(super) fn received(s: &mut State, op: Op, r: &Value) -> Result<(), String> {
    match op {
        Op::ProjectRead => {
            let root = s.config.project_root.as_deref().ok_or("项目已切换")?;
            if root != s.current().workspace.project || s.current().workspace.loose {
                s.config.project_root = None;
                return Ok(());
            }
            s.config.project = Layer::read(r, Some(root));
        }
        Op::UserRead => {
            s.config.read(r);
            if let Some(waker) = &s.waker {
                s.config.load_catalog(waker.clone());
            }
            if s.menu == Some(crate::Menu::Model) {
                s.refresh_models();
            }
        }
        Op::Write => {
            s.config.writing = false;
            if let Some(message) = r["overriddenMetadata"]["message"].as_str() {
                s.toast(format!("已保存，{message}"));
            } else {
                s.toast("配置已保存");
            }
            refresh(s);
        }
        _ => unreachable!(),
    }
    Ok(())
}
fn create_empty(path: &Path) -> io::Result<()> {
    match fs::File::create_new(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && path.is_file() => Ok(()),
        Err(e) => Err(e),
    }
}
pub(crate) fn agents(s: &mut State, tx: &mut Tx) {
    let file = s.current().workspace.project.join("AGENTS.md");
    if let Err(e) = create_empty(&file) {
        s.notices.report(format!("无法创建 AGENTS.md，{e}"));
        return;
    }
    if let Err(e) = tx.open_path(file) {
        s.notices.report(e.to_string());
    }
}
fn ensure_config(file: &Path) -> io::Result<()> {
    if file.is_file() {
        return Ok(());
    }
    fs::create_dir_all(file.parent().unwrap())?;
    create_empty(file)
}
pub fn open_file(s: &mut State) {
    if let Some(file) = s.config.file() {
        s.config.opening.request(file, |path| {
            ensure_config(&path)?;
            Ok(path)
        });
    }
}
pub fn poll_file(s: &mut State, tx: &mut Tx) -> bool {
    let Some(result) = s.config.opening.take() else {
        return false;
    };
    match result {
        Ok(path) => {
            if let Err(e) = tx.open_path(path) {
                s.notices.report(format!("无法打开配置文件，{e}"));
            }
        }
        Err(e) => s.notices.report(format!("无法访问配置文件，{e}")),
    }
    true
}
pub(crate) fn create_config(s: &mut State) {
    let file = s
        .current()
        .workspace
        .project
        .join(".codex")
        .join("config.toml");
    if let Err(e) = ensure_config(&file) {
        s.notices.report(e.to_string());
        return;
    }
    refresh(s);
}
impl Config {
    pub(crate) fn can_create_project_config(&self, s: &State) -> bool {
        self.scope == Scope::Project
            && self.project_root.as_ref() == Some(&s.current().workspace.project)
            && self.project.version.is_none()
            && self.project.disabled.is_none()
            && s.rpc.ready
            && !self.requests.busy(Op::ProjectRead)
            && self.requests.error(Op::ProjectRead).is_none()
    }
}
