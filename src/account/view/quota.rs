use super::*;

pub(super) fn quota_color(remaining: f64) -> Color {
    if remaining <= 10. {
        Color::srgba(0xff7c85ff)
    } else if remaining <= 25. {
        Color::srgba(0xffc966ff)
    } else {
        Color::srgba(0x5ee0b4ff)
    }
}

fn format_reset_clock(reset: i64) -> Option<String> {
    DateTime::from_timestamp(reset, 0)
        .map(|dt| dt.with_timezone(&Local).format("%m-%d %H:%M").to_string())
}

fn quota_window(title: &str, window: &crate::account::quota::Window, now: i64) -> El {
    let remaining = window.remaining();
    let tint = quota_color(remaining);
    let progress = row()
        .w_full()
        .h(7.)
        .radius(3.5)
        .fill(if is_solid() {
            Color::srgba(0x111111ff)
        } else {
            Color::BLACK.alpha(0.34)
        })
        .border(0.8, Color::WHITE.alpha(0.10))
        .child(el().grow(remaining as f32).h_full().radius(3.5).fill(tint))
        .child(el().grow((100. - remaining) as f32));
    let reset_relative = window
        .resets_at
        .map(|at| remaining_time(at as i64, now))
        .unwrap_or_else(|| "重置时间未知".into());
    let reset_clock = window
        .resets_at
        .and_then(|at| format_reset_clock(at as i64));
    col()
        .w_full()
        .gap(6.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(badge(title, Tone::Neutral))
                .child(el().grow(1.))
                .child(label(format!("剩余 {:.0}%", remaining), 14., 640.).color(tint)),
        )
        .child(progress)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(
                    label(reset_relative, 11.5, 470.)
                        .color(Color::WHITE.alpha(0.6))
                        .grow(1.),
                )
                .children(reset_clock.map(|clock| {
                    label(format!("预计 {clock} 重置"), 11.5, 500.)
                        .font(TextStyle::new(11.5, 500.).mono())
                        .color(Color::WHITE.alpha(0.54))
                })),
        )
}
fn remaining_time(reset: i64, now: i64) -> String {
    let remaining = reset.saturating_sub(now);
    if remaining <= 0 {
        return "等待服务器刷新".into();
    }
    let days = remaining / 86400;
    let hours = remaining / 3600 % 24;
    let minutes = remaining % 3600 / 60;
    if days > 0 {
        format!("{days} 天 {hours} 小时后重置")
    } else if hours > 0 {
        format!("{hours} 小时 {minutes} 分钟后重置")
    } else {
        format!("{minutes} 分 {} 秒后重置", remaining % 60)
    }
}
pub(super) fn quota(s: &State) -> El {
    let Some(snapshot) = &s.account.quota else {
        return section_card()
            .child(label("使用限额", 13.5, 590.))
            .child(fail(s, Op::Limits).unwrap_or_else(|| detail("正在读取用量…")));
    };
    let mut body = section_card().child(
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(label("使用限额", 13.5, 590.))
            .children(
                snapshot
                    .plan_type()
                    .map(|p| badge(plan_name(p), plan_tone(p))),
            )
            .child(el().grow(1.))
            .child(
                ghost("刷新")
                    .h(26.)
                    .disabled(s.account.busy() || s.account.pending.contains_key(&Op::Limits))
                    .on_press(|s: &mut State| {
                        crate::account::load_usage(s, std::time::Instant::now())
                    }),
            ),
    );
    if snapshot.allowed == Some(false) {
        body = body.child(
            row()
                .w_full()
                .center_y()
                .gap(7.)
                .radius(9.)
                .fill(Tone::Warning.colors().0)
                .border(0.8, Tone::Warning.colors().1)
                .px(10.)
                .py(7.)
                .child(icon(&ic::WARNING, 14.).color(Tone::Warning.ink()))
                .child(
                    label("当前套餐用量暂不可用，请检查账户状态。", 12.5, 500.)
                        .color(Tone::Warning.colors().2),
                ),
        );
    }
    for (id, bucket) in &snapshot.buckets {
        let name = bucket
            .limit_name
            .as_deref()
            .filter(|name| !name.is_empty())
            .unwrap_or(if id == &snapshot.default_id {
                "Codex 额度"
            } else {
                id
            });
        let blocked = bucket.blocked();
        let mut section = inset(col().w_full().gap(10.).padding(11.)).child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(label(name, 13., 580.).grow(1.))
                .child(if let Some(reason) = blocked {
                    badge(reason, Tone::Danger)
                } else {
                    badge("正常可用", Tone::Success)
                }),
        );
        if bucket.primary.is_none()
            && bucket.secondary.is_none()
            && bucket.individual_limit.is_none()
            && bucket.credits.is_none()
        {
            section = section.child(detail("暂无额度信息"));
        }
        if let Some(primary) = &bucket.primary {
            section = section.child(quota_window(
                &primary.name("当前窗口"),
                primary,
                s.account.now,
            ));
        }
        if let Some(secondary) = &bucket.secondary {
            if bucket.primary.is_some() {
                section = section.child(divider());
            }
            section = section.child(quota_window(
                &secondary.name("较长窗口"),
                secondary,
                s.account.now,
            ));
        }
        if let Some(credits) = &bucket.credits {
            let (balance, tone) = if credits.unlimited {
                ("不限量".to_owned(), Tone::Success)
            } else if let Some(v) = credits.balance.as_deref() {
                (v.to_owned(), Tone::Accent)
            } else if credits.has_credits {
                ("有可用额度".into(), Tone::Success)
            } else {
                ("无附加额度".into(), Tone::Neutral)
            };
            section = section
                .child(divider())
                .child(kv_row("附加 Credits", badge(balance, tone)));
        }
        if let Some(limit) = &bucket.individual_limit {
            let unit = if limit.unit.as_deref() == Some("usd") {
                "美元"
            } else {
                "点数"
            };
            section = section.child(divider());
            if limit.limit == "unlimited" {
                section = section.child(kv_text(
                    "个人支出上限",
                    format!("不限额（已用 {} {unit}）", limit.used),
                ));
            } else {
                section = section.child(kv_text(
                    "个人支出上限",
                    format!(
                        "{} / {} {unit}（剩余 {:.0}%，{}）",
                        limit.used,
                        limit.limit,
                        limit.remaining_percent.clamp(0., 100.),
                        remaining_time(limit.resets_at as i64, s.account.now)
                    ),
                ));
            }
        }
        body = body.child(section);
    }
    if let Some(count) = snapshot.reset_credits.filter(|count| *count > 0) {
        body = body.child(kv_row(
            "可用重置额度",
            badge(format!("{count} 次"), Tone::Accent),
        ));
    }
    if let Some(error) = fail(s, Op::Limits) {
        body = body.child(error);
    }
    body
}
