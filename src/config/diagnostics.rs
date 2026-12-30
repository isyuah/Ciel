use super::{Op, send};
use crate::State;
use rune::TextEdit;
use serde_json::{Value, json};

#[derive(Default)]
pub(crate) struct Maintenance {
    pub(crate) result: Option<Value>,
    pub(crate) feedback: TextEdit,
    pub(crate) feedback_status: Option<String>,
    pub(crate) interrupted: bool,
    pub(crate) confirming_clear: bool,
}
impl Maintenance {
    pub fn interrupted(&mut self) {
        if self.interrupted {
            self.result = Some(json!({"interrupted":true}));
            self.interrupted = false;
        }
    }
}
pub(crate) fn diagnostics_button(s: &mut State) {
    send(s, Op::Diagnostics, Value::Null);
}
pub(crate) fn feedback(s: &mut State) {
    let reason = s.config.diagnostics.feedback.text.trim().to_owned();
    if reason.is_empty() {
        s.notices.report("请填写反馈内容");
        return;
    }
    send(
        s,
        Op::Upload,
        json!({"classification":"bug","reason":reason,"includeLogs":false}),
    );
}
pub(crate) fn received(s: &mut State, op: Op, r: &Value) -> Result<(), String> {
    match op {
        Op::Diagnostics => {
            if !r["process"].is_object() || !r["gauges"].is_array() {
                return Err("诊断响应格式无效".into());
            }
            s.config.diagnostics.result = Some(r.clone());
        }
        Op::Upload => {
            let Some(id) = r["threadId"].as_str() else {
                return Err("反馈响应缺少请求标识".into());
            };
            s.config.diagnostics.feedback_status = Some(format!("反馈已提交 · {id}"));
            s.config.diagnostics.feedback = TextEdit::default();
        }
        Op::Save => {
            let Some(path) = r["savedPath"].as_str() else {
                return Err("反馈档案路径缺失".into());
            };
            s.config.diagnostics.feedback_status = Some(format!("反馈档案已保存 · {path}"));
        }
        _ => unreachable!(),
    }
    Ok(())
}
