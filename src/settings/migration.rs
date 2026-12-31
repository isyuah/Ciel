use super::{bar, column, note, title};
use crate::State;
use crate::config::{Op, import_selected};
use rune::{El, ScrollSpec};
pub fn import_view(s: &State, query: &str) -> Option<El> {
    let c = &s.config;
    let m = &c.migration;
    let show = query.is_empty()
        || "导入 external agent 配置 migration codex claude cursor".contains(query)
        || m.items.iter().any(|item| {
            item["description"]
                .as_str()
                .is_some_and(|v| v.to_lowercase().contains(query))
        });
    if !show {
        return None;
    }
    let busy = c.requests.busy(Op::Detect) || m.busy();
    let mut panel = crate::ui::section_card().child(
        bar().child(title("外部 Agent 配置导入").grow(1.)).child(
            crate::ui::secondary("扫描可导入配置")
                .h(29.)
                .px(11.)
                .disabled(!s.rpc.ready || busy)
                .on_press(State::detect_agent_config),
        ),
    );
    panel = panel.child(note(
        "扫描桌面 Agent 的项目指令、技能、插件、MCP、Hooks 与会话",
    ));
    for op in [Op::Detect, Op::Import] {
        if let Some(error) = c.requests.error(op) {
            panel = panel.child(
                rune::row()
                    .w_full()
                    .px(10.)
                    .py(7.)
                    .radius(9.)
                    .fill(crate::ui::Tone::Danger.colors().0)
                    .border(0.8, crate::ui::Tone::Danger.colors().1)
                    .child(
                        crate::ui::label(error, 12.5, 500.)
                            .color(crate::ui::Tone::Danger.ink())
                            .wrap_anywhere(),
                    ),
            );
        }
    }
    if let Some(id) = &m.import_id {
        panel = panel.child(crate::ui::badge(
            format!("正在导入任务 {id}…"),
            crate::ui::Tone::Warning,
        ));
    }
    if m.items.is_empty() && !busy {
        panel = panel.child(note("尚未扫描。检测结果由 Codex 服务端提供。"));
    }
    if !m.items.is_empty() {
        let mut list = column().gap(6.);
        for (i, item) in m.items.iter().enumerate() {
            let selected = m.selected.contains(&i);
            let item_type = item["itemType"].as_str().unwrap_or("配置");
            let description = item["description"].as_str().unwrap_or("外部配置");
            let location = item["cwd"].as_str().unwrap_or("用户级");
            list = list.child(
                crate::ui::option_card(selected)
                    .key(format!("import-item-{i}"))
                    .role("button")
                    .focusable(!busy)
                    .label(format!("{item_type} {description}"))
                    .disabled(busy)
                    .child(
                        crate::ui::label(if selected { "✓" } else { "○" }, 13., 600.).color(
                            if selected {
                                crate::ui::Tone::Success.ink()
                            } else {
                                rune::Color::WHITE.alpha(0.45)
                            },
                        ),
                    )
                    .child(
                        rune::col()
                            .grow(1.)
                            .shrink()
                            .min_w(0.)
                            .gap(3.)
                            .child(
                                bar()
                                    .gap(6.)
                                    .child(crate::ui::badge(item_type, crate::ui::Tone::Accent))
                                    .child(
                                        crate::ui::label(description, 13., 540.)
                                            .grow(1.)
                                            .shrink()
                                            .truncate(),
                                    ),
                            )
                            .child(
                                crate::ui::label(location, 11.5, 450.)
                                    .font(rune::TextStyle::new(11.5, 450.).mono())
                                    .color(rune::Color::WHITE.alpha(0.56))
                                    .truncate(),
                            ),
                    )
                    .on_press(move |s: &mut State| {
                        let selected = &mut s.config.migration.selected;
                        if let Some(index) = selected.iter().position(|&index| index == i) {
                            selected.remove(index);
                        } else {
                            selected.push(i);
                            selected.sort_unstable();
                        }
                    }),
            );
        }
        panel = panel.child(
            rune::col()
                .key("agent-import-items")
                .w_full()
                .max_h(260.)
                .scroll(ScrollSpec::default())
                .child(list),
        );
        if !m.result.is_empty() {
            let mut results = crate::ui::inset(rune::col()).w_full().gap(4.).padding(9.);
            for result in &m.result {
                let successes = result["successes"].as_array().map_or(0, Vec::len);
                let failures = result["failures"].as_array().map_or(0, Vec::len);
                results = results.child(crate::ui::kv_row(
                    result["itemType"].as_str().unwrap_or("配置"),
                    rune::row()
                        .gap(6.)
                        .child(crate::ui::badge(
                            format!("成功 {successes}"),
                            crate::ui::Tone::Success,
                        ))
                        .children((failures > 0).then(|| {
                            crate::ui::badge(format!("失败 {failures}"), crate::ui::Tone::Danger)
                        })),
                ));
            }
            panel = panel.child(results);
        }
        let actions = bar()
            .child(
                crate::ui::ghost("全选")
                    .h(29.)
                    .disabled(busy)
                    .on_press(|s: &mut State| {
                        s.config.migration.selected = (0..s.config.migration.items.len()).collect();
                    }),
            )
            .child(
                crate::ui::ghost("清空")
                    .h(29.)
                    .disabled(busy)
                    .on_press(|s: &mut State| {
                        s.config.migration.selected.clear();
                    }),
            )
            .child(rune::el().grow(1.))
            .child(
                crate::ui::primary(&format!("导入所选项目 ({})", m.selected.len()))
                    .h(30.)
                    .disabled(!s.rpc.ready || busy || m.selected.is_empty())
                    .on_press(import_selected),
            );
        panel = panel.child(actions);
    }
    Some(panel)
}

use super::{Generative, col, field, label, muted, segmented, segments};
pub(super) fn agent_rows(
    s: &State,
    matches: &impl Fn(&str) -> bool,
    query: &str,
    rows: &mut Vec<El>,
) {
    if let Some(panel) = import_view(s, query) {
        rows.push(panel);
    }
    if matches("关闭自动插件推荐 Codex 插件目录 内存 tool_suggest") {
        const HELP: &str = "自动推荐可能让 Codex 反复读取并解析整个插件目录，增加内存峰值和等待时间。关闭推荐后，仍可手动安装和使用插件。";
        rows.push(
            bar()
                .key("plugin-suggestions")
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .child(
                            bar().child(label("关闭自动插件推荐", 14., 520.)).child(
                                crate::ui::icon_button(&super::ic::HELP, HELP)
                                    .key("plugin-suggestions-help")
                                    .size(26., 26.),
                            ),
                        )
                        .child(label("仅限 Ciel，重启 Codex 服务后生效", 12., 450.).color(muted())),
                )
                .child(
                    crate::ui::toggle(s.prefs.disable_plugin_suggestions, false)
                        .key("disable-plugin-suggestions")
                        .label("关闭自动插件推荐")
                        .on_press(|s: &mut State| {
                            s.prefs.disable_plugin_suggestions =
                                !s.prefs.disable_plugin_suggestions;
                            s.save_prefs();
                        }),
                ),
        );
    }
    if matches("生成式界面 Generative UI Ciel Codex Rune Parts 可视化") {
        let modes = [Generative::Off, Generative::Codex, Generative::Ciel];
        let control = segmented(
            segments(
                "generative",
                &["关闭", "Codex", "Ciel"],
                modes.iter().position(|m| *m == s.prefs.generative).unwrap(),
                229.,
            )
            .segment_key(0, "gen-off")
            .segment_key(1, "gen-codex")
            .segment_key(2, "gen-ciel")
            .on_pick(move |s: &mut State, i, _| {
                s.prefs.generative = modes[i];
                s.save_prefs();
            }),
        );
        let description = match s.prefs.generative {
            Generative::Off => "使用 Markdown 与 Mermaid",
            Generative::Codex => "使用 Codex 桌面端可视化格式",
            Generative::Ciel => "在会话内渲染 Rune Parts",
        };
        rows.push(
            col()
                .w_full()
                .child(field("生成式界面", control))
                .child(label(description, 12., 450.).color(muted())),
        );
    }
}
