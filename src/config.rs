mod diagnostics;
mod experiments;
mod layers;
mod migration;
mod request;
#[cfg(test)]
mod tests;
mod warnings;
mod windows;

use crate::State;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
};

pub(crate) use diagnostics::{diagnostics_button, feedback};
pub(crate) use experiments::{refresh as refresh_features, toggle};
pub(crate) use layers::{agents, create_config, select};
pub use layers::{open_file, poll_file};
pub(crate) use migration::import_selected;
pub(crate) use request::Op;
pub use request::load_profiles;
pub use request::{Request, disconnect, failed, notify, ready, refresh_settings, response};
use request::{Requests, send};
pub(crate) use windows::{allowed, refresh as refresh_sandbox, start};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    Appearance,
    General,
    Notifications,
    Sessions,
    Browser,
    Tools,
    Fonts,
    Input,
    Models,
    Permissions,
    Agent,
    Profile,
    Account,
    Experiments,
    Diagnostics,
}
impl Tab {
    pub fn title(self) -> &'static str {
        match self {
            Self::Appearance => "外观",
            Self::General => "通用",
            Self::Notifications => "通知",
            Self::Sessions => "会话与任务",
            Self::Browser => "浏览器",
            Self::Tools => "开发工具",
            Self::Fonts => "字体",
            Self::Input => "输入与上下文",
            Self::Models => "模型与推理",
            Self::Permissions => "权限与沙箱",
            Self::Agent => "智能体",
            Self::Profile => "个人资料",
            Self::Account => "账户",
            Self::Experiments => "实验性功能",
            Self::Diagnostics => "诊断与维护",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Control {
    Speed,
    Model,
    Effort,
    Choice(&'static [&'static str]),
    Segments {
        options: &'static [(&'static str, &'static str)],
        default: &'static str,
    },
    Toggle,
    Number,
    Text,
}
pub struct Setting {
    pub tab: Tab,
    pub label: &'static str,
    pub key: &'static str,
    pub control: Control,
}
use Control::*;
pub const FIELDS: &[Setting] = &[
    Setting {
        tab: Tab::Models,
        label: "默认模型",
        key: "model",
        control: Model,
    },
    Setting {
        tab: Tab::Models,
        label: "代码审查模型",
        key: "review_model",
        control: Model,
    },
    Setting {
        tab: Tab::Models,
        label: "推理强度",
        key: "model_reasoning_effort",
        control: Effort,
    },
    Setting {
        tab: Tab::Models,
        label: "默认速度",
        key: "service_tier",
        control: Speed,
    },
    Setting {
        tab: Tab::Models,
        label: "推理摘要",
        key: "model_reasoning_summary",
        control: Choice(&["auto", "concise", "detailed", "none"]),
    },
    Setting {
        tab: Tab::Models,
        label: "回答详细度",
        key: "model_verbosity",
        control: Segments {
            options: &[("low", "简洁"), ("medium", "适中"), ("high", "详细")],
            default: "由当前模型决定",
        },
    },
    Setting {
        tab: Tab::Models,
        label: "模型上下文窗口",
        key: "model_context_window",
        control: Number,
    },
    Setting {
        tab: Tab::Models,
        label: "自动压缩阈值",
        key: "model_auto_compact_token_limit",
        control: Number,
    },
    Setting {
        tab: Tab::Models,
        label: "自动压缩计数范围",
        key: "model_auto_compact_token_limit_scope",
        control: Segments {
            options: &[("total", "全部"), ("body_after_prefix", "正文")],
            default: "由 Codex 决定",
        },
    },
    Setting {
        tab: Tab::Permissions,
        label: "沙箱模式",
        key: "sandbox_mode",
        control: Segments {
            options: &[
                ("read-only", "只读"),
                ("workspace-write", "工作区"),
                ("danger-full-access", "完全访问"),
            ],
            default: "按项目受信任状态和权限集决定",
        },
    },
    Setting {
        tab: Tab::Permissions,
        label: "审批策略",
        key: "approval_policy",
        control: Segments {
            options: &[
                ("untrusted", "不受信任"),
                ("on-request", "按需"),
                ("never", "从不"),
            ],
            default: "按项目受信任状态和权限集决定",
        },
    },
    Setting {
        tab: Tab::Permissions,
        label: "审批人",
        key: "approvals_reviewer",
        control: Segments {
            options: &[
                ("user", "用户"),
                ("auto_review", "自动"),
                ("guardian_subagent", "Guardian"),
            ],
            default: "由 Codex 按账户和会话决定",
        },
    },
    Setting {
        tab: Tab::Permissions,
        label: "工作区写入时允许联网",
        key: "sandbox_workspace_write.network_access",
        control: Toggle,
    },
    Setting {
        tab: Tab::Agent,
        label: "网络搜索",
        key: "web_search",
        control: Choice(&["disabled", "cached", "indexed", "live"]),
    },
    Setting {
        tab: Tab::Agent,
        label: "项目指令最大字节数",
        key: "project_doc_max_bytes",
        control: Number,
    },
    Setting {
        tab: Tab::Agent,
        label: "工具输出 Token 上限",
        key: "tool_output_token_limit",
        control: Number,
    },
    Setting {
        tab: Tab::Agent,
        label: "开发者指令",
        key: "developer_instructions",
        control: Text,
    },
];

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    User,
    Project,
}

#[derive(Default)]
pub struct Config {
    // Chat and the model picker use global defaults. Project editing has its own snapshot.
    pub values: Value,
    pub home: Option<PathBuf>,
    pub opening: rune::Latest<std::io::Result<PathBuf>>,
    pub models: Vec<Value>,
    catalog_limits: CatalogLimits,
    catalog: Option<rune::Latest<std::io::Result<CatalogLimits>>>,
    pub collaboration: bool,
    pub requirements: Value,
    pub writing: bool,
    user: layers::Layer,
    project: layers::Layer,
    pub scope: Scope,
    pub project_root: Option<PathBuf>,
    pub profiles: Vec<Value>,
    pub profiles_cwd: Option<PathBuf>,
    pub profiles_loading: bool,
    pub profiles_error: Option<String>,
    pub(crate) requests: Requests,
    pub(crate) windows: windows::Sandbox,
    pub(crate) experiments: experiments::Catalog,
    pub(crate) migration: migration::Migration,
    pub(crate) diagnostics: diagnostics::Maintenance,
    warnings: VecDeque<String>,
    pub accent_input: rune::TextEdit,
}

#[derive(Clone, Copy, Default)]
struct ModelLimits {
    auto_compact: Option<u64>,
    context_window: Option<u64>,
}

type CatalogLimits = HashMap<String, ModelLimits>;

fn read_limits(path: PathBuf) -> std::io::Result<CatalogLimits> {
    #[derive(serde::Deserialize)]
    struct Catalog {
        models: Vec<Model>,
    }
    #[derive(serde::Deserialize)]
    struct Model {
        slug: String,
        auto_compact_token_limit: Option<u64>,
        context_window: Option<u64>,
    }
    let catalog: Catalog = serde_json::from_slice(&std::fs::read(path)?)?;
    Ok(catalog
        .models
        .into_iter()
        .filter_map(|model| {
            let limits = ModelLimits {
                auto_compact: model.auto_compact_token_limit.filter(|&n| n > 0),
                context_window: model.context_window.filter(|&n| n > 0),
            };
            (limits.auto_compact.is_some() || limits.context_window.is_some())
                .then_some((model.slug, limits))
        })
        .collect())
}

pub fn poll_catalog(s: &mut State) -> bool {
    let Some(job) = &s.config.catalog else {
        return false;
    };
    let Some(result) = job.take() else {
        return false;
    };
    s.config.catalog = None;
    match result {
        Ok(limits) => s.config.catalog_limits = limits,
        Err(error) => warnings::push(s, format!("无法读取模型目录，{error}")),
    }
    true
}

impl Config {
    pub fn read(&mut self, response: &Value) {
        self.user = layers::Layer::read(response, None);
        self.values = self.user.values.clone();
    }

    fn load_catalog(&mut self, waker: rune::Waker) {
        self.catalog = None;
        self.catalog_limits.clear();
        let Some(path) = self.values["model_catalog_json"]
            .as_str()
            .filter(|v| !v.is_empty())
        else {
            return;
        };
        let mut path = PathBuf::from(path);
        if path.is_relative() {
            let Some(file) = self.user_file() else { return };
            path = file.with_file_name(path);
        }
        let job = rune::Latest::new(waker);
        job.request(path, read_limits);
        self.catalog = Some(job);
    }

    pub fn context_window(&self, model: &str, usage: &crate::chat::TokenUsage) -> Option<u64> {
        let positive = |value: &Value| value.as_u64().filter(|limit| *limit > 0);
        usage
            .context_window
            .or_else(|| positive(&self.values["model_context_window"]))
            .or_else(|| {
                let metadata = self.model(model);
                positive(&metadata["context_window"])
                    .or_else(|| positive(&metadata["contextWindow"]))
                    .or_else(|| {
                        self.catalog_limits
                            .get(model)
                            .and_then(|limits| limits.context_window)
                    })
                    .or_else(|| {
                        self.catalog_limits
                            .get(metadata["model"].as_str()?)
                            .and_then(|limits| limits.context_window)
                    })
            })
    }

    pub fn auto_compact_limit(&self, model: &str, usage: &crate::chat::TokenUsage) -> Option<u64> {
        let positive = |value: &Value| value.as_u64().filter(|limit| *limit > 0);
        positive(&self.values["model_auto_compact_token_limit"])
            .or(usage.auto_compact_limit)
            .or_else(|| {
                let metadata = self.model(model);
                positive(&metadata["auto_compact_token_limit"])
                    .or_else(|| positive(&metadata["autoCompactTokenLimit"]))
                    .or_else(|| {
                        self.catalog_limits
                            .get(model)
                            .and_then(|limits| limits.auto_compact)
                    })
                    .or_else(|| {
                        self.catalog_limits
                            .get(metadata["model"].as_str()?)
                            .and_then(|limits| limits.auto_compact)
                    })
            })
    }

    pub fn value(&self, key: &str) -> &Value {
        match self.scope {
            Scope::User => &self.values[key],
            Scope::Project => &self.project.values[key],
        }
    }

    pub fn default_model(&self) -> &str {
        self.values["model"]
            .as_str()
            .or_else(|| self.models_default())
            .unwrap_or("")
    }

    fn models_default(&self) -> Option<&str> {
        self.models
            .iter()
            .find(|model| model["isDefault"] == true)?
            .get("model")?
            .as_str()
    }

    pub fn model(&self, name: &str) -> &Value {
        self.models
            .iter()
            .find(|model| model["model"] == name || model["id"] == name)
            .unwrap_or(&Value::Null)
    }

    pub fn names(&self) -> Vec<String> {
        let mut names = self
            .models
            .iter()
            .filter_map(|model| model["model"].as_str().map(str::to_owned))
            .collect::<Vec<_>>();
        for key in ["model", "review_model"] {
            if let Some(name) = self.values[key].as_str()
                && !names.iter().any(|item| item == name)
            {
                names.insert(0, name.to_owned());
            }
        }
        names
    }

    pub fn efforts(&self, name: &str) -> Vec<String> {
        self.model(name)["supportedReasoningEfforts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|effort| effort["reasoningEffort"].as_str().map(str::to_owned))
            .collect()
    }
}

impl State {
    pub fn detect_agent_config(&mut self) {
        if !self.rpc.ready {
            self.toast("请先连接 Codex");
            return;
        }
        let mut params = json!({"includeHome":true});
        if !self.current().workspace.loose {
            params["cwds"] = json!([self.current().workspace.project]);
        }
        self.config.migration.items.clear();
        self.config.migration.selected.clear();
        self.config.migration.result.clear();
        self.config.migration.source.clear();
        send(self, Op::Detect, params);
    }

    pub fn write_setting(&mut self, index: usize, value: Value) {
        self.write_settings(&[(FIELDS[index].key, value)]);
    }
    pub fn write_settings(&mut self, values: &[(&str, Value)]) {
        if let Err(error) = self.config.can_edit(self) {
            self.notices.report(error.to_owned());
            return;
        }
        match self.config.write_params(values) {
            Ok(params) => {
                self.menu = None;
                self.config.writing = true;
                send(self, Op::Write, params);
            }
            Err(error) => self.notices.report(error),
        }
    }
}
