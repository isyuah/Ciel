use super::{Op, send};
use crate::State;
use serde_json::{Value, json};

#[derive(Default)]
pub(crate) struct Catalog {
    pub(crate) rows: Vec<Value>,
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
pub(crate) fn refresh(s: &mut State) {
    if s.config.requests.busy(Op::SetFeature) {
        return;
    }
    s.config.experiments.rows.clear();
    send(s, Op::Features, json!({"limit":100}));
}
pub(crate) fn toggle(s: &mut State, i: usize) {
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
