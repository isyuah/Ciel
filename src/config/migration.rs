use super::{Op, bar, column, note, send, title};
use crate::State;
use rune::{El, ScrollSpec};
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct Migration {
    pub(super) items: Vec<Value>,
    connectors: Vec<Value>,
    pub(super) selected: Vec<usize>,
    pub(super) import_id: Option<String>,
    pub(super) source: String,
    pub(super) result: Vec<Value>,
}
impl Migration {
    pub fn busy(&self) -> bool {
        self.import_id.is_some()
    }
}
fn summary(s: &mut State) {
    let count = s.config.migration.items.len();
    let selected = s.config.migration.selected.len();
    s.toast(format!("发现 {count} 项可导入，已选择 {selected} 项"));
}
pub(super) fn received(s: &mut State, op: Op, r: &Value) -> Result<(), String> {
    match op {
        Op::Detect => {
            let items = r["items"].as_array().ok_or("导入检测缺少 items")?;
            let connectors = r["connectors"]
                .as_array()
                .ok_or("导入检测缺少 connectors")?;
            for item in items {
                if !item["itemType"].is_string() || !item["description"].is_string() {
                    return Err("检测到格式不完整的导入项".into());
                }
            }
            s.config.migration.items = items.clone();
            s.config.migration.connectors = connectors.clone();
            s.config.migration.selected = (0..items.len()).collect();
            summary(s);
        }
        Op::Import => {
            let Some(id) = r["importId"].as_str() else {
                return Err("导入响应缺少任务标识".into());
            };
            s.config.migration.import_id = Some(id.into());
            s.config.migration.result.clear();
        }
        _ => unreachable!(),
    }
    Ok(())
}
pub(super) fn failed(s: &mut State) {
    s.config.migration.import_id = None;
}
pub(super) fn progress(s: &mut State, p: &Value, completed: bool) {
    if s.config.migration.import_id.as_deref() != p["importId"].as_str() {
        return;
    }
    let Some(results) = p["itemTypeResults"].as_array() else {
        return;
    };
    s.config.migration.result = results.clone();
    if completed {
        s.config.migration.import_id = None;
        let failures = results
            .iter()
            .map(|r| r["failures"].as_array().map_or(0, Vec::len))
            .sum::<usize>();
        s.toast(if failures == 0 {
            "配置导入完成".into()
        } else {
            format!("配置导入完成，{failures} 项需要处理")
        });
    }
}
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
        bar()
            .child(title("外部 Agent 配置导入").grow(1.))
            .child(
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
                    .on_press(|s: &mut State| {
                        let selected = s.config.migration.selected.clone();
                        let items = selected
                            .into_iter()
                            .filter_map(|i| s.config.migration.items.get(i).cloned())
                            .collect::<Vec<_>>();
                        if items.is_empty() {
                            s.toast("请至少选择一项");
                            return;
                        }
                        send(
                            s,
                            Op::Import,
                            json!({"migrationItems":items,"source":"ciel"}),
                        );
                    }),
            );
        panel = panel.child(actions);
    }
    Some(panel)
}
