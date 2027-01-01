use super::column;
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
pub fn preference_rows(s: &State, query: &str) -> Option<El> {
    if !query.is_empty()
        && !"外观颜色强调色界面字号正文代码紧凑舒适消息密度侧边栏模式经典任务待办稍后提醒侧栏会话列表单行双行最近排序按更新按访问"
            .contains(query)
    {
        return None;
    }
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
    let panel = column()
        .child(field(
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
        ))
        .child(scale(s, "全局界面缩放", p.ui_size, 160., "ui"))
        .child(scale(s, "正文字号", p.font_size * 100. / 15., 173., "body"))
        .child(scale(
            s,
            "代码字号",
            p.code_size * 100. / DEFAULT_CODE_SIZE,
            200.,
            "code",
        ))
        .child(field("消息密度", density))
        .child(field(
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
    if p.tasks.enabled {
        return Some(panel);
    }
    let panel = panel
        .child(field(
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
        ))
        .child(field(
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
    Some(panel)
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
