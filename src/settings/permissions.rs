use super::{bar, note, title};
use crate::State;
use crate::config::{Op, allowed, refresh_sandbox, start};
use rune::El;
use serde_json::Value;
pub fn sandbox(s: &State) -> El {
    let c = &s.config;
    let ws = &c.windows;
    let (status, status_tone) = if !s.rpc.ready {
        ("Codex 未连接", crate::ui::Tone::Danger)
    } else if ws.running() {
        ("正在初始化，请完成系统授权…", crate::ui::Tone::Warning)
    } else if c.requests.busy(Op::Readiness) {
        ("正在检查…", crate::ui::Tone::Warning)
    } else {
        match ws.status.as_deref() {
            Some("ready") => ("已就绪", crate::ui::Tone::Success),
            Some("notConfigured") => ("尚未配置", crate::ui::Tone::Warning),
            Some("updateRequired") => ("需要更新", crate::ui::Tone::Warning),
            _ => ("状态未知", crate::ui::Tone::Neutral),
        }
    };
    let mut panel = crate::ui::section_card().child(
        bar()
            .child(title("Windows 沙箱"))
            .child(crate::ui::badge(status, status_tone))
            .child(rune::el().grow(1.))
            .child(
                crate::ui::secondary("检查状态")
                    .h(28.)
                    .px(10.)
                    .disabled(!s.rpc.ready || c.requests.busy(Op::Readiness))
                    .on_press(refresh_sandbox),
            ),
    );
    for msg in [
        ws.result.as_deref(),
        c.requests.error(Op::Readiness),
        c.requests.error(Op::Setup),
    ]
    .into_iter()
    .flatten()
    {
        panel = panel.child(note(msg));
    }
    if let Some(modes) = c.requirements["allowedWindowsSandboxImplementations"].as_array() {
        let names = modes
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("、");
        if names.is_empty() {
            panel = panel.child(crate::ui::badge(
                "管理员已禁用 Windows 沙箱",
                crate::ui::Tone::Danger,
            ));
        } else {
            panel = panel.child(crate::ui::kv_text("管理员允许的实现", names));
        }
    }
    if s.rpc.ready
        && !ws.running()
        && ws.status.as_deref() != Some("ready")
        && !c.requests.busy(Op::Readiness)
    {
        let mut actions = bar();
        for (mode, name) in [
            ("elevated", "管理员初始化"),
            ("unelevated", "普通用户初始化"),
        ] {
            if allowed(s, mode) {
                let btn = if mode == "elevated" {
                    crate::ui::primary(name)
                } else {
                    crate::ui::secondary(name)
                };
                actions = actions.child(
                    btn.h(30.)
                        .key(format!("sandbox-{mode}"))
                        .on_press(move |s: &mut State| start(s, mode)),
                );
            }
        }
        panel = panel.child(actions);
        if !allowed(s, "elevated") && !allowed(s, "unelevated") && allowed(s, "mxc") {
            panel = panel.child(note("仅允许 MXC，请联系管理员完成配置"));
        }
    }
    panel
}
