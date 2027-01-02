use super::*;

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

pub(super) fn model_panel(s: &State) -> El {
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
                Some(pair(0x72dbceff, 0x006358ff)),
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
