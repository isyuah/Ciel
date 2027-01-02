use crate::ChatId;
use crate::{State, ui::*};
use rune::{El, ScrollSpec, Tx, col, el, icon, row};
use rune_theme_opencode::icons as ic;
use serde_json::Value;

pub struct Problem {
    pub code: Option<u16>,
    pub retrying: bool,
    pub detail: String,
    expanded: bool,
}
impl Problem {
    pub fn new(error: &Value, retrying: bool) -> Self {
        let message = error["message"].as_str().unwrap_or("请求未完成");
        let mut detail = message.to_owned();
        if let Some(extra) = error["additionalDetails"]
            .as_str()
            .filter(|s| !s.is_empty())
        {
            detail.push('\n');
            detail.push_str(extra);
        }
        let info = &error["codexErrorInfo"];
        let code = info
            .as_object()
            .and_then(|variants| variants.values().find_map(|v| v["httpStatusCode"].as_u64()))
            .or_else(|| error["data"]["httpStatusCode"].as_u64())
            .and_then(|n| u16::try_from(n).ok())
            .or_else(|| match info.as_str() {
                Some("rateLimitExceeded") => Some(429),
                _ => detail
                    .split(|c: char| !c.is_ascii_digit())
                    .find_map(|token| match token {
                        "429" | "502" | "503" | "504" => token.parse().ok(),
                        _ => None,
                    }),
            });
        Self {
            code,
            retrying,
            detail,
            expanded: false,
        }
    }
    pub fn finish(error: &Value, previous: Option<Self>) -> Self {
        let mut problem = Self::new(error, false);
        if let Some(prior) = previous {
            problem.code = problem.code.or(prior.code);
            problem.expanded = prior.expanded;
            if error["message"].is_null() {
                problem.detail = prior.detail;
            }
        }
        problem
    }
    fn attempts(&self) -> Option<(u32, u32)> {
        self.detail.match_indices('/').find_map(|(slash, _)| {
            let left = self.detail[..slash].trim_end();
            let right = self.detail[slash + 1..].trim_start();
            let current = left
                .rsplit(|c: char| !c.is_ascii_digit())
                .next()?
                .parse()
                .ok()?;
            let total = right
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse()
                .ok()?;
            (current > 0 && current <= total).then_some((current, total))
        })
    }
    fn title(&self) -> String {
        let title = match self.code {
            Some(429) => "请求频率受限",
            Some(502) => "网关响应异常",
            Some(503) => "服务暂不可用",
            Some(504) => "网关超时",
            _ => "请求异常",
        };
        let code = self.code.map(|code| format!("{code} ")).unwrap_or_default();
        format!("{code}{title}")
    }
    fn retry_badge(&self) -> Option<String> {
        if !self.retrying {
            return None;
        }
        Some(match self.attempts() {
            Some((n, total)) => format!("正在重试 {n}/{total}"),
            None => "正在重试".into(),
        })
    }
    pub fn view(&self, s: &State) -> El {
        let tone = if self.retrying {
            Tone::Warning
        } else {
            Tone::Danger
        };
        let (bg, stroke, tint) = tone.colors();
        let symbol = if self.retrying {
            &ic::REFRESH
        } else {
            &ic::WARNING
        };
        let mut lead = icon(symbol, 16.).color(tint);
        if self.retrying {
            lead = lead.looping(rune::LoopSpec::rotation(0.9));
        }
        let c = s.current();
        let mut header = row().w_full().gap(8.).center_y().child(lead).child(
            label(self.title(), 13., 560.)
                .color(tint)
                .shrink()
                .truncate(),
        );
        if let Some(retry_text) = self.retry_badge() {
            header = header.child(badge(retry_text, Tone::Warning).key("issue-retrying"));
        }
        header = header.child(el().grow(1.)).child(
            ghost(if self.expanded { "收起" } else { "详情" })
                .h(27.)
                .key("issue-detail")
                .on_press(|s: &mut State| {
                    let p = s.sessions.current_mut().turn_state.issue.as_mut().unwrap();
                    p.expanded = !p.expanded;
                }),
        );
        if !self.retrying && !c.busy() && !c.history.loading && c.turn_state.retry.is_some() {
            header = header.child(
                primary("继续")
                    .h(27.)
                    .px(10.)
                    .help("发送“继续”，接着处理上一轮任务")
                    .key("retry")
                    .on_press(State::retry),
            );
        }
        if !self.retrying {
            header = header.child(
                icon_button(&ic::CLOSE_SMALL, "关闭错误详情")
                    .size(24., 24.)
                    .on_press(|s: &mut State| {
                        let chat = s.sessions.current_mut();
                        chat.turn_state.issue = None;
                        chat.turn_state.retry = None;
                        chat.turn_state.failed = false;
                    }),
            );
        }
        let mut panel = col()
            .key("turn-issue")
            .w_full()
            .gap(6.)
            .px(10.)
            .py(6.)
            .radius(12.)
            .fill(bg)
            .border(1., stroke)
            .child(header);
        if self.expanded {
            let detail_text = self.detail.clone();
            panel = panel.child(
                inset(
                    col()
                        .w_full()
                        .padding(8.)
                        .gap(6.)
                        .child(
                            col()
                                .w_full()
                                .max_h(98.)
                                .scroll(ScrollSpec::default())
                                .child(
                                    label(&self.detail, 12.5, 450.)
                                        .color(muted())
                                        .wrap_anywhere()
                                        .selectable(true),
                                ),
                        )
                        .child(
                            row().w_full().justify_end().child(
                                secondary("复制详情")
                                    .h(26.)
                                    .px(10.)
                                    .key("issue-copy-detail")
                                    .on_press(move |_: &mut State, tx: &mut Tx| {
                                        tx.copy_then(
                                            detail_text.clone(),
                                            |s: &mut State, result, _| match result {
                                                Ok(()) => s.toast("已复制错误详情"),
                                                Err(e) => s.notices.report(e.to_string()),
                                            },
                                        );
                                    }),
                            ),
                        ),
                )
                .key("issue-detail-box"),
            );
        }
        appear(panel)
    }
}
impl State {
    pub fn retry(&mut self, tx: &mut Tx) {
        let id = self.sessions.active;
        let c = &mut self.sessions[id];
        if let Some(options) = c.turn_state.retry.take() {
            c.outbox.next_message += 1;
            let mut draft = crate::chat::Draft::default();
            draft.text.insert("继续");
            c.outbox.queue.push_front(crate::chat::Outgoing {
                id: c.outbox.next_message,
                draft,
                options,
                mode: crate::chat::SendMode::Queue,
            });
            c.outbox.state.resume();
            self.advance(id);
            tx.scroll_to_bottom_instant("timeline");
        }
    }
}

pub fn demo(s: &mut State) {
    crate::timeline::demo(s);
    let c = &mut s.sessions[ChatId(0)];
    c.turn_state.failed = true;
    c.outbox.state.pause();
    let problem = serde_json::json!({"message":"HTTP 503 Service Unavailable","additionalDetails":"The upstream service is temporarily unavailable. Please try again later."});
    c.turn_state.issue = Some(Problem::new(&problem, false));
    c.turn_state.retry = Some(c.input.options.clone());
}
#[test]
fn retry_counts_are_visible_only_while_retrying() {
    let e = serde_json::json!({"message":"HTTP 502","additionalDetails":"Reconnecting... 2 / 5"});
    let retrying = Problem::new(&e, true);
    assert_eq!(retrying.title(), "502 网关响应异常");
    assert_eq!(retrying.retry_badge().as_deref(), Some("正在重试 2/5"));
    let stopped = Problem::new(&e, false);
    assert_eq!(stopped.title(), "502 网关响应异常");
    assert_eq!(stopped.retry_badge(), None);
}
