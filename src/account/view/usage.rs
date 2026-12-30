use super::*;

fn compact_tokens(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.2}B", n as f64 / 1_000_000_000.)
    } else if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.)
    } else {
        n.to_string()
    }
}

fn format_duration_sec(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let secs = seconds % 60;
    if hours > 0 {
        format!("{hours}h {minutes}m")
    } else if minutes > 0 {
        format!("{minutes}m {secs}s")
    } else {
        format!("{secs}s")
    }
}

pub(super) fn usage(s: &State) -> El {
    let Some(usage) = &s.account.usage else {
        return section_card()
            .child(label("近期用量", 13.5, 590.))
            .child(fail(s, Op::Usage).unwrap_or_else(|| detail("正在读取 Token 统计…")));
    };
    let summary = &usage.summary;
    let days = usage.daily_usage_buckets.as_deref().unwrap_or_default();
    let mut body = section_card().child(
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(label("近期用量", 13.5, 590.).grow(1.))
            .children(
                (!days.is_empty())
                    .then(|| badge(format!("近 {} 个活跃日", days.len().min(14)), Tone::Neutral)),
            ),
    );
    let mut top_stats = row().w_full().gap(8.);
    let mut has_top = false;
    if let Some(tokens) = summary.lifetime_tokens {
        top_stats = top_stats.child(stat_card(
            "累计 Token",
            compact_tokens(tokens),
            Some(number(tokens)),
        ));
        has_top = true;
    }
    if let Some(tokens) = summary.peak_daily_tokens {
        top_stats = top_stats.child(stat_card(
            "单日峰值",
            compact_tokens(tokens),
            Some(number(tokens)),
        ));
        has_top = true;
    }
    if has_top {
        body = body.child(top_stats);
    }

    let mut bottom_stats = row().w_full().gap(8.);
    let mut has_bottom = false;
    if summary.longest_streak_days.is_some() || summary.current_streak_days.is_some() {
        let longest = summary.longest_streak_days.unwrap_or(0);
        let current = summary.current_streak_days.unwrap_or(0);
        bottom_stats = bottom_stats.child(stat_card(
            "最长连续活跃",
            format!("{longest} 天"),
            Some(format!("当前连续 {current} 天")),
        ));
        has_bottom = true;
    }
    if let Some(seconds) = summary.longest_running_turn_sec {
        bottom_stats = bottom_stats.child(stat_card(
            "最长单轮耗时",
            format_duration_sec(seconds),
            Some(format!("{} 分 {} 秒", seconds / 60, seconds % 60)),
        ));
        has_bottom = true;
    }
    if has_bottom {
        body = body.child(bottom_stats);
    }

    if !days.is_empty() {
        let recent: Vec<_> = days
            .iter()
            .rev()
            .take(14)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let peak = recent.iter().map(|d| d.tokens).max().unwrap_or(1).max(1);
        let sum: u64 = recent.iter().map(|d| d.tokens).sum();
        let mut bars = row().w_full().h(76.).gap(5.).items_end();
        for (idx, day) in recent.iter().enumerate() {
            let ratio = (day.tokens as f64 / peak as f64).clamp(0., 1.);
            let height = ((ratio * 64.) as f32).max(5.);
            let is_peak = day.tokens == peak;
            let fill = if is_peak {
                Color::srgba(0x7aa8ffff)
            } else if idx + 1 == recent.len() {
                Color::srgba(0x5ee0b4dd)
            } else {
                Color::WHITE.alpha(0.28)
            };
            bars = bars.child(
                col()
                    .grow(1.)
                    .h_full()
                    .justify_end()
                    .help(format!("{} · {} Token", day.start_date, number(day.tokens)))
                    .child(
                        el().w_full()
                            .h(height)
                            .radius(4.)
                            .fill(fill)
                            .hover_fill(Color::srgba(0x9bc4ffff)),
                    ),
            );
        }
        let first_date = recent.first().map(|d| d.start_date.as_str()).unwrap_or("");
        let last_date = recent.last().map(|d| d.start_date.as_str()).unwrap_or("");
        let chart_card = inset(col())
            .w_full()
            .gap(8.)
            .padding(11.)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(
                        label("每日 Token 趋势", 12., 550.)
                            .color(Color::WHITE.alpha(0.75))
                            .grow(1.),
                    )
                    .child(
                        label(format!("区间合计 {}", compact_tokens(sum)), 11.5, 510.)
                            .font(TextStyle::new(11.5, 510.).mono())
                            .color(Color::WHITE.alpha(0.58)),
                    ),
            )
            .child(bars)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(
                        label(first_date, 11., 470.)
                            .font(TextStyle::new(11., 470.).mono())
                            .color(Color::WHITE.alpha(0.5))
                            .grow(1.),
                    )
                    .child(
                        label(last_date, 11., 470.)
                            .font(TextStyle::new(11., 470.).mono())
                            .color(Color::WHITE.alpha(0.5)),
                    ),
            );
        body = body.child(chart_card);
    } else if !has_top && !has_bottom {
        body = body.child(detail("暂无 Token 统计。"));
    }
    if let Some(error) = fail(s, Op::Usage) {
        body = body.child(error);
    }
    body
}
