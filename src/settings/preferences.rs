use super::field;
use crate::{State, preferences::DEFAULT_CODE_SIZE, ui};
use rune::El;
use rune_kit::Slider;
use rune_theme_opencode::kit;

fn save(s: &mut State, tx: &mut rune::Tx) {
    s.prefs.apply(tx);
    s.save_prefs();
}
fn scale(s: &State, title: &'static str, value: f32, limit: f32, key: &'static str) -> El {
    let _ = s;
    rune::col()
        .w_full()
        .gap(5.)
        .child(
            rune::row()
                .w_full()
                .justify_between()
                .child(ui::label(title, 14., 500.))
                .child(ui::label(format!("{value:.0}%"), 13., 530.).color(ui::accent())),
        )
        .child(
            Slider::new(title, value)
                .range(70.0..=limit)
                .step(5.0)
                .label(title)
                .hide_label()
                .fill()
                .on_change(move |s: &mut State, v, tx| {
                    match key {
                        "ui" => s.prefs.ui_size = v,
                        "body" => s.prefs.font_size = 15. * v / 100.,
                        "code" => s.prefs.code_size = DEFAULT_CODE_SIZE * v / 100.,
                        _ => unreachable!(),
                    }
                    s.save_prefs();
                    if key == "body" {
                        for chat in s.sessions.iter_mut() {
                            chat.history.invalidate_all();
                        }
                    }
                    let _ = tx;
                })
                .build(kit(true))
                .w_full(),
        )
}
pub(crate) fn appearance(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    let p = &s.prefs;
    let densities = ["舒适", "紧凑"];
    let density = ui::segmented(
        ui::segments(
            "preference-density",
            &densities,
            usize::from(p.compact),
            160.,
        )
        .on_pick(|s: &mut State, index, tx| {
            s.prefs.compact = index == 1;
            save(s, tx);
        }),
    );
    if matches("强调色 颜色 accent") {
        rows.push(field(
            "强调色",
            rune::row()
                .center_y()
                .gap(8.)
                .child(
                    ui::search(
                        &s.config.accent_input,
                        "preference-accent",
                        "十六进制颜色，例如 #8b7dff",
                    )
                    .w(220.)
                    .on_edit(|s: &mut State| &mut s.config.accent_input)
                    .on_submit(|s: &mut State, tx: &mut rune::Tx| {
                        if !s.config.accent_input.is_composing()
                            && let Some(color) = parse_color(&s.config.accent_input.text)
                        {
                            s.prefs.accent = color;
                            save(s, tx);
                        }
                    }),
                )
                .child(
                    ui::secondary("应用")
                        .h(36.)
                        .px(13.)
                        .disabled(parse_color(&s.config.accent_input.text).is_none())
                        .on_press(|s: &mut State, tx: &mut rune::Tx| {
                            if let Some(color) = parse_color(&s.config.accent_input.text) {
                                s.prefs.accent = color;
                                save(s, tx);
                            }
                        }),
                ),
        ));
    }
    if matches("全局界面缩放 ui_size 界面大小") {
        rows.push(scale(s, "全局界面缩放", p.ui_size, 160., "ui"));
    }
    if matches("正文字号 font_size") {
        rows.push(scale(s, "正文字号", p.font_size * 100. / 15., 173., "body"));
    }
    if matches("代码字号 code_size") {
        rows.push(scale(
            s,
            "代码字号",
            p.code_size * 100. / DEFAULT_CODE_SIZE,
            200.,
            "code",
        ));
    }
    if matches("消息密度 舒适 紧凑 compact") {
        rows.push(field("消息密度", density));
    }
}

pub(crate) fn sessions(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    let p = &s.prefs;
    if matches("侧边栏模式 侧栏模式 经典 任务 待办 稍后提醒") {
        rows.push(field(
            "侧边栏模式",
            ui::segmented(
                ui::segments(
                    "sidebar-mode",
                    &["经典", "任务 Beta"],
                    usize::from(p.tasks.enabled),
                    184.,
                )
                .segment_key(0, "sidebar-classic")
                .segment_key(1, "sidebar-tasks")
                .on_pick(crate::sidebar::set_task_mode),
            )
            .help(
                "首次启用时，空闲的历史会话会归入「已完成」。可随时重新打开，或直接发送消息继续。",
            ),
        ));
    }
    if p.tasks.enabled {
        return;
    }
    if matches("侧栏会话列表 单行 双行 detailed_sessions") {
        rows.push(field(
            "侧栏会话列表",
            ui::segmented(
                ui::segments(
                    "preference-sessions",
                    &["单行", "双行"],
                    usize::from(p.detailed_sessions),
                    160.,
                )
                .on_pick(|s: &mut State, index, _| {
                    s.prefs.detailed_sessions = index == 1;
                    s.nav.invalidate();
                    s.save_prefs();
                }),
            ),
        ));
    }
    if matches("侧栏最近排序 按更新 按访问 recent_by_visit") {
        rows.push(field(
            "侧栏「最近」排序",
            ui::segmented(
                ui::segments(
                    "preference-recent-sort",
                    &["按更新", "按访问"],
                    usize::from(p.recent_by_visit),
                    160.,
                )
                .segment_key(0, "recent-by-update")
                .segment_key(1, "recent-by-visit")
                .on_pick(|s: &mut State, index, _| {
                    crate::sidebar::set_recent_by_visit(s, index == 1);
                }),
            )
            .help("按更新时，发送消息或收到回复会让对话前移。按访问时，打开对话就会前移。"),
        ));
    }
}

fn parse_color(input: &str) -> Option<u32> {
    let raw = input
        .trim()
        .strip_prefix('#')
        .or_else(|| input.trim().strip_prefix("0x"))
        .unwrap_or(input.trim());
    let value = match raw.len() {
        6 => u32::from_str_radix(raw, 16).ok()? << 8 | 0xff,
        8 => u32::from_str_radix(raw, 16).ok()?,
        _ => return None,
    };
    ((value >> 24) & 0xff >= 0x20 && (value & 0xff) > 0).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accent_requires_readable_opaque_color() {
        assert!(parse_color("#8b7dff").is_some());
        assert!(parse_color("#000000").is_none());
        assert!(parse_color("#ffffff80").is_some());
        assert!(parse_color("red").is_none());
    }
}
