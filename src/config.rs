use crate::{State, rpc::Request};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    Appearance,
    Fonts,
    Input,
    Models,
    Permissions,
    Agent,
    Profile,
}
impl Tab {
    pub fn title(self) -> &'static str {
        match self {
            Self::Appearance => "外观",
            Self::Fonts => "字体",
            Self::Input => "输入与上下文",
            Self::Models => "模型与推理",
            Self::Permissions => "权限与沙箱",
            Self::Agent => "智能体",
            Self::Profile => "个人资料",
        }
    }
}
#[derive(Clone, Copy)]
pub enum Control {
    Speed,
    Model,
    Effort,
    Choice(&'static [&'static str]),
    Toggle,
    Number,
    Text,
}
pub struct Setting(pub Tab, pub &'static str, pub &'static str, pub Control);
use Control::*;
pub const FIELDS: &[Setting] = &[
    Setting(Tab::Models, "默认模型", "model", Model),
    Setting(Tab::Models, "代码审查模型", "review_model", Model),
    Setting(Tab::Models, "推理强度", "model_reasoning_effort", Effort),
    Setting(Tab::Models, "默认速度", "service_tier", Control::Speed),
    Setting(
        Tab::Models,
        "推理摘要",
        "model_reasoning_summary",
        Choice(&["auto", "concise", "detailed", "none"]),
    ),
    Setting(
        Tab::Models,
        "回答详细程度",
        "model_verbosity",
        Choice(&["low", "medium", "high"]),
    ),
    Setting(
        Tab::Models,
        "模型上下文窗口",
        "model_context_window",
        Number,
    ),
    Setting(
        Tab::Models,
        "自动压缩阈值",
        "model_auto_compact_token_limit",
        Number,
    ),
    Setting(
        Tab::Models,
        "自动压缩计数范围",
        "model_auto_compact_token_limit_scope",
        Choice(&["total", "body_after_prefix"]),
    ),
    Setting(
        Tab::Permissions,
        "沙箱模式",
        "sandbox_mode",
        Choice(&["read-only", "workspace-write", "danger-full-access"]),
    ),
    Setting(
        Tab::Permissions,
        "审批策略",
        "approval_policy",
        Choice(&["untrusted", "on-request", "never"]),
    ),
    Setting(
        Tab::Permissions,
        "审批人",
        "approvals_reviewer",
        Choice(&["user", "auto_review"]),
    ),
    Setting(
        Tab::Permissions,
        "工作区写入时允许联网",
        "sandbox_workspace_write.network_access",
        Toggle,
    ),
    Setting(
        Tab::Agent,
        "网络搜索",
        "web_search",
        Choice(&["disabled", "cached", "indexed", "live"]),
    ),
    Setting(
        Tab::Agent,
        "个性",
        "personality",
        Choice(&["none", "friendly", "pragmatic"]),
    ),
    Setting(
        Tab::Agent,
        "项目指令最大字节数",
        "project_doc_max_bytes",
        Number,
    ),
    Setting(
        Tab::Agent,
        "工具输出 Token 上限",
        "tool_output_token_limit",
        Number,
    ),
    Setting(Tab::Agent, "开发者指令", "developer_instructions", Text),
];

#[derive(Default)]
pub struct Config {
    pub values: Value,
    version: Option<String>,
    pub writing: bool,
    pub models: Vec<Value>,
}
impl Config {
    pub fn read(&mut self, response: &Value) {
        self.version = response["layers"]
            .as_array()
            .and_then(|layers| {
                layers.iter().find(|layer| {
                    layer["name"]["type"] == "user" && layer["name"]["profile"].is_null()
                })
            })
            .and_then(|l| l["version"].as_str())
            .map(str::to_owned);
        let config = &response["config"];
        self.values = json!({"model_provider":config["model_provider"]});
        for Setting(_, _, key, _) in FIELDS {
            self.values[*key] = key.split('.').fold(config, |v, k| &v[k]).clone();
        }
    }
    fn batch(&self, values: &[(&str, Value)]) -> Result<Value, String> {
        let version = self
            .version
            .as_ref()
            .ok_or("尚未读取用户配置版本，请刷新配置。")?;
        let edits = values
            .iter()
            .map(|(key, value)| {
                assert!(FIELDS.iter().any(|f| f.2 == *key));
                json!({"keyPath":key,"value":value,"mergeStrategy":"replace"})
            })
            .collect::<Vec<_>>();
        Ok(json!({"expectedVersion":version,"reloadUserConfig":true,"edits":edits}))
    }
    pub fn default_model(&self) -> &str {
        self.values["model"]
            .as_str()
            .or_else(|| {
                self.models
                    .iter()
                    .find(|m| m["isDefault"] == true)?
                    .get("model")?
                    .as_str()
            })
            .unwrap_or("")
    }
    pub fn model(&self, name: &str) -> &Value {
        self.models
            .iter()
            .find(|m| m["model"] == name || m["id"] == name)
            .unwrap_or(&Value::Null)
    }
    pub fn names(&self) -> Vec<String> {
        let mut names = self
            .models
            .iter()
            .filter_map(|m| m["model"].as_str().map(str::to_owned))
            .collect::<Vec<_>>();
        for key in ["model", "review_model"] {
            if let Some(name) = self.values[key].as_str()
                && !names.iter().any(|n| n == name)
            {
                names.insert(0, name.into());
            }
        }
        names
    }
    pub fn efforts(&self, name: &str) -> Vec<String> {
        self.model(name)["supportedReasoningEfforts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e["reasoningEffort"].as_str().map(str::to_owned))
            .collect()
    }
}
impl State {
    pub fn write_setting(&mut self, index: usize, value: Value) {
        self.write_settings(&[(FIELDS[index].2, value)]);
    }
    pub fn write_settings(&mut self, values: &[(&str, Value)]) {
        if self.config.writing {
            self.error = Some("上一次配置正在保存，请稍后重试。".into());
            return;
        }
        match self.config.batch(values) {
            Err(e) => self.error = Some(e),
            Ok(params) => {
                self.menu = None;
                self.config.writing = true;
                self.request(Request::Write, params);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_edits_are_versioned_and_provider_is_read_only() {
        let mut cfg = Config::default();
        cfg.read(&json!({
            "layers":[{"name":{"type":"user"},"version":"abc"}],
            "config":{"model_provider":"external","model_providers":{"external":{}},"model":"m"}
        }));
        assert_eq!(cfg.values["model_provider"], "external");
        assert!(cfg.values.get("model_providers").is_none());
        for field in FIELDS {
            let request = cfg.batch(&[(field.2, Value::Null)]).unwrap();
            assert_eq!(request["expectedVersion"], "abc");
            assert!(!request.to_string().contains("provider"));
        }
    }
}
