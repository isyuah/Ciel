use super::{Op, bar, column, note, send, title};
use crate::{State, ui::button};
use rune::{El, ScrollSpec};
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct Catalog {
    rows: Vec<Value>,
    changing: Option<(String, bool)>,
}
impl Catalog {
    pub fn append(&mut self, rows: &[Value]) -> Result<(), String> {
        for f in rows {
            if !f["name"].is_string() || !f["enabled"].is_boolean() {
                return Err("功能列表格式无效".into());
            }
            if !matches!(f["stage"].as_str(), Some("removed" | "deprecated")) {
                self.rows.push(f.clone());
            }
        }
        Ok(())
    }
}
pub(super) fn refresh(s: &mut State) {
    if s.config.requests.busy(Op::SetFeature) {
        return;
    }
    s.config.experiments.rows.clear();
    send(s, Op::Features, json!({"limit":100}));
}
fn toggle(s: &mut State, i: usize) {
    let c = &s.config;
    if c.requests.busy(Op::SetFeature) || c.requests.busy(Op::Features) {
        return;
    }
    let feature = &c.experiments.rows[i];
    let name = feature["name"].as_str().unwrap().to_owned();
    if c.requirements["featureRequirements"][&name].is_boolean() {
        return;
    }
    let enabled = feature["enabled"] != true;
    s.config.experiments.changing = Some((name.clone(), enabled));
    send(s, Op::SetFeature, json!({"enablement":{(name):enabled}}));
}
pub(super) fn updated(s: &mut State, r: &Value) -> Result<(), String> {
    let (name, expected) = s.config.experiments.changing.take().unwrap();
    if r["enablement"][&name] != expected {
        refresh(s);
        return Err("服务器未确认变更，已请求刷新".into());
    }
    for f in &mut s.config.experiments.rows {
        if f["name"] == name {
            f["enabled"] = json!(expected);
        }
    }
    Ok(())
}
fn row(s: &State, i: usize) -> El {
    let c = &s.config;
    let feature = &c.experiments.rows[i];
    let name = feature["name"].as_str().unwrap();
    let heading = feature["displayName"].as_str().unwrap_or(name);
    let description = feature["description"].as_str().unwrap_or(name);
    let locked = c.requirements["featureRequirements"][name].as_bool();
    let active = locked.unwrap_or(feature["enabled"] == true);
    let stage = match feature["stage"].as_str() {
        Some("beta") => "测试中",
        Some("stable") => "稳定",
        _ => "开发中",
    };
    let text = if locked.is_some() {
        "管理员锁定"
    } else {
        stage
    };
    let busy = c.requests.busy(Op::SetFeature) || c.requests.busy(Op::Features);
    bar()
        .h(61.)
        .child(
            column()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(crate::ui::label(heading, 14., 540.).truncate())
                .child(
                    crate::ui::label(format!("{text} · {description}"), 12., 450.)
                        .color(crate::ui::muted())
                        .truncate()
                        .help(description.to_string()),
                ),
        )
        .child(
            button(if active { "已开启" } else { "已关闭" })
                .key(format!("experiment-{name}"))
                .disabled(locked.is_some() || busy || !s.rpc.ready)
                .on_press(move |s: &mut State| toggle(s, i)),
        )
}
pub fn experiments(s: &State, query: &str) -> Option<El> {
    let c = &s.config;
    let all = query.is_empty() || "实验性功能 feature".contains(query);
    let indices = c
        .experiments
        .rows
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            (all || ["name", "displayName", "description"].iter().any(|&key| {
                f[key]
                    .as_str()
                    .is_some_and(|v| v.to_lowercase().contains(query))
            }))
            .then_some(i)
        })
        .collect::<Vec<_>>();
    if !all && indices.is_empty() {
        return None;
    }
    let mut panel = column().child(
        bar().child(title("当前服务进程").grow(1.)).child(
            button("刷新功能")
                .disabled(!s.rpc.ready || c.requests.busy(Op::SetFeature))
                .on_press(refresh),
        ),
    );
    for op in [Op::Features, Op::SetFeature] {
        if let Some(err) = c.requests.error(op) {
            panel = panel.child(note(err));
        }
    }
    if !s.rpc.ready {
        panel = panel.child(note("请先连接 Codex"));
    } else if c.requests.busy(Op::Features) {
        panel = panel.child(note("正在读取功能…"));
    } else if c.requests.busy(Op::SetFeature) {
        panel = panel.child(note("正在更新功能…"));
    } else if indices.is_empty() {
        panel = panel.child(note("没有可用的功能开关"));
    }
    if !indices.is_empty() {
        let count = indices.len();
        panel = panel.child(
            rune::col()
                .w_full()
                .h((count.min(6) * 61) as f32)
                .scroll(ScrollSpec::default())
                .child(rune::col().w_full().virtual_rows(
                    count,
                    61.,
                    |_: &State, n| format!("feature-row-{n}").into(),
                    move |s: &State, n| row(s, indices[n]),
                )),
        );
    }
    Some(panel)
}
