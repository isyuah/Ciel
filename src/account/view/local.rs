use super::*;
use crate::rollout_usage::report::{Cache, Report};
use rune::{Latest, TextEdit};

#[derive(Default)]
pub(in crate::account) struct Local {
    cache: Cache,
    report: Option<Report>,
    scanning: Option<Latest<Cache>>,
    group: usize,
    offset: usize,
    editing: Option<(String, [TextEdit; 3])>,
}
fn scan(s: &mut State) {
    let Some(root) = s.config.home.clone() else {
        s.toast("等待 Codex 提供本地会话目录");
        return;
    };
    let local = &mut s.account.local;
    let job = Latest::new(s.waker.clone().unwrap());
    job.request(std::mem::take(&mut local.cache), move |cache| {
        cache.refresh(root)
    });
    local.scanning = Some(job);
    local.editing = None;
}
pub(in crate::account) fn poll(s: &mut State) -> bool {
    let local = &mut s.account.local;
    let Some(cache) = local.scanning.as_ref().and_then(Latest::take) else {
        return false;
    };
    local.cache = cache;
    local.scanning = None;
    local.report = Some(local.cache.report(&s.prefs.token_prices));
    local.offset = 0;
    true
}
fn save(s: &mut State) {
    let local = &mut s.account.local;
    let (model, fields) = local.editing.as_ref().unwrap();
    let mut rates = [0.; 3];
    for (rate, field) in rates.iter_mut().zip(fields) {
        let Some(value) = field
            .text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.)
        else {
            s.toast("请填写三项非负单价");
            return;
        };
        *rate = value;
    }
    s.prefs.token_prices.insert(model.clone(), rates);
    local.editing = None;
    local.report = Some(local.cache.report(&s.prefs.token_prices));
    s.save_prefs();
}
fn editor(model: &str, fields: &[TextEdit; 3]) -> El {
    let mut panel = inset(col())
        .w_full()
        .padding(10.)
        .gap(7.)
        .child(label(model, 13., 550.).truncate())
        .child(detail("美元 / 百万 Token"));
    for (i, name) in ["普通输入", "缓存输入", "输出"].into_iter().enumerate() {
        panel = panel.child(kv_row(
            name,
            search(&fields[i], &format!("local-rate-{i}"), "单价")
                .w(145.)
                .on_edit_opt(move |s: &mut State| {
                    Some(&mut s.account.local.editing.as_mut()?.1[i])
                }),
        ));
    }
    panel.child(
        row()
            .gap(8.)
            .child(primary("保存单价").on_press(save))
            .child(ghost("取消").on_press(|s: &mut State| s.account.local.editing = None)),
    )
}
const PAGE: usize = 12;
pub(super) fn view(s: &State) -> El {
    let local = &s.account.local;
    let busy = local.scanning.is_some();
    let mut card = section_card().key("local-usage").child(
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(label("本地用量与费用估算", 14., 590.).grow(1.))
            .child(
                secondary(if busy {
                    "正在统计…"
                } else if local.report.is_some() {
                    "刷新统计"
                } else {
                    "统计本地会话"
                })
                .key("scan-usage")
                .disabled(busy || s.config.home.is_none())
                .on_press(scan),
            ),
    );
    let Some(report) = &local.report else {
        return card.child(detail("统计本机活跃和归档会话，在模型页填写供应商单价。"));
    };
    let total = report.total;
    card = card
        .child(
            row()
                .w_full()
                .gap(6.)
                .child(stat_card(
                    "累计 Token",
                    number(total.tokens()),
                    Some(format!("缓存输入 {}", number(total.cached))),
                ))
                .child(stat_card(
                    "估算费用",
                    total.cost(),
                    Some(format!("待定价 {} Token", number(total.unpriced))),
                )),
        )
        .child(segmented(
            segments(
                "usage-group",
                &["按天", "按模型", "按项目"],
                local.group,
                282.,
            )
            .on_pick(|s: &mut State, index, _| {
                let local = &mut s.account.local;
                local.group = index;
                local.offset = 0;
                local.editing = None;
            }),
        ));
    if local.cache.skipped > 0 {
        card = card.child(badge(
            format!("跳过 {} 项不可读记录", local.cache.skipped),
            Tone::Warning,
        ));
    }
    let rows = &report.groups[local.group];
    let mut items = rows.iter().collect::<Vec<_>>();
    if local.group == 0 {
        items.reverse();
    } else {
        items.sort_by_key(|(_, usage)| std::cmp::Reverse(usage.tokens()));
    }
    for (key, &usage) in items.into_iter().skip(local.offset).take(PAGE) {
        let mut line = row()
            .w_full()
            .gap(6.)
            .center_y()
            .child(
                label(key, 13., 520.)
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .truncate()
                    .help(key.clone()),
            )
            .child(badge(usage.cost(), Tone::Neutral));
        if local.group == 1 {
            let model = key.clone();
            line = line.child(ghost("单价").disabled(busy).on_press(move |s: &mut State| {
                let fields = s
                    .prefs
                    .token_prices
                    .get(&model)
                    .map(|rates| rates.map(|v| TextEdit::new(v.to_string())))
                    .unwrap_or_default();
                s.account.local.editing = Some((model.clone(), fields));
            }));
        }
        let mut group = col()
            .key(format!("local-usage-{}-{key}", local.group))
            .gap(4.)
            .w_full()
            .child(line)
            .child(detail(format!(
                "输入 {}，其中缓存 {}，输出 {}",
                number(usage.input),
                number(usage.cached),
                number(usage.output)
            )));
        if let Some((model, fields)) = &local.editing
            && model == key
        {
            group = group.child(editor(model, fields));
        }
        card = card.child(group);
    }
    if rows.len() > PAGE {
        card = card.child(
            row()
                .gap(6.)
                .center_y()
                .child(
                    ghost("上一页")
                        .disabled(local.offset == 0)
                        .on_press(|s: &mut State| s.account.local.offset -= PAGE),
                )
                .child(detail(format!(
                    "{} / {}",
                    1 + local.offset / PAGE,
                    rows.len().div_ceil(PAGE)
                )))
                .child(
                    ghost("下一页")
                        .disabled(local.offset + PAGE >= rows.len())
                        .on_press(|s: &mut State| s.account.local.offset += PAGE),
                ),
        );
    }
    card
}
