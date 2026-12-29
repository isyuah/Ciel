use super::*;
use rune::{col, row};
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
fn status(run: &Value) -> String {
    let status = match string(&run["status"]) {
        "running" => "执行中",
        "completed" => "已完成",
        "blocked" => "已阻止",
        "failed" => "执行失败",
        "stopped" => "已停止",
        _ => "未知状态",
    };
    match run["durationMs"].as_u64() {
        Some(ms) => format!("{status} · {ms} ms"),
        None => status.into(),
    }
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
    let (v, summary) = if h.history {
        let v = h.run(i);
        (v, status(v))
    } else {
        let v = &h.entries[i];
        let state = if v["enabled"] == true {
            "已启用"
        } else {
            "已停用"
        };
        (v, h.latest(v).map_or_else(|| state.into(), status))
    };
    item(
        string(&v["eventName"]),
        &format!("{} · {summary}", string(&v["handlerType"])),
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
    let mut header = card()
        .child(heading(format!(
            "{} · {}",
            string(&v["eventName"]),
            string(&v["handlerType"])
        )))
        .child(note(format!(
            "{} · {}",
            string(&v["source"]),
            string(&v["sourcePath"])
        )));
    if !h.history {
        let enabled = if v["enabled"] == true {
            "已启用"
        } else {
            "已停用"
        };
        let trust = match string(&v["trustStatus"]) {
            "managed" => "受管",
            "trusted" => "已信任",
            "untrusted" => "未信任",
            "modified" => "已修改",
            other => other,
        };
        header = header.child(note(format!(
            "{enabled} · {trust} · 超时 {} 秒",
            v["timeoutSec"]
        )));
        for (key, title) in [
            ("matcher", "匹配"),
            ("command", "命令"),
            ("pluginId", "插件"),
            ("server", "MCP"),
            ("tool", "工具"),
            ("statusMessage", "说明"),
        ] {
            if let Some(text) = v[key].as_str() {
                header = header.child(note(format!("{title} · {text}")));
            }
        }
    }
    let mut body = scroll("hub-hook-detail").child(header);
    if let Some(run) = run {
        body = body.child(heading(status(run)));
        if let Some(message) = run["statusMessage"].as_str() {
            body = body.child(note(message));
        }
        for entry in list(&run["entries"]) {
            let output = string(&entry["text"]);
            body = body.child(match string(&entry["kind"]) {
                "error" | "warning" | "stop" => warning(output),
                _ => note(output),
            });
        }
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
