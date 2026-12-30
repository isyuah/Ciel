use super::{Op, send};
use crate::State;
use serde_json::{Value, json};

#[derive(Default)]
pub(crate) struct Migration {
    pub(crate) items: Vec<Value>,
    connectors: Vec<Value>,
    pub(crate) selected: Vec<usize>,
    pub(crate) import_id: Option<String>,
    pub(crate) source: String,
    pub(crate) result: Vec<Value>,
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
pub(crate) fn received(s: &mut State, op: Op, r: &Value) -> Result<(), String> {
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
pub(crate) fn failed(s: &mut State) {
    s.config.migration.import_id = None;
}
pub(crate) fn progress(s: &mut State, p: &Value, completed: bool) {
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
pub(crate) fn import_selected(s: &mut State) {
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
}
