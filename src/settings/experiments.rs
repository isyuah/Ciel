use super::{bar, column, note, title};
use crate::State;
use crate::config::{Op, refresh_features, toggle};
use rune::{El, ScrollSpec};

pub(super) fn project_browser(s: &State) -> El {
    crate::ui::section_card()
        .key("sidebar-experiment")
        .child(bar().gap(8.)
            .child(column().grow(1.).shrink().min_w(0.).gap(5.)
                .child(title("项目浮层"))
                .child(note("切到「项目」视图后，点击项目即可在浮层里搜索和预览会话，也可以将列表固定到侧栏。")))
            .child(crate::ui::toggle(s.prefs.project_flyout, false)
                .key("experiment-project-flyout")
                .label("项目浮层")
                .on_press(crate::sidebar::toggle_project_flyout)))
}

fn row(s: &State, i: usize) -> El {
    let c = &s.config;
    let feature = &c.experiments.rows[i];
    let name = feature["name"].as_str().unwrap();
    let heading = feature["displayName"].as_str().unwrap_or(name);
    let description = feature["description"].as_str().unwrap_or(name);
    let locked = c.requirements["featureRequirements"][name].as_bool();
    let active = locked.unwrap_or(feature["enabled"] == true);
    let (tag, tone) = if locked.is_some() {
        ("管理员锁定", crate::ui::Tone::Danger)
    } else {
        match feature["stage"].as_str() {
            Some("beta") => ("测试中", crate::ui::Tone::Warning),
            Some("stable") => ("稳定", crate::ui::Tone::Success),
            _ => ("开发中", crate::ui::Tone::Neutral),
        }
    };
    let busy = c.requests.busy(Op::SetFeature) || c.requests.busy(Op::Features);
    let disabled = locked.is_some() || busy || !s.rpc.ready;
    bar()
        .h(62.)
        .px(10.)
        .radius(10.)
        .hover_fill(rune::Color::WHITE.alpha(0.045))
        .child(
            column()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(4.)
                .child(
                    bar()
                        .gap(6.)
                        .child(crate::ui::label(heading, 13.5, 560.).shrink().truncate())
                        .child(crate::ui::badge(tag, tone)),
                )
                .child(
                    crate::ui::label(description, 12., 450.)
                        .color(rune::Color::WHITE.alpha(0.62))
                        .truncate()
                        .help(description.to_string()),
                ),
        )
        .child(
            crate::ui::toggle(active, disabled)
                .key(format!("experiment-{name}"))
                .label(format!(
                    "{heading} {}",
                    if active { "已开启" } else { "已关闭" }
                ))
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
    let mut panel = crate::ui::section_card().child(
        bar()
            .child(title("实验性功能").grow(1.))
            .children((!indices.is_empty()).then(|| {
                crate::ui::badge(format!("{} 项", indices.len()), crate::ui::Tone::Neutral)
            }))
            .child(
                crate::ui::secondary("刷新功能")
                    .h(28.)
                    .px(10.)
                    .disabled(!s.rpc.ready || c.requests.busy(Op::SetFeature))
                    .on_press(refresh_features),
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
                .h((count.min(6) * 62) as f32)
                .scroll(ScrollSpec::default())
                .child(rune::col().w_full().virtual_rows(
                    count,
                    62.,
                    |_: &State, n| format!("feature-row-{n}").into(),
                    move |s: &State, n| row(s, indices[n]),
                )),
        );
    }
    Some(panel)
}
