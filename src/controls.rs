use crate::{State, chat::Options, config::Config, ui::*};
use rune::{El, FileDialogOptions, ScrollSpec, Tx};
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
pub fn apply(params: &mut Value, options: &Options, cfg: &Config) {
    let o = &options.controls;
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
        params["runtimeWorkspaceRoots"] = json!(o.roots);
    }
}
pub fn open(s: &mut State) {
    if s.config.profiles_cwd.as_ref() != Some(&s.current().project) {
        crate::config::load_profiles(s);
    }
    s.menu = Some(crate::Menu::Permission);
}
pub fn trigger(s: &State) -> El {
    let o = &s.current().options.controls;
    let mode = o
        .sandbox
        .as_deref()
        .or_else(|| s.config.values["sandbox_mode"].as_str());
    let label = o.profile.as_deref().unwrap_or(match mode {
        Some("workspace-write") => "工作区写入",
        Some("danger-full-access") => "完全访问",
        Some("read-only") => "只读",
        _ => "权限设置",
    });
    button(label).key("permission").on_press(open)
}
fn add_root(s: &mut State, tx: &mut Tx) {
    let id = s.active;
    tx.open_folder(
        FileDialogOptions::new(),
        move |s: &mut State, result, _| match result {
            Ok(Some(dir)) => {
                let roots = &mut s.chats[id].options.controls.roots;
                let path = dir.to_string_lossy().into_owned();
                if !roots.contains(&path) {
                    roots.push(path);
                }
            }
            Err(error) => s.error = Some(error.to_string()),
            Ok(None) => (),
        },
    );
}
pub fn menu(s: &State) -> El {
    let mut panel = popup("permission", rune::Side::Top, rune::Align::Start, 338.)
        .on_press_within(crate::composer::focus_prompt)
        .max_h(430.)
        .scroll(ScrollSpec::default());
    let controls = &s.current().options.controls;
    for (key, title, names, values, current) in [
        (
            "sandbox_mode",
            "沙箱",
            &["只读", "工作区", "完全访问"][..],
            &["read-only", "workspace-write", "danger-full-access"][..],
            &controls.sandbox,
        ),
        (
            "approval_policy",
            "审批",
            &["不受信任", "按需", "从不"][..],
            &["untrusted", "on-request", "never"][..],
            &controls.approval,
        ),
        (
            "approvals_reviewer",
            "审批人",
            &["用户", "自动审查"][..],
            &["user", "auto_review"][..],
            &controls.reviewer,
        ),
        (
            "web_search",
            "搜索",
            &["关闭", "缓存", "在线"][..],
            &["disabled", "cached", "live"][..],
            &controls.web_search,
        ),
        (
            "model_verbosity",
            "详细度",
            &["简洁", "适中", "详细"][..],
            &["low", "medium", "high"][..],
            &controls.verbosity,
        ),
    ] {
        let current = current.as_deref().or_else(|| s.config.values[key].as_str());
        let mut line = rune::row()
            .center_y()
            .w_full()
            .gap(3.)
            .child(label(title, 12., 500.).w(46.));
        for (n, &value) in names.iter().zip(values) {
            let selected =
                current == Some(value) && (key != "sandbox_mode" || controls.profile.is_none());
            let mut choice = button(*n).disabled(!s.config.permits(key, value));
            if key == "sandbox_mode" {
                choice = choice.key(format!("access-{value}"));
            }
            if selected {
                choice = choice.fill(accent().alpha(0.18));
            }
            line = line.child(choice.on_press(move |s: &mut State| {
                let o = &mut s.chats[s.active].options.controls;
                let next = Some(value.to_owned());
                match key {
                    "sandbox_mode" => {
                        o.profile = None;
                        o.sandbox = next;
                    }
                    "approval_policy" => o.approval = next,
                    "approvals_reviewer" => o.reviewer = next,
                    "web_search" => o.web_search = next,
                    _ => o.verbosity = next,
                }
            }));
        }
        panel = panel.child(line);
    }
    if s.config.profiles_loading {
        panel = panel.child(label("正在加载权限配置集…", 12., 480.));
    }
    if let Some(error) = &s.config.profiles_error {
        panel = panel.child(
            button("重试加载权限配置集")
                .help(error.clone())
                .on_press(crate::config::load_profiles),
        );
    }
    for profile in &s.config.profiles {
        let id = profile["id"].as_str().unwrap().to_owned();
        let name = profile["description"].as_str().unwrap_or(&id);
        panel = panel.child(
            action(
                &rune_theme_opencode::icons::SHIELD,
                name,
                controls.profile.as_ref() == Some(&id),
            )
            .disabled(profile["allowed"] != true)
            .on_press(move |s: &mut State| {
                let o = &mut s.chats[s.active].options.controls;
                o.sandbox = None;
                o.profile = Some(id.clone());
            }),
        );
    }
    for (index, path) in controls.roots.iter().enumerate() {
        panel = panel.child(
            button(format!("移除 · {path}")).on_press(move |s: &mut State| {
                s.chats[s.active].options.controls.roots.remove(index);
            }),
        );
    }
    panel
        .child(button("添加工作区目录…").on_press(add_root))
        .child(button("恢复默认权限").on_press(|s: &mut State| {
            s.chats[s.active].options.controls = Overrides::default();
            s.menu = None;
        }))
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
    apply(&mut p, &o, &Config::default());
    assert_eq!(p["permissions"], "safe");
    assert!(p.get("sandboxPolicy").is_none());
}
