use super::*;
use rune::{Color, col, row};
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Hooks {
    entries: Vec<Value>,
    selected: Option<usize>,
    runs: VecDeque<Value>,
    history: bool,
    recent: Vec<usize>,
}
impl Hooks {
    pub(super) fn reset(&mut self) {
        self.entries.clear();
        self.recent.clear();
        self.selected = None;
        self.history = false;
    }
    fn update(&mut self, thread: Option<&str>) {
        self.recent = self
            .runs
            .iter()
            .enumerate()
            .filter(|(_, p)| p["threadId"].as_str() == thread)
            .map(|(i, _)| i)
            .collect();
    }
    fn run(&self, i: usize) -> &Value {
        &self.runs[self.recent[i]]["run"]
    }
    fn latest(&self, hook: &Value) -> Option<&Value> {
        self.recent
            .iter()
            .map(|&i| &self.runs[i]["run"])
            .find(|run| {
                [
                    "eventName",
                    "handlerType",
                    "sourcePath",
                    "displayOrder",
                    "source",
                ]
                .iter()
                .all(|&k| run[k] == hook[k])
            })
    }
}
pub(super) fn load(s: &mut State) {
    s.hub.hooks.selected = None;
    s.hub.hooks.update(s.hub.thread.as_deref());
    let params = match loaded(s) {
        Some(thread) => json!({"threadId":thread}),
        None => json!({"cwds":cwds(s)}),
    };
    send(s, Op::Hooks, params);
}
pub(super) fn response(s: &mut State, r: &Value) {
    s.hub.hooks.entries.clear();
    s.hub.hooks.selected = None;
    for group in list(&r["data"]) {
        problems(s, &group["errors"], "path");
        for warning in list(&group["warnings"]) {
            s.hub.warn(string(warning));
        }
        s.hub.hooks.entries.extend_from_slice(list(&group["hooks"]));
    }
}
pub(super) fn notify(s: &mut State, p: &Value) {
    let hooks = &mut s.hub.hooks;
    let selected = hooks
        .selected
        .filter(|_| hooks.history)
        .map(|i| hooks.run(i)["id"].clone());
    if let Some(i) = hooks
        .runs
        .iter()
        .position(|e| e["threadId"] == p["threadId"] && e["run"]["id"] == p["run"]["id"])
    {
        if hooks.runs[i]["run"]["status"] != "running" && p["run"]["status"] == "running" {
            return;
        }
        hooks.runs.remove(i);
    }
    hooks.runs.push_front(p.clone());
    hooks.runs.truncate(256);
    hooks.update(s.hub.thread.as_deref());
    if let Some(id) = selected {
        hooks.selected = hooks
            .recent
            .iter()
            .position(|&i| hooks.runs[i]["run"]["id"] == id);
    }
    if s.hub.tab == Tab::Hooks {
        s.hub.revision += 1;
    }
}
fn run_status(run: &Value) -> (&'static str, ui::Tone) {
    match string(&run["status"]) {
        "running" => ("执行中", ui::Tone::Accent),
        "completed" => ("已完成", ui::Tone::Success),
        "blocked" => ("已阻止", ui::Tone::Danger),
        "failed" => ("执行失败", ui::Tone::Danger),
        "stopped" => ("已停止", ui::Tone::Warning),
        _ => ("未知状态", ui::Tone::Neutral),
    }
}

fn summary_tone(summary: &str) -> ui::Tone {
    if summary.contains("已启用") || summary.contains("完成") {
        ui::Tone::Success
    } else if summary.contains("失败")
        || summary.contains("错误")
        || summary.contains("拦截")
        || summary.contains("已阻止")
    {
        ui::Tone::Danger
    } else if summary.contains("执行中") {
        ui::Tone::Accent
    } else if summary.contains("已停止") {
        ui::Tone::Warning
    } else {
        ui::Tone::Neutral
    }
}

#[test]
fn blocked_hook_status_uses_danger_tone() {
    assert_eq!(run_status(&json!({"status": "blocked"})), ("已阻止", ui::Tone::Danger));
    assert_eq!(summary_tone("已阻止"), ui::Tone::Danger);
    assert_eq!(run_status(&json!({"status": "failed"})), ("执行失败", ui::Tone::Danger));
    assert_eq!(run_status(&json!({"status": "completed"})), ("已完成", ui::Tone::Success));
    assert_eq!(run_status(&json!({"status": "running"})), ("执行中", ui::Tone::Accent));
    assert_eq!(run_status(&json!({"status": "stopped"})), ("已停止", ui::Tone::Warning));
}

#[test]
fn runs_are_scoped_to_the_thread_and_late_start_cannot_reopen_a_completed_run() {
    let mut s = State::new();
    s.hub.thread = Some("active".into());
    let event = |thread: &str, status: &str| json!({"threadId":thread,"run":{"eventName":"preToolUse","handlerType":"command","displayOrder":2,"sourcePath":"hooks.json","source":"user","id":"run","status":status}});
    notify(&mut s, &event("active", "running"));
    notify(&mut s, &event("active", "blocked"));
    notify(&mut s, &event("other", "completed"));
    notify(&mut s, &event("active", "running"));
    let h = &s.hub.hooks;
    assert_eq!(h.recent.len(), 1);
    let mut hook = event("active", "running")["run"].clone();
    assert_eq!(h.latest(&hook).unwrap()["status"], "blocked");
    hook["displayOrder"] = json!(3);
    assert!(h.latest(&hook).is_none());
}
fn select(s: &mut State, i: usize) {
    s.hub.hooks.selected = Some(i);
    s.hub.revision += 1;
}
fn entry(s: &State, i: usize) -> El {
    let h = &s.hub.hooks;
    let (v, summary, tag_tone, duration) = if h.history {
        let v = h.run(i);
        let (label, tone) = run_status(v);
        (v, label, tone, v["durationMs"].as_u64())
    } else {
        let v = &h.entries[i];
        if let Some(run) = h.latest(v) {
            let (label, tone) = run_status(run);
            (v, label, tone, run["durationMs"].as_u64())
        } else {
            let state = if v["enabled"] == true {
                "已启用"
            } else {
                "已停用"
            };
            (v, state, summary_tone(state), None)
        }
    };
    let handler = string(&v["handlerType"]);
    let subtitle = match duration {
        Some(ms) => format!("{handler} ({ms} ms)"),
        None => handler.to_owned(),
    };
    item_with_badge(
        string(&v["eventName"]),
        &subtitle,
        Some((summary, tag_tone)),
        h.selected == Some(i),
    )
    .on_press(move |s: &mut State, tx: &mut Tx| {
        select(s, i);
        tx.scroll_to_y("hub-hook-detail", 0.);
    })
}
fn detail(s: &State) -> El {
    let h = &s.hub.hooks;
    let Some(i) = h.selected else {
        return empty(s, "选择 Hook 查看配置与本会话执行状态");
    };
    let (v, run) = if h.history {
        (h.run(i), Some(h.run(i)))
    } else {
        (&h.entries[i], h.latest(&h.entries[i]))
    };
    let mut badges = bar()
        .flex_wrap()
        .gap(6.)
        .child(ui::badge(string(&v["handlerType"]), ui::Tone::Accent));
    if !h.history {
        let enabled = v["enabled"] == true;
        badges = badges.child(ui::badge(
            if enabled { "已启用" } else { "已停用" },
            if enabled {
                ui::Tone::Success
            } else {
                ui::Tone::Neutral
            },
        ));
        let (trust, trust_tone) = match string(&v["trustStatus"]) {
            "managed" => ("受管", ui::Tone::Accent),
            "trusted" => ("已信任", ui::Tone::Success),
            "untrusted" => ("未信任", ui::Tone::Warning),
            "modified" => ("已修改", ui::Tone::Warning),
            other => (other, ui::Tone::Neutral),
        };
        if !trust.is_empty() {
            badges = badges.child(ui::badge(trust, trust_tone));
        }
        if let Some(secs) = v["timeoutSec"].as_u64() {
            badges = badges.child(ui::badge(format!("超时 {secs}s"), ui::Tone::Neutral));
        }
    }
    let mut header = card()
        .child(heading(string(&v["eventName"])))
        .child(badges)
        .child(ui::divider());
    let source = string(&v["source"]);
    if !source.is_empty() {
        header = header.child(ui::kv_text("来源", source));
    }
    let source_path = string(&v["sourcePath"]);
    if !source_path.is_empty() {
        header = header.child(ui::kv_row(
            "路径",
            ui::label(source_path, 12., 470.)
                .font(rune::TextStyle::new(12., 470.).mono())
                .color(ui::muted())
                .shrink()
                .wrap_anywhere()
                .selectable(true),
        ));
    }
    if !h.history {
        for (key, title) in [
            ("matcher", "匹配规则"),
            ("pluginId", "所属插件"),
            ("server", "MCP 服务"),
            ("tool", "目标工具"),
            ("statusMessage", "说明"),
        ] {
            if let Some(text) = v[key].as_str().filter(|t| !t.is_empty()) {
                header = header.child(ui::kv_text(title, text));
            }
        }
        if let Some(cmd) = v["command"].as_str().filter(|t| !t.is_empty()) {
            header = header.child(
                col()
                    .w_full()
                    .gap(4.)
                    .child(
                        ui::label("执行命令", 12., 500.)
                            .color(Color::WHITE.alpha(0.62)),
                    )
                    .child(
                        ui::inset(row())
                            .w_full()
                            .px(10.)
                            .py(8.)
                            .child(
                                ui::label(cmd, 12.5, 480.)
                                    .font(rune::TextStyle::new(12.5, 480.).mono())
                                    .color(Color::srgba(0xbde9ffff))
                                    .wrap_anywhere()
                                    .selectable(true),
                            ),
                    ),
            );
        }
    }
    let mut body = scroll("hub-hook-detail").child(header);
    if let Some(run) = run {
        let (label, tone) = run_status(run);
        let mut exec_header = bar()
            .flex_wrap()
            .gap(6.)
            .child(heading("执行状态"))
            .child(ui::badge(label, tone));
        if let Some(ms) = run["durationMs"].as_u64() {
            exec_header = exec_header.child(ui::badge(format!("{ms} ms"), ui::Tone::Neutral));
        }
        let mut exec_card = card().child(exec_header);
        if let Some(message) = run["statusMessage"].as_str() {
            exec_card = exec_card.child(note(message));
        }
        for entry in list(&run["entries"]) {
            let output = string(&entry["text"]);
            exec_card = exec_card.child(match string(&entry["kind"]) {
                "error" | "warning" | "stop" => warning(output),
                _ => note(output),
            });
        }
        body = body.child(exec_card);
    } else {
        body = body.child(note("本次连接中尚未收到当前会话的执行记录"));
    }
    body
}
pub(super) fn view(s: &State) -> El {
    let h = &s.hub.hooks;
    let mut tabs = bar();
    for (history, title) in [(false, "已配置"), (true, "会话执行记录")] {
        tabs = tabs.child(
            choice(title, h.history == history).on_press(move |s: &mut State| {
                s.hub.hooks.history = history;
                s.hub.hooks.selected = None;
                s.hub.revision += 1;
            }),
        );
    }
    let (n, message) = if h.history {
        (h.recent.len(), "当前会话暂无执行记录")
    } else {
        (h.entries.len(), "暂无已配置的 Hook")
    };
    let left = col()
        .h_full()
        .w(274.)
        .gap(8.)
        .child(tabs)
        .child(index(s, "hub-hook", n, h.selected, entry, select, message));
    row()
        .w_full()
        .h_full()
        .gap(14.)
        .child(left)
        .child(column().child(detail(s)))
}
