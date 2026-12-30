use crate::ChatId;
use crate::Menu;
use crate::{State, ui::*};
use rune::{Align, Color, El, Icon, Side, el, icon, row, tok::motion};
use rune_theme_opencode::icons as ic;
use std::{path::PathBuf, time::Duration};

#[derive(Clone, PartialEq)]
pub enum Tip {
    Project(PathBuf),
    Thread(ChatId),
    Prompt(ChatId, usize),
    Context,
    Model,
}
pub fn thread_panel(s: &State, id: ChatId, panel: El) -> El {
    let c = &s.sessions[id];
    let status = if c.meta.status == "waitingOnUserInput"
        || c.turn_state
            .approvals
            .iter()
            .any(|request| request.is_question())
    {
        "等待输入"
    } else if c.waiting() {
        "等待审批"
    } else if c.turn_state.failed || c.meta.status == "systemError" {
        "出错"
    } else if c.busy() || c.meta.status == "active" {
        "进行中"
    } else if s.has_draft(c) {
        "草稿"
    } else {
        "空闲"
    };
    let mut panel = panel.child(heading(&ic::NEW_SESSION, &c.title(), status));
    if !c.meta.preview.is_empty() && c.meta.preview != c.title() {
        panel = panel.child(description(&c.meta.preview, 170));
    }
    panel = panel
        .child(rule())
        .child(detail(&ic::FOLDER, &c.workspace.project.to_string_lossy()));
    if !c.workspace.branch.is_empty() {
        panel = panel.child(detail(&ic::BRANCH, &c.workspace.branch));
    }
    panel
}
impl Tip {
    pub fn bind(self, element: El) -> El {
        let delay = match self {
            Self::Prompt(..) => 0,
            Self::Context | Self::Model => 160,
            _ => 320,
        };
        element
            .hover_delays(Duration::from_millis(delay), Duration::ZERO)
            .on_hover_change(move |s: &mut State, inside, _| {
                if inside && s.menu.is_none() {
                    s.tip = Some(self.clone());
                } else if s.tip.as_ref() == Some(&self) {
                    s.tip = None;
                }
            })
    }
    pub fn card(&self, s: &State) -> Option<El> {
        let (anchor, body) = match self {
            Self::Context => return Some(context(s).panel()),
            Self::Model => return Some(model_panel(s)),
            Self::Project(path) => {
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy();
                let count = s
                    .sessions
                    .iter()
                    .filter(|c| {
                        c.meta.thread.is_some()
                            && !c.workspace.loose
                            && c.workspace.project == *path
                    })
                    .count();
                let panel = card()
                    .child(heading(&ic::FOLDER, &name, &format!("{count} 个对话")))
                    .child(description(&path.to_string_lossy(), 190));
                (format!("nav-{}", path.display()), panel)
            }
            Self::Thread(id) => (format!("nav-{id}"), thread_panel(s, *id, card())),
            Self::Prompt(id, i) => {
                let h = &s.sessions[*id].history;
                let msg = &h.items[*h.prompts.get(*i)?];
                let panel = card()
                    .child(heading(
                        &ic::NEW_SESSION,
                        "我的提问",
                        &format!("{} / {}", i + 1, h.prompts.len()),
                    ))
                    .child(description(
                        if msg.body.is_empty() {
                            "附件消息"
                        } else {
                            &msg.body
                        },
                        280,
                    ));
                (format!("mark-{id}-{i}"), panel)
            }
        };
        Some(reveal(body, Side::Right).anchored_fit(&anchor, Side::Right, Align::Center, 9.))
    }
}
fn card() -> El {
    floating_panel()
        .key("info-card")
        .scroll(rune::ScrollSpec::default())
        .w(314.)
        .padding(15.)
        .gap(9.)
}
fn heading(symbol: &'static Icon, title: &str, suffix: &str) -> El {
    row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(icon(symbol, 15.).color(accent()))
        .child(label(title, 14., 620.).grow(1.).shrink().truncate())
        .child(label(suffix, 12., 520.).color(accent()))
}
fn description(value: &str, limit: usize) -> El {
    let mut chars = value
        .split_whitespace()
        .take(limit)
        .collect::<Vec<_>>()
        .join(" ");
    if let Some((end, _)) = chars.char_indices().nth(limit) {
        chars.truncate(end);
        chars.push('…');
    }
    label(chars, 13., 460.)
        .color(muted())
        .w_full()
        .wrap_anywhere()
}
fn detail(symbol: &'static Icon, caption: &str) -> El {
    row()
        .center_y()
        .gap(7.)
        .child(icon(symbol, 13.).color(muted()))
        .child(label(caption, 12., 500.).color(muted()).shrink().truncate())
}
fn rule() -> El {
    el().w_full().h(1.).fill(Color::WHITE.alpha(0.11))
}

pub struct Context {
    full: Option<u64>,
    limit: Option<u64>,
    compact: bool,
    used: Option<u64>,
    cached: u64,
    input: u64,
    output: u64,
    reasoning: u64,
    total_input: u64,
    total_cached: u64,
    total_output: u64,
    total_reasoning: u64,
}
pub fn cache_hit_rate(cached: u64, input: u64) -> Option<f64> {
    (input > 0).then(|| cached.min(input) as f64 * 100. / input as f64)
}
pub fn context(s: &State) -> Context {
    let usage = &s.current().runtime.usage.unwrap_or_default();
    let last = &usage.last;
    let total = &usage.total;
    let full = s.config.context_window(s.model_name(), usage);
    let limit = s.config.auto_compact_limit(s.model_name(), usage);
    Context {
        full,
        limit,
        compact: s.prefs.compact_meter && limit.is_some(),
        used: last.total,
        cached: last.cached.unwrap_or_default(),
        input: last.input.unwrap_or_default(),
        output: last.output.unwrap_or_default(),
        reasoning: last.reasoning.unwrap_or_default(),
        total_input: total.input.unwrap_or_default(),
        total_cached: total.cached.unwrap_or_default(),
        total_output: total.output.unwrap_or_default(),
        total_reasoning: total.reasoning.unwrap_or_default(),
    }
}
impl Context {
    fn maximum(&self) -> Option<u64> {
        if self.compact { self.limit } else { self.full }
    }
    pub fn percent(&self) -> Option<f64> {
        Some(self.used? as f64 * 100. / self.maximum()? as f64)
    }
    pub fn warning_ratio(&self) -> Option<f64> {
        let threshold = self.full.into_iter().chain(self.limit).min()?;
        Some(self.used? as f64 / threshold as f64)
    }
    fn colors(&self) -> [(Color, &'static str, u64); 3] {
        [
            (Color::srgba(0x72dbceff), "缓存输入", self.cached),
            (
                Color::srgba(0xa6e5ffff),
                "新增输入",
                self.input.saturating_sub(self.cached),
            ),
            (Color::srgba(0xccafffff), "输出", self.output),
        ]
    }
    fn bar(&self, count: u64) -> El {
        let mut bar = row().center_y().gap(2.);
        let colors = self.colors();
        let max = self.maximum().unwrap_or_default();
        for i in 0..count {
            let at = (u128::from(max) * u128::from(i) / u128::from(count)) as u64;
            let color = if max == 0 || at >= self.used.unwrap_or_default() {
                Color::WHITE.alpha(0.21)
            } else if at < self.cached {
                colors[0].0
            } else if at < self.input {
                colors[1].0
            } else {
                colors[2].0
            };
            bar = bar.child(
                el().size(3., if count > 16 { 14. } else { 10. })
                    .radius(1.5)
                    .fill(color)
                    .motion(motion::SNAPPY),
            );
        }
        bar
    }
    pub fn trigger(&self) -> El {
        Tip::Context.bind(
            self.bar(16)
                .h(28.)
                .key("context")
                .role("button")
                .label("上下文用量")
                .focusable(true)
                .on_press(|s: &mut State| {
                    s.tip = None;
                    s.menu = Some(Menu::Context);
                }),
        )
    }
    pub fn panel(&self) -> El {
        let percent = self
            .percent()
            .map(|n| format!("{n:.1}%"))
            .unwrap_or_default();
        let mut panel = reveal(card(), Side::Top)
            .anchored_fit("context", Side::Top, Align::Center, 12.)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(6.)
                    .child(icon(&ic::STATUS, 16.).color(accent()))
                    .child(label("上下文", 14., 620.))
                    .child(
                        badge(
                            if self.compact {
                                "压缩阈值"
                            } else {
                                "模型窗口"
                            },
                            Tone::Neutral,
                        )
                        .h(20.)
                        .px(7.),
                    )
                    .child(el().grow(1.))
                    .child(label(&percent, 13., 560.).color(muted())),
            );
        if let Some(used) = self.used {
            panel = panel
                .child(
                    row()
                        .center_y()
                        .gap(6.)
                        .child(label(number(used), 21., 610.))
                        .child(label("tokens", 12., 500.).color(muted())),
                )
                .child(self.bar(57));
            for (color, name, value) in self.colors() {
                panel = panel.child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(8.)
                        .child(el().size(3., 11.).radius(1.5).fill(color))
                        .child(label(name, 13., 490.).color(muted()).grow(1.))
                        .child(label(number(value), 13., 540.)),
                );
            }
            if self.reasoning > 0 {
                panel = panel.child(
                    row()
                        .w_full()
                        .center_y()
                        .pl(11.)
                        .child(label("其中思考输出", 12., 460.).color(muted()).grow(1.))
                        .child(label(number(self.reasoning), 12., 510.).color(muted())),
                );
            }
        } else {
            panel = panel.child(description("等待模型返回用量", 32));
        }
        let total_cache_rate = cache_hit_rate(self.total_cached, self.total_input);
        if total_cache_rate.is_some() || self.total_reasoning > 0 || self.total_output > 0 {
            panel = panel.child(rule());
            if let Some(rate) = total_cache_rate {
                panel = panel.child(
                    row()
                        .w_full()
                        .child(label("累计缓存命中率", 12., 480.).color(muted()).grow(1.))
                        .child(
                            label(format!("{rate:.1}%"), 12., 560.).color(Color::srgba(0x72dbceff)),
                        ),
                );
            }
            if self.total_reasoning > 0 {
                panel = panel.child(
                    row()
                        .w_full()
                        .child(label("累计思考输出", 12., 480.).color(muted()).grow(1.))
                        .child(label(number(self.total_reasoning), 12., 530.)),
                );
            }
            if self.total_input > 0 {
                panel = panel.child(
                    row()
                        .w_full()
                        .child(label("累计输入", 12., 480.).color(muted()).grow(1.))
                        .child(label(number(self.total_input), 12., 530.)),
                );
            }
            if self.total_output > 0 {
                panel = panel.child(
                    row()
                        .w_full()
                        .child(label("累计输出", 12., 480.).color(muted()).grow(1.))
                        .child(label(number(self.total_output), 12., 530.)),
                );
            }
        }
        panel = panel.child(rule());
        for (name, value, missing) in [
            ("模型窗口", self.full, "未知"),
            ("自动压缩阈值", self.limit, "未设置"),
        ] {
            panel = panel.child(
                row()
                    .w_full()
                    .child(label(name, 12., 480.).color(muted()).grow(1.))
                    .child(label(
                        value.map(number).unwrap_or_else(|| missing.into()),
                        12.,
                        530.,
                    )),
            );
        }
        panel
    }
}

fn last_turn_duration_ms(s: &State) -> Option<u64> {
    let c = s.current();
    if let Some(ms) = c.runtime.metrics.last_duration_ms {
        return Some(ms);
    }
    let answer = c
        .history
        .items
        .iter()
        .rev()
        .find(|item| item.kind == crate::items::Kind::Reply)?;
    c.history
        .turns
        .get(answer.turn())?
        .duration_ms(Some(answer))
}

fn stat_row(name: &str, value: String, ink: Option<Color>) -> El {
    let mut val = label(value, 12.5, 550.);
    if let Some(color) = ink {
        val = val.color(color);
    }
    row()
        .w_full()
        .center_y()
        .child(label(name, 12., 480.).color(muted()).grow(1.))
        .child(val)
}

fn model_panel(s: &State) -> El {
    let summary = crate::picker::current_summary(s);
    let c = s.current();
    let last = c.runtime.usage.unwrap_or_default().last;
    let last_cache_rate = cache_hit_rate(
        last.cached.unwrap_or_default(),
        last.input.unwrap_or_default(),
    );
    let tps = c.runtime.metrics.last_tps;
    let duration_ms = last_turn_duration_ms(s);

    let mut header = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(icon(&ic::MODELS, 15.).color(accent()))
        .child(
            label(&summary.display, 14., 620.)
                .grow(1.)
                .shrink()
                .truncate(),
        );
    if !summary.effort.is_empty() {
        header = header.child(badge(&summary.effort, Tone::Neutral).h(20.).px(7.));
    }
    if !summary.speed.is_empty() {
        header = header.child(badge(&summary.speed, Tone::Success).h(20.).px(7.));
    }
    let mut panel = reveal(card().key("model-info-card"), Side::Top)
        .anchored_fit("model", Side::Top, Align::Center, 12.)
        .child(header);
    if !summary.id.is_empty() && summary.id != summary.display {
        panel = panel.child(
            label(&summary.id, 12., 460.)
                .color(muted())
                .w_full()
                .truncate(),
        );
    }
    if let Some(route) = &c.runtime.route {
        let (provider, short) = route.split_model();
        let actual_name = crate::picker::route_model_display(s, route);
        let mut route_head = row()
            .w_full()
            .center_y()
            .gap(6.)
            .child(label("实际路由", 12., 580.).color(muted()))
            .child(badge("Magpie", Tone::Accent).h(19.).px(6.));
        if !route.done {
            route_head = route_head.child(badge("进行中", Tone::Neutral).h(19.).px(6.));
        } else if let Some(code) = route.status.filter(|&code| code >= 400) {
            route_head =
                route_head.child(badge(format!("HTTP {code}"), Tone::Danger).h(19.).px(6.));
        }
        panel =
            panel
                .child(rule())
                .child(route_head)
                .child(stat_row("实际模型", actual_name, None));
        if let Some(provider) = provider {
            panel = panel.child(stat_row("实际供应商", provider.to_owned(), Some(accent())));
        }
        if let Some(effort) = &route.effort {
            panel = panel.child(stat_row(
                "实际推理强度",
                crate::picker::effort_name(effort).to_owned(),
                None,
            ));
        }
        if let Some(served) = &route.served
            && !served.eq_ignore_ascii_case(short)
        {
            panel = panel.child(stat_row("上游声明", served.clone(), Some(muted())));
        }
    }
    if tps.is_some() || last_cache_rate.is_some() || duration_ms.is_some() {
        panel = panel.child(rule());
        if let Some(rate) = tps {
            panel = panel.child(stat_row(
                "实时速率",
                format!("{rate:.1} tok/s"),
                Some(accent()),
            ));
        }
        if let Some(rate) = last_cache_rate {
            panel = panel.child(stat_row(
                "上轮缓存命中率",
                format!("{rate:.1}%"),
                Some(Color::srgba(0x72dbceff)),
            ));
        }
        if let Some(ms) = duration_ms {
            panel = panel.child(stat_row(
                "上轮用时",
                crate::timing::format_duration(ms),
                None,
            ));
        }
    } else {
        panel = panel
            .child(rule())
            .child(description("暂无本轮运行统计", 32));
    }
    panel
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::{Duration, Instant};

    #[test]
    fn cache_hit_rate_handles_zero_and_clamps_overflow() {
        assert_eq!(cache_hit_rate(0, 0), None);
        assert_eq!(cache_hit_rate(150_000, 200_000), Some(75.0));
        assert_eq!(cache_hit_rate(250_000, 200_000), Some(100.0));
    }

    #[test]
    fn stream_metrics_excludes_tool_execution_time_from_tps() {
        let mut metrics = crate::chat::StreamMetrics::default();
        let t0 = Instant::now();
        metrics.on_turn_start(t0);
        // 0.5s of reasoning streaming
        metrics.on_delta(t0);
        metrics.on_delta(t0 + Duration::from_millis(500));
        // Tool starts -> closes burst; 10s tool execution produces no deltas
        metrics.close_burst();
        // 0.5s of final answer streaming
        metrics.on_delta(t0 + Duration::from_secs(11));
        metrics.on_delta(t0 + Duration::from_millis(11_500));
        metrics.on_usage(&crate::chat::TokenUsage::parse(
            &json!({"last": {"outputTokens": 120}}),
        ));
        metrics.on_turn_end(t0 + Duration::from_secs(12));

        let tps = metrics.last_tps.expect("should compute streaming tps");
        assert!((tps - 120.0).abs() < 1.0, "expected ~120 tok/s, got {tps}");
        assert_eq!(metrics.last_duration_ms, Some(12_000));
    }

    #[test]
    fn magpie_route_displays_arrow_without_mutating_user_selection_and_clears_on_pick() {
        let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
        rt.update(|s, _| {
            s.config.models = vec![
                json!({"model":"group/auto-route","displayName":"Auto-Route","defaultReasoningEffort":"medium","supportedReasoningEfforts":[{"reasoningEffort":"medium"},{"reasoningEffort":"high"}]}),
                json!({"model":"anzhiyu/gpt-6.3-astra","displayName":"GPT-6.3 Astra","defaultReasoningEffort":"high","supportedReasoningEfforts":[{"reasoningEffort":"medium"},{"reasoningEffort":"high"}]}),
            ];
            s.sessions[ChatId(0)].input.options.model = Some("group/auto-route".into());
            s.sessions[ChatId(0)].input.options.effort = Some("medium".into());
            s.sessions[ChatId(0)].runtime.route = Some(crate::magpie::Route {
                seq: 42,
                id: Some(7),
                model: "anzhiyu/gpt-6.3-astra".into(),
                effort: Some("high".into()),
                served: Some("gpt-6.3-astra".into()),
                done: true,
                status: Some(200),
            });
            s.tip = Some(Tip::Model);
        });
        rt.frame(0.05);
        assert!(rt.find("model-asked").is_some());
        assert!(rt.find("model-route-arrow").is_some());
        assert!(rt.find("model-actual").is_some());
        assert!(rt.find("model-info-card").is_some());
        // Original user selection must never be overwritten by Magpie route info.
        assert_eq!(
            rt.state.current().input.options.model.as_deref(),
            Some("group/auto-route")
        );
        assert_eq!(
            rt.state.current().input.options.effort.as_deref(),
            Some("medium")
        );

        // Manually picking a different model clears stale route display.
        rt.click("model");
        rt.frame(0.05);
        rt.click("model-anzhiyu/gpt-6.3-astra");
        rt.frame(0.05);
        assert!(rt.state.current().runtime.route.is_none());
        assert!(rt.find("model-route-arrow").is_none());
        assert!(rt.find("model-selected").is_some());
    }
}
