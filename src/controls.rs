#[cfg(test)]
use crate::ChatId;
use crate::{State, chat::Options, config::Config, ui::*};
use rune::{Color, El, FileDialogOptions, Tx, col, el, icon, row};
use rune_theme_opencode::icons as ic;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Overrides {
    pub sandbox: Option<String>,
    pub approval: Option<String>,
    pub reviewer: Option<String>,
    pub profile: Option<String>,
    pub web_search: Option<String>,
    pub verbosity: Option<String>,
    pub roots: Vec<String>,
}
impl Overrides {
    // Web search and verbosity belong to thread config. turn/start.summary controls reasoning only.
    pub fn config(&self) -> Value {
        let mut config = json!({});
        if let Some(search) = &self.web_search {
            config["web_search"] = json!(search);
        }
        if let Some(verbosity) = &self.verbosity {
            config["model_verbosity"] = json!(verbosity);
        }
        config
    }
}
// turn/start overrides persist on the server. Retain the initial policy so clearing
// a field can explicitly restore it, including when queued messages differ.
pub struct AccessPolicy {
    profile: Option<String>,
    sandbox: Value,
    approval: Value,
    reviewer: Value,
    roots: Value,
    pub applied: Overrides,
}
impl AccessPolicy {
    pub fn read(r: &Value) -> Self {
        Self {
            profile: r["activePermissionProfile"]["id"]
                .as_str()
                .map(str::to_owned),
            sandbox: r["sandbox"].clone(),
            approval: r["approvalPolicy"].clone(),
            reviewer: r["approvalsReviewer"].clone(),
            roots: r["runtimeWorkspaceRoots"].clone(),
            applied: Overrides::default(),
        }
    }
    fn access(&self) -> Option<&str> {
        self.profile
            .as_deref()
            .or_else(|| match self.sandbox["type"].as_str()? {
                "workspaceWrite" => Some("workspace-write"),
                "readOnly" => Some("read-only"),
                "dangerFullAccess" => Some("danger-full-access"),
                "externalSandbox" => Some("外部沙箱"),
                _ => None,
            })
    }
    fn restore_removed(&self, params: &mut Value, next: &Overrides) {
        let old = &self.applied;
        if (old.profile.is_some() || old.sandbox.is_some())
            && next.profile.is_none()
            && next.sandbox.is_none()
        {
            if let Some(id) = &self.profile {
                params["permissions"] = json!(id);
            } else {
                params["sandboxPolicy"] = self.sandbox.clone();
            }
        }
        if old.approval.is_some() && next.approval.is_none() {
            params["approvalPolicy"] = self.approval.clone();
        }
        if old.reviewer.is_some() && next.reviewer.is_none() {
            params["approvalsReviewer"] = self.reviewer.clone();
        }
        if !old.roots.is_empty() && next.roots.is_empty() {
            params["runtimeWorkspaceRoots"] = self.roots.clone();
        }
    }
}
pub fn apply(params: &mut Value, options: &Options, policy: Option<&AccessPolicy>, cfg: &Config) {
    let o = &options.controls;
    if let Some(policy) = policy {
        policy.restore_removed(params, o);
    }
    if let Some(profile) = &o.profile {
        params["permissions"] = json!(profile);
    } else if let Some(mode) = &o.sandbox {
        params["sandboxPolicy"] = match mode.as_str() {
            "read-only" => json!({"type":"readOnly","networkAccess":false}),
            "workspace-write" => {
                json!({"type":"workspaceWrite","writableRoots":o.roots,"networkAccess":cfg.values["sandbox_workspace_write"]["network_access"]==true,"excludeTmpdirEnvVar":false,"excludeSlashTmp":false})
            }
            "danger-full-access" => json!({"type":"dangerFullAccess"}),
            _ => return,
        };
    }
    if let Some(approval) = &o.approval {
        params["approvalPolicy"] = json!(approval);
    }
    if let Some(reviewer) = &o.reviewer {
        params["approvalsReviewer"] = json!(reviewer);
    }
    if !o.roots.is_empty() {
        let mut roots = policy
            .and_then(|p| p.roots.as_array())
            .cloned()
            .unwrap_or_default();
        for root in &o.roots {
            if !roots.iter().any(|path| path == root) {
                roots.push(json!(root));
            }
        }
        params["runtimeWorkspaceRoots"] = Value::Array(roots);
    }
}
pub fn open(s: &mut State) {
    if s.config.profiles_cwd.as_ref() != Some(&s.current().workspace.project) {
        crate::config::load_profiles(s);
    }
    s.menu = Some(crate::Menu::Permission);
}
const ACCESS: [(&str, &str, &str, &rune::Icon); 3] = [
    (
        "read-only",
        "只读",
        "仅浏览与分析代码，禁止写入与危险命令",
        &ic::LOCK,
    ),
    (
        "workspace-write",
        "工作区写入",
        "允许在当前项目目录内读写与运行开发命令",
        &ic::FOLDER,
    ),
    (
        "danger-full-access",
        "完全访问",
        "解除沙箱限制，直接访问本机环境",
        &ic::WARNING,
    ),
];
fn mode(s: &State) -> Option<&str> {
    let o = &s.current().input.options.controls;
    o.profile
        .as_deref()
        .or(o.sandbox.as_deref())
        .or_else(|| {
            s.current()
                .session
                .access
                .as_deref()
                .and_then(AccessPolicy::access)
        })
        .or_else(|| s.config.values["default_permissions"].as_str())
        .or_else(|| s.config.values["sandbox_mode"].as_str())
        .map(|v| match v {
            ":workspace" => "workspace-write",
            ":read-only" => "read-only",
            ":danger-full-access" => "danger-full-access",
            _ => v,
        })
}
fn ink(value: &str) -> Color {
    if value == "danger-full-access" {
        Color::srgba(0xffc586ff)
    } else {
        Color::WHITE.alpha(0.9)
    }
}
pub fn trigger(s: &State) -> El {
    let value = mode(s).unwrap_or("默认权限");
    let (name, symbol) = match value {
        "workspace-write" => ("工作区", &ic::SHIELD),
        "read-only" => ("只读", &ic::LOCK),
        "danger-full-access" => ("完全访问", &ic::WARNING),
        _ => {
            let title = s
                .config
                .profiles
                .iter()
                .find(|p| p["id"] == value)
                .and_then(|p| p["description"].as_str())
                .filter(|title| !title.is_empty())
                .unwrap_or(value);
            (title, &ic::SHIELD)
        }
    };
    row()
        .key("permission")
        .role("button")
        .label(name.to_owned())
        .focusable(true)
        .h(30.)
        .px(7.)
        .center_y()
        .gap(5.)
        .radius(9.)
        .hover_fill(Color::WHITE.alpha(0.08))
        .child(icon(symbol, 15.).color(ink(value)))
        .child(
            label(name, 12.5, 540.)
                .color(ink(value))
                .max_w(88.)
                .truncate(),
        )
        .child(icon(&ic::CHEVRON_DOWN, 11.).color(muted()))
        .on_press(open)
}
fn add_root(s: &mut State, tx: &mut Tx) {
    let id = s.sessions.active;
    tx.open_folder(
        FileDialogOptions::new(),
        move |s: &mut State, result, tx| {
            if s.sessions.active == id {
                crate::composer::focus_prompt(s, tx);
            }
            match result {
                Ok(Some(dir)) => {
                    let roots = &mut s.sessions[id].input.options.controls.roots;
                    let path = dir.to_string_lossy().into_owned();
                    if !roots.contains(&path) {
                        roots.push(path);
                    }
                }
                Err(error) => s.notices.report(error.to_string()),
                Ok(None) => (),
            }
        },
    );
}
fn heading(title: &str) -> El {
    label(title, 11., 570.)
        .color(Color::WHITE.alpha(0.62))
        .py(3.)
}
fn segment(
    s: &State,
    key: &'static str,
    title: &str,
    values: &'static [(&str, &str)],
    current: &Option<String>,
) -> El {
    let default = values[0].0.is_empty();
    let selected = current.as_deref().or_else(|| {
        if default {
            Some("")
        } else {
            s.current()
                .session
                .access
                .as_ref()
                .and_then(|policy| match key {
                    "approval_policy" => policy.approval.as_str(),
                    "approvals_reviewer" => policy.reviewer.as_str(),
                    _ => None,
                })
                .or_else(|| s.config.values[key].as_str())
        }
    });
    let active = values
        .iter()
        .position(|&(value, _)| {
            selected == Some(value)
                || (value == "auto_review" && selected == Some("guardian_subagent"))
        })
        .unwrap_or(values.len());
    let names = values.iter().map(|&(_, name)| name).collect::<Vec<_>>();
    let width = match values.len() {
        2 => 188.,
        3 => 228.,
        _ => 236.,
    };
    let mut control = segments(key, &names, active, width).label(title);
    for (i, &(value, _)) in values.iter().enumerate() {
        control = control.segment_key(i, format!("{key}-{value}"));
        if !value.is_empty() && !s.config.permits(key, value) {
            control = control.segment_state(i, rune_kit::State::Disabled);
        }
    }
    let track = segmented(control.on_pick(move |s: &mut State, i, _| {
        let value = values[i].0;
        if !value.is_empty() && !s.config.permits(key, value) {
            return;
        }
        let o = &mut s.sessions.current_mut().input.options.controls;
        let field = match key {
            "approval_policy" => &mut o.approval,
            "approvals_reviewer" => &mut o.reviewer,
            "web_search" => &mut o.web_search,
            "model_verbosity" => &mut o.verbosity,
            _ => unreachable!(),
        };
        *field = (!value.is_empty()).then(|| value.to_owned());
    }));
    row()
        .center_y()
        .w_full()
        .justify_between()
        .child(label(title, 12.5, 500.))
        .child(track)
}
pub fn menu(s: &State) -> El {
    let o = &s.current().input.options.controls;
    let mut panel = popup("permission", rune::Side::Top, rune::Align::Start, 368.)
        .padding(12.)
        .gap(6.)
        .max_h(650.)
        .on_press_within(crate::composer::focus_prompt)
        .child(heading("访问权限"));
    for (value, title, subtitle, symbol) in ACCESS {
        let selected = mode(s) == Some(value);
        let mark = if selected {
            el().size(20., 20.)
                .center()
                .child(icon(&ic::CHECK, 15.).color(accent()))
        } else {
            el().size(20., 20.)
        };
        panel = panel.child(
            option_card(selected)
                .key(format!("access-{value}"))
                .role("button")
                .label(title)
                .focusable(true)
                .child(icon(symbol, 18.).color(ink(value)))
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .gap(3.)
                        .child(label(title, 13.5, 570.).color(ink(value)))
                        .child(label(subtitle, 11.5, 460.).color(muted()).wrap_anywhere()),
                )
                .child(mark)
                .disabled(!s.config.permits("sandbox_mode", value))
                .on_press(move |s: &mut State| {
                    let o = &mut s.sessions.current_mut().input.options.controls;
                    o.profile = None;
                    o.sandbox = Some(value.to_owned());
                }),
        );
    }
    if let Some(error) = &s.config.profiles_error {
        panel = panel.child(
            ghost("重试加载权限集")
                .help(error.clone())
                .on_press(crate::config::load_profiles),
        );
    }
    let mut custom = s
        .config
        .profiles
        .iter()
        .filter_map(|p| {
            let id = p["id"].as_str()?;
            (!id.starts_with(':')).then_some((id, p))
        })
        .peekable();
    if custom.peek().is_some() {
        panel = panel.child(heading("自定义权限集"));
    }
    for (id, p) in custom {
        let title = p["description"]
            .as_str()
            .filter(|v| !v.is_empty())
            .unwrap_or(id);
        let selected = mode(s) == Some(id);
        let id = id.to_owned();
        panel = panel.child(
            action(&ic::SHIELD, title, selected)
                .disabled(p["allowed"] != true)
                .on_press(move |s: &mut State| {
                    let o = &mut s.sessions.current_mut().input.options.controls;
                    o.sandbox = None;
                    o.profile = Some(id.clone());
                }),
        );
    }
    panel = panel
        .child(divider())
        .child(heading("审批与目录"))
        .child(segment(
            s,
            "approval_policy",
            "审批时机",
            &[
                ("untrusted", "不受信任"),
                ("on-request", "按需"),
                ("never", "从不"),
            ],
            &o.approval,
        ))
        .child(segment(
            s,
            "approvals_reviewer",
            "审批方式",
            &[("user", "人工确认"), ("auto_review", "自动审查")],
            &o.reviewer,
        ));
    for (i, path) in o.roots.iter().enumerate() {
        panel = panel.child(
            row()
                .center_y()
                .radius(8.)
                .fill(Color::WHITE.alpha(0.06))
                .px(7.)
                .child(
                    label(path, 12., 490.)
                        .shrink()
                        .truncate()
                        .grow(1.)
                        .help(path.clone()),
                )
                .child(
                    icon_button(&ic::CLOSE_SMALL, "移除目录")
                        .size(24., 24.)
                        .on_press(move |s: &mut State| {
                            s.sessions
                                .current_mut()
                                .input
                                .options
                                .controls
                                .roots
                                .remove(i);
                        }),
                ),
        );
    }
    panel = panel
        .child(
            action(&ic::PLUS, "添加可写目录…", false)
                .h(30.)
                .px(8.)
                .gap(7.)
                .radius(9.)
                .on_press(add_root),
        )
        .child(divider())
        .child(heading("会话偏好"))
        .child(segment(
            s,
            "web_search",
            "联网搜索",
            &[
                ("", "默认"),
                ("disabled", "关闭"),
                ("cached", "缓存"),
                ("live", "在线"),
            ],
            &o.web_search,
        ))
        .child(segment(
            s,
            "model_verbosity",
            "回答详细度",
            &[
                ("", "默认"),
                ("low", "简洁"),
                ("medium", "适中"),
                ("high", "详细"),
            ],
            &o.verbosity,
        ));
    if o != &Overrides::default() {
        panel = panel.child(divider()).child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(heading("当前会话已自定义"))
                .child(ghost("恢复默认").on_press(|s: &mut State| {
                    s.sessions.current_mut().input.options.controls = Overrides::default();
                })),
        );
    }
    panel
}
#[test]
fn access_uses_effective_thread_policy_before_global_defaults() {
    let mut s = State::new();
    s.config
        .read(&json!({"config":{"default_permissions":":read-only"}}));
    assert_eq!(mode(&s), Some("read-only"));
    s.sessions[ChatId(0)].resumed_from(&json!({"sandbox":{"type":"workspaceWrite"}}));
    assert_eq!(mode(&s), Some("workspace-write"));
    s.sessions[ChatId(0)].input.options.controls.profile = Some("custom".into());
    assert_eq!(mode(&s), Some("custom"));
}
#[test]
fn named_profile_excludes_sandbox() {
    let o = Options {
        controls: Overrides {
            profile: Some("safe".into()),
            sandbox: Some("danger-full-access".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut p = json!({});
    apply(&mut p, &o, None, &Config::default());
    assert_eq!(p["permissions"], "safe");
    assert!(p.get("sandboxPolicy").is_none());
}
