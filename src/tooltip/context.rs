use super::*;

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
            (pair(0x72dbceff, 0x006358ff), "缓存输入", self.cached),
            (
                pair(0xa6e5ffff, 0x135692ff),
                "新增输入",
                self.input.saturating_sub(self.cached),
            ),
            (pair(0xccafffff, 0x623b99ff), "输出", self.output),
        ]
    }
    fn bar(&self, count: u64) -> El {
        let mut bar = row().center_y().gap(2.);
        let colors = self.colors();
        let max = self.maximum().unwrap_or_default();
        for i in 0..count {
            let at = (u128::from(max) * u128::from(i) / u128::from(count)) as u64;
            let color = if max == 0 || at >= self.used.unwrap_or_default() {
                tint(0.21)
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
                            label(format!("{rate:.1}%"), 12., 560.)
                                .color(pair(0x72dbceff, 0x006358ff)),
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
