use super::{quota::quota_color, *};

pub(super) fn avatar_monogram(name: &str, tone: Tone, size: f32) -> El {
    let ch = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into());
    let (bg, stroke, ink) = tone.colors();
    el().size(size, size)
        .radius(size / 2.)
        .center()
        .fill(bg)
        .border(1., stroke)
        .child(label(ch, (size * 0.42).max(12.), 640.).color(ink))
}

pub fn sidebar_quota(s: &State) -> Option<El> {
    let quota = s.account.quota.as_ref()?;
    let bucket = &quota.buckets[&quota.default_id];
    if let Some(reason) = bucket.blocked() {
        return Some(
            label("已达上限", 11.5, 550.)
                .color(Tone::Danger.ink())
                .help(reason),
        );
    }
    let window = bucket.primary.as_ref().or(bucket.secondary.as_ref())?;
    let remaining = window.remaining();
    if let Some(error) = s.account.errors.get(&Op::Limits) {
        return Some(
            label(format!("上次 {remaining:.0}%"), 11.5, 550.)
                .color(muted())
                .help(error.clone()),
        );
    }
    let period = window.name("当前窗口");
    Some(
        label(format!("剩余 {remaining:.0}%"), 11.5, 550.)
            .color(quota_color(remaining))
            .help(format!("{period}额度剩余 {remaining:.0}%")),
    )
}

pub fn menu_header(s: &State) -> El {
    let AccountSummary {
        who,
        plan,
        status: (status_text, status_tone),
        ..
    } = account_summary(s);
    let top = row()
        .w_full()
        .center_y()
        .gap(7.)
        .child(avatar_monogram(&who, status_tone, 28.))
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(2.)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(5.)
                        .child(label(&who, 12.5, 580.).grow(1.).shrink().truncate())
                        .children(plan.map(|(text, tone)| badge(text, tone).h(18.).px(6.))),
                )
                .child(
                    label(status_text, 11.5, 490.)
                        .color(status_tone.ink())
                        .truncate(),
                ),
        );
    let mut box_el = col()
        .w_full()
        .gap(7.)
        .radius(10.)
        .fill(Color::WHITE.alpha(0.045))
        .border(0.8, Color::WHITE.alpha(0.08))
        .padding(9.)
        .child(top);
    if let Some(quota) = &s.account.quota {
        let bucket = &quota.buckets[&quota.default_id];
        if let Some(reason) = bucket.blocked() {
            box_el = box_el.child(badge(reason, Tone::Danger));
        } else if let Some(w) = bucket.primary.as_ref().or(bucket.secondary.as_ref()) {
            let remaining = w.remaining();
            let tint = quota_color(remaining);
            let bar = row()
                .w_full()
                .h(4.)
                .radius(2.)
                .fill(Color::WHITE.alpha(0.09))
                .child(el().grow(remaining as f32).h_full().radius(2.).fill(tint))
                .child(el().grow((100. - remaining) as f32));
            box_el = box_el.child(
                col()
                    .w_full()
                    .gap(4.)
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .child(
                                label(w.name("当前窗口"), 11.5, 490.)
                                    .color(Color::WHITE.alpha(0.64))
                                    .grow(1.),
                            )
                            .child(
                                label(format!("剩余 {:.0}%", remaining), 11.5, 600.).color(tint),
                            ),
                    )
                    .child(bar),
            );
        }
    }
    box_el
}
