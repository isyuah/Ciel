use super::{Op, bar, note, send, title};
use crate::State;
use rune::{Align, El, FileDialogOptions, ScrollSpec, Side, TextEdit};
use rune_kit::{AnsiLog, AnsiPalette};
use rune_theme_opencode::kit;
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
const DISPLAY_LOG_LINES: usize = 40;

fn logs(s: &State) -> String {
    s.rpc.logs()
}

fn parse_ansi_logs(raw: &str) -> AnsiLog {
    let mut parsed = AnsiLog::new().overwrite_cr(true);
    parsed.push(raw);
    parsed.finish();
    parsed
}

fn plain_logs(raw: &str) -> String {
    parse_ansi_logs(raw)
        .lines()
        .map(|line| line.text())
        .collect::<Vec<_>>()
        .join("\n")
}

fn save_logs(s: &mut State, tx: &mut rune::Tx) {
    let text = plain_logs(&logs(s));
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
    let mut panel = crate::ui::section_card().child(
        bar()
            .child(title("诊断与维护").grow(1.))
            .child(
                crate::ui::secondary("重启 Codex 服务")
                    .h(29.)
                    .px(11.)
                    .on_press(State::reconnect),
            )
            .child(
                crate::ui::primary("运行诊断")
                    .h(29.)
                    .px(11.)
                    .disabled(!s.rpc.ready || c.requests.busy(Op::Diagnostics))
                    .on_press(diagnostics_button),
            ),
    );
    let mut versions = rune::row()
        .w_full()
        .center_y()
        .flex_wrap()
        .gap(6.)
        .child(crate::ui::badge(
            format!("Ciel {}", env!("CARGO_PKG_VERSION")),
            crate::ui::Tone::Neutral,
        ));
    if !s.rpc.version.is_empty() {
        versions = versions.child(crate::ui::badge(
            format!("Codex {}", s.rpc.version),
            crate::ui::Tone::Accent,
        ));
    }
    panel = panel.child(versions);
    if let Some(error) = c.requests.error(Op::Diagnostics) {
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
    if c.requests.busy(Op::Diagnostics) {
        panel = panel.child(crate::ui::badge(
            "正在运行服务端诊断…",
            crate::ui::Tone::Warning,
        ));
    }
    if let Some(result) = &state.result {
        let mut metrics = crate::ui::inset(rune::col()).w_full().gap(4.).padding(10.);
        metrics = metrics.child(crate::ui::kv_text(
            "服务进程 PID",
            result["process"]["id"].to_string(),
        ));
        for gauge in result["gauges"].as_array().into_iter().flatten() {
            metrics = metrics.child(crate::ui::kv_text(
                gauge["name"].as_str().unwrap_or("指标"),
                gauge["value"].to_string(),
            ));
        }
        panel = panel.child(metrics);
    }
    let text = logs(s);
    let count = text.lines().count();
    panel = panel.child(crate::ui::divider()).child(
        bar()
            .child(crate::ui::label("app-server stderr", 13., 560.))
            .child(crate::ui::badge(
                format!("{count} 行"),
                crate::ui::Tone::Neutral,
            ))
            .child(rune::el().grow(1.))
            .child(
                crate::ui::secondary("复制日志")
                    .h(28.)
                    .px(10.)
                    .disabled(text.is_empty())
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        tx.copy(plain_logs(&logs(s)));
                        s.toast("日志已复制");
                    }),
            )
            .child(
                crate::ui::secondary("导出日志")
                    .h(28.)
                    .px(10.)
                    .disabled(text.is_empty())
                    .on_press(save_logs),
            ),
    );
    if !text.is_empty() {
        let recent = text
            .lines()
            .rev()
            .take(DISPLAY_LOG_LINES)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        let parsed = parse_ansi_logs(&recent);
        let palette = AnsiPalette::from_kit(kit(true));
        let font = rune::TextStyle::new(12., 460.).mono().lh(17.5);
        let mut lines = rune::col()
            .w_full()
            .px(4.)
            .py(4.)
            .gap(2.)
            .selection_group(true);
        for line in parsed.lines() {
            lines = lines.child(
                rune::rich(line.text().to_owned(), line.resolve_spans(&palette))
                    .font(font)
                    .color(crate::ui::muted())
                    .wrap_anywhere()
                    .selectable(true),
            );
        }
        panel = panel.child(
            crate::ui::inset(rune::col()).w_full().padding(6.).child(
                rune::col()
                    .key("diagnostics-stderr")
                    .w_full()
                    .max_h(184.)
                    .scroll(ScrollSpec { stick_bottom: true })
                    .child(lines),
            ),
        );
    }
    let has_drafts = s.drafts.is_some();
    panel = panel.child(crate::ui::divider()).child(
        bar()
            .child(
                rune::col()
                    .grow(1.)
                    .shrink()
                    .gap(2.)
                    .child(crate::ui::label("本地草稿与待发队列", 13., 560.))
                    .child(note("清除所有会话中尚未发送的草稿与附件缓存")),
            )
            .child(
                crate::ui::danger("清理草稿")
                    .h(29.)
                    .px(11.)
                    .key("clear-drafts")
                    .disabled(!has_drafts)
                    .on_press(|s: &mut State| {
                        s.config.diagnostics.confirming_clear = true;
                        s.rename = TextEdit::default();
                    }),
            ),
    );
    if state.confirming_clear {
        let confirm = crate::ui::search(&s.rename, "clear-drafts-confirm", "输入 CLEAR 确认删除")
            .on_edit(|s: &mut State| &mut s.rename);
        panel = panel.child(
            crate::ui::popup("clear-drafts", Side::Top, Align::End, 340.)
                .padding(12.)
                .gap(8.)
                .child(crate::ui::label("确认清除草稿数据库", 13.5, 600.))
                .child(note(
                    "此操作会删除所有会话的本地草稿、附件与待发队列，无法撤销。",
                ))
                .child(confirm)
                .child(
                    bar()
                        .child(rune::el().grow(1.))
                        .child(crate::ui::ghost("取消").on_press(|s: &mut State| {
                            s.config.diagnostics.confirming_clear = false
                        }))
                        .child(
                            crate::ui::danger("清除草稿数据库")
                                .disabled(s.rename.text != "CLEAR")
                                .on_press(|s: &mut State| {
                                    s.clear_drafts();
                                    s.rename = TextEdit::default();
                                    s.config.diagnostics.confirming_clear = false;
                                    s.toast("本地草稿已清理");
                                }),
                        ),
                ),
        );
    }
    panel = panel.child(crate::ui::divider()).child(title("反馈"));
    if let Some(status) = &state.feedback_status {
        panel = panel.child(crate::ui::badge(status, crate::ui::Tone::Success));
    }
    panel = panel.child(
        bar()
            .child(
                crate::ui::search(&state.feedback, "diagnostic-feedback", "描述问题或建议")
                    .label("反馈内容")
                    .grow(1.)
                    .shrink()
                    .on_edit(|s: &mut State| &mut s.config.diagnostics.feedback),
            )
            .child(
                crate::ui::primary("提交反馈")
                    .h(34.)
                    .disabled(
                        !s.rpc.ready
                            || c.requests.busy(Op::Upload)
                            || state.feedback.text.trim().is_empty(),
                    )
                    .on_press(feedback),
            ),
    );
    if let Some(error) = c.requests.error(Op::Upload) {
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
    Some(panel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_logs_keep_color_spans_and_strip_escape_codes_for_plain_export() {
        let raw = "\x1b[2m2026-12-30T05:51:44Z\x1b[0m \x1b[31mERROR\x1b[0m \x1b[2mcodex_core:\x1b[0m failed";
        let parsed = parse_ansi_logs(raw);
        let palette = AnsiPalette::from_kit(kit(true));
        let lines: Vec<_> = parsed.lines().collect();
        assert_eq!(lines.len(), 1);
        assert_eq!(
            lines[0].text(),
            "2026-12-30T05:51:44Z ERROR codex_core: failed"
        );
        assert!(
            !lines[0].resolve_spans(&palette).is_empty(),
            "ANSI color spans must be preserved for UI rendering"
        );
        let exported = plain_logs(raw);
        assert!(!exported.contains('\x1b'));
        assert_eq!(exported, "2026-12-30T05:51:44Z ERROR codex_core: failed");
    }

    #[test]
    fn diagnostics_stderr_container_is_bounded_without_overlapping_following_controls() {
        let mut rt = crate::app().headless_runtime((1100., 800.), rune::Env::new(true, 1.));
        let (server, _rx) = crate::codex::Server::in_memory();
        rt.state.rpc.server = Some(server);
        rt.state.rpc.ready = true;
        for i in 0..25 {
            rt.state.rpc.diagnostics.push_test(&format!(
                "\x1b[2m2026-12-30T05:51:{i:02}Z\x1b[0m \x1b[31mERROR\x1b[0m line {i}: {}",
                "long-stderr-payload ".repeat(12)
            ));
        }
        rt.update(|s, tx| {
            s.settings = true;
            s.tab(crate::config::Tab::Diagnostics, tx);
        });
        rt.frame(0.05);
        let elems = rt.elements();
        let stderr_box = elems
            .iter()
            .find(|e| e.path.ends_with("diagnostics-stderr"))
            .expect("stderr scroll box should render");
        let clear_btn = elems
            .iter()
            .find(|e| e.path.ends_with("clear-drafts"))
            .expect("clear-drafts button should render below stderr");
        assert!(
            stderr_box.rect[3] <= 196.5,
            "stderr box height must stay bounded by max_h(196), got {}",
            stderr_box.rect[3]
        );
        assert!(
            clear_btn.rect[1] >= stderr_box.rect[1] + stderr_box.rect[3] - 1.0,
            "following controls must stay below stderr box: stderr={:?}, clear={:?}",
            stderr_box.rect,
            clear_btn.rect
        );
    }
}
