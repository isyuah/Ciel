use super::{Op, bar, column, note, send, title};
use crate::{State, ui::button};
use rune::{Align, El, FileDialogOptions, ScrollSpec, Side, TextEdit};
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct Maintenance {
    pub(super) result: Option<Value>,
    pub(super) feedback: TextEdit,
    pub(super) feedback_status: Option<String>,
    pub(super) interrupted: bool,
    confirming_clear: bool,
}
impl Maintenance {
    pub fn interrupted(&mut self) {
        if self.interrupted {
            self.result = Some(json!({"interrupted":true}));
            self.interrupted = false;
        }
    }
}
fn diagnostics_button(s: &mut State) {
    send(s, Op::Diagnostics, Value::Null);
}
fn logs(s: &State) -> String {
    s.rpc.logs()
}
fn save_logs(s: &mut State, tx: &mut rune::Tx) {
    let text = logs(s);
    if text.is_empty() {
        s.toast("暂无 Codex 日志");
        return;
    }
    tx.save_file(
        FileDialogOptions::new()
            .filter("日志", &["log", "txt"])
            .name_field_label("文件名"),
        move |s: &mut State, r, _| match r {
            Ok(Some(path)) => match std::fs::write(path, text) {
                Ok(()) => s.toast("日志已导出"),
                Err(e) => s.error = Some(e.to_string()),
            },
            Err(e) => s.error = Some(e.to_string()),
            Ok(None) => (),
        },
    );
}
fn feedback(s: &mut State) {
    let reason = s.config.diagnostics.feedback.text.trim().to_owned();
    if reason.is_empty() {
        s.error = Some("请填写反馈内容".into());
        return;
    }
    send(
        s,
        Op::Upload,
        json!({"classification":"bug","reason":reason,"includeLogs":false}),
    );
}
pub(super) fn received(s: &mut State, op: Op, r: &Value) -> Result<(), String> {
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
pub fn diagnostics(s: &State, query: &str) -> Option<El> {
    let c = &s.config;
    if !query.is_empty()
        && !"诊断维护重启服务日志日志导出清理草稿版本server stderr feedback".contains(query)
        && c.diagnostics.result.is_none()
    {
        return None;
    }
    let state = &c.diagnostics;
    let mut panel = column().child(
        bar()
            .child(title("诊断与维护").grow(1.))
            .child(button("重启 Codex 服务").on_press(State::reconnect))
            .child(
                button("运行诊断")
                    .disabled(!s.rpc.ready || c.requests.busy(Op::Diagnostics))
                    .on_press(diagnostics_button),
            ),
    );
    panel = panel.child(note(format!(
        "Ciel {} · Codex {}",
        env!("CARGO_PKG_VERSION"),
        s.rpc.version
    )));
    if let Some(error) = c.requests.error(Op::Diagnostics) {
        panel = panel.child(note(error));
    }
    if c.requests.busy(Op::Diagnostics) {
        panel = panel.child(note("正在运行服务端诊断…"));
    }
    if let Some(result) = &state.result {
        panel = panel.child(note(format!("进程 {}", result["process"]["id"])));
        for gauge in result["gauges"].as_array().into_iter().flatten() {
            panel = panel.child(note(format!(
                "{} · {}",
                gauge["name"].as_str().unwrap_or("指标"),
                gauge["value"]
            )));
        }
    }
    let text = logs(s);
    let count = text.lines().count();
    panel = panel.child(
        bar()
            .child(note(format!("app-server stderr · {count} 行")).grow(1.))
            .child(button("复制日志").disabled(text.is_empty()).on_press(
                |s: &mut State, tx: &mut rune::Tx| {
                    tx.copy(logs(s));
                    s.toast("日志已复制");
                },
            ))
            .child(
                button("导出日志")
                    .disabled(text.is_empty())
                    .on_press(save_logs),
            ),
    );
    if !text.is_empty() {
        let recent = text
            .lines()
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        panel = panel.child(note(recent).max_h(112.).scroll(ScrollSpec::default()));
    }
    let has_drafts = s.drafts.is_some();
    panel = panel.child(
        button("清理本地草稿与待发队列")
            .key("clear-drafts")
            .disabled(!has_drafts)
            .on_press(|s: &mut State| {
                s.config.diagnostics.confirming_clear = true;
                s.rename = TextEdit::default();
            }),
    );
    if state.confirming_clear {
        let confirm = crate::ui::search(&s.rename, "clear-drafts-confirm", "输入 CLEAR 确认删除")
            .on_edit(|s: &mut State| &mut s.rename);
        panel = panel.child(
            crate::ui::popup("clear-drafts", Side::Top, Align::End, 330.)
                .child(note("此操作会删除所有会话的本地草稿、附件与待发队列。"))
                .child(confirm)
                .child(
                    button("清除草稿数据库")
                        .disabled(s.rename.text != "CLEAR")
                        .on_press(|s: &mut State| {
                            s.clear_drafts();
                            s.rename = TextEdit::default();
                            s.config.diagnostics.confirming_clear = false;
                            s.toast("本地草稿已清理");
                        }),
                )
                .child(
                    button("取消")
                        .on_press(|s: &mut State| s.config.diagnostics.confirming_clear = false),
                ),
        );
    }
    if let Some(status) = &state.feedback_status {
        panel = panel.child(note(status));
    }
    panel = panel.child(title("反馈"));
    panel = panel.child(
        crate::ui::search(&state.feedback, "diagnostic-feedback", "描述问题或建议")
            .label("反馈内容")
            .on_edit(|s: &mut State| &mut s.config.diagnostics.feedback),
    );
    panel = panel.child(
        button("提交反馈")
            .disabled(
                !s.rpc.ready
                    || c.requests.busy(Op::Upload)
                    || state.feedback.text.trim().is_empty(),
            )
            .on_press(feedback),
    );
    if let Some(error) = c.requests.error(Op::Upload) {
        panel = panel.child(note(error));
    }
    Some(panel)
}
