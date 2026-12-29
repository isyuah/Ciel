use super::{Op, bar, column, note, send, title};
use crate::{State, ui::button};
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
    let mut panel = column().child(
        bar().child(title("外部 Agent 配置导入").grow(1.)).child(
            button("扫描可导入配置")
                .disabled(!s.rpc.ready || busy)
                .on_press(State::detect_agent_config),
        ),
    );
    panel = panel.child(note(
        "扫描桌面 Agent 的项目指令、技能、插件、MCP、Hooks 与会话",
    ));
    for op in [Op::Detect, Op::Import] {
        if let Some(error) = c.requests.error(op) {
            panel = panel.child(note(error));
        }
    }
    if let Some(id) = &m.import_id {
        panel = panel.child(note(format!("正在导入任务 {id}…")));
    }
    if m.items.is_empty() && !busy {
        panel = panel.child(note("尚未扫描。检测结果由 Codex 服务端提供。"));
    }
    if !m.items.is_empty() {
        let mut list = column();
        for (i, item) in m.items.iter().enumerate() {
            let selected = m.selected.contains(&i);
            let item_type = item["itemType"].as_str().unwrap_or("配置");
            let description = item["description"].as_str().unwrap_or("外部配置");
            let location = item["cwd"].as_str().unwrap_or("用户级");
            let button_text = if selected {
                format!("✓ {item_type} · {description} · {location}")
            } else {
                format!("{item_type} · {description} · {location}")
            };
            list = list.child(
                button(button_text)
                    .key(format!("import-item-{i}"))
                    .fill(if selected {
                        crate::ui::accent().alpha(0.12)
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .disabled(busy)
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
                .max_h(234.)
                .scroll(ScrollSpec::default())
                .child(list),
        );
        if !m.result.is_empty() {
            for result in &m.result {
                let successes = result["successes"].as_array().map_or(0, Vec::len);
                let failures = result["failures"].as_array().map_or(0, Vec::len);
                panel = panel.child(note(format!(
                    "{} · 成功 {successes} · 失败 {failures}",
                    result["itemType"].as_str().unwrap_or("配置")
                )));
            }
        }
        let actions = bar()
            .child(button("全选").disabled(busy).on_press(|s: &mut State| {
                s.config.migration.selected = (0..s.config.migration.items.len()).collect();
            }))
            .child(button("清空").disabled(busy).on_press(|s: &mut State| {
                s.config.migration.selected.clear();
            }))
            .child(
                button("导入所选项目")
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
