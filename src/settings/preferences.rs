use super::field;
use crate::{
    State,
    preferences::{DEFAULT_ACCENT, DEFAULT_CODE_SIZE},
    ui,
};
use rune::{Color, El, TextEdit};
use rune_kit::Slider;

const ACCENT_PRESETS: [(&str, u32); 8] = [
    ("跟随主题", DEFAULT_ACCENT),
    ("淡紫", 0x8b7dffff),
    ("晴空蓝", 0x4da3ffff),
    ("青碧", 0x2dd4bfff),
    ("翠绿", 0x4ade80ff),
    ("琥珀", 0xfbbf24ff),
    ("珊瑚橙", 0xfb923cff),
    ("绯红", 0xf87171ff),
];

fn save(s: &mut State, tx: &mut rune::Tx) {
    s.prefs.apply(tx);
    s.save_prefs();
}

fn swatch_color(color: u32) -> Color {
    if color == DEFAULT_ACCENT {
        ui::ink()
    } else {
        Color::srgba(color)
    }
}

pub(crate) fn accent_text(color: u32) -> String {
    if color == DEFAULT_ACCENT {
        String::new()
    } else if color & 0xff == 0xff {
        format!("#{:06x}", color >> 8)
    } else {
        format!("#{color:08x}")
    }
}

fn apply_accent(s: &mut State, color: u32, tx: &mut rune::Tx) {
    s.prefs.accent = color;
    s.config.accent_input = TextEdit::new(accent_text(color));
    save(s, tx);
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
                .build(ui::kit())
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
        let parsed = parse_color(&s.config.accent_input.text);
        let preview = parsed.unwrap_or(p.accent);
        let mut swatches = rune::row().center_y().gap(7.);
        for (i, (name, color)) in ACCENT_PRESETS.into_iter().enumerate() {
            let active = p.accent == color;
            let swatch = rune::el()
                .key(format!("accent-preset-{i}"))
                .size(24., 24.)
                .radius(7.)
                .center()
                .role("button")
                .focusable(true)
                .label(name)
                .help(if color == DEFAULT_ACCENT {
                    name.to_owned()
                } else {
                    format!("{name} ({})", accent_text(color))
                })
                .border(
                    if active { 1.5 } else { 1. },
                    if active { ui::ink() } else { ui::tint(0.18) },
                )
                .press_scale(0.92)
                .hover_brightness(1.12)
                .motion(rune::tok::motion::SNAPPY)
                .child(
                    rune::el()
                        .size(16., 16.)
                        .radius(4.5)
                        .fill(swatch_color(color)),
                )
                .on_press(move |s: &mut State, tx: &mut rune::Tx| apply_accent(s, color, tx));
            swatches = swatches.child(swatch);
        }
        rows.push(
            rune::col()
                .key("preference-accent-section")
                .w_full()
                .gap(8.)
                .child(field(
                    "强调色",
                    rune::row()
                        .center_y()
                        .gap(8.)
                        .child(
                            rune::el()
                                .key("preference-accent-preview")
                                .size(28., 28.)
                                .radius(8.)
                                .fill(swatch_color(preview))
                                .border(1., ui::tint(0.24))
                                .help(if preview == DEFAULT_ACCENT {
                                    "强调色跟随主题".to_owned()
                                } else {
                                    format!("当前强调色 {}", accent_text(preview))
                                }),
                        )
                        .child(
                            ui::search(
                                &s.config.accent_input,
                                "preference-accent",
                                if p.accent == DEFAULT_ACCENT {
                                    "跟随主题"
                                } else {
                                    "十六进制颜色，例如 #8b7dff"
                                },
                            )
                            .w(176.)
                            .on_edit(|s: &mut State| &mut s.config.accent_input)
                            .on_submit(
                                |s: &mut State, tx: &mut rune::Tx| {
                                    if !s.config.accent_input.is_composing()
                                        && let Some(color) =
                                            parse_color(&s.config.accent_input.text)
                                    {
                                        apply_accent(s, color, tx);
                                    }
                                },
                            ),
                        )
                        .child(
                            ui::secondary("应用")
                                .h(36.)
                                .px(12.)
                                .key("preference-accent-apply")
                                .disabled(parsed.is_none())
                                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                                    if let Some(color) = parse_color(&s.config.accent_input.text) {
                                        apply_accent(s, color, tx);
                                    }
                                }),
                        )
                        .child(
                            ui::ghost("恢复默认")
                                .h(36.)
                                .px(10.)
                                .key("preference-accent-reset")
                                .disabled(p.accent == DEFAULT_ACCENT)
                                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                                    apply_accent(s, DEFAULT_ACCENT, tx);
                                }),
                        ),
                ))
                .child(
                    rune::row()
                        .w_full()
                        .center_y()
                        .gap(8.)
                        .child(ui::label("预设色", 12.5, 480.).color(ui::muted()).grow(1.))
                        .child(swatches),
                ),
        );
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
    if !p.tasks.enabled {
        if matches("侧栏会话列表 单行 双行 detailed_sessions") {
            rows.push(
                field(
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
                )
                .key("sessions-detailed"),
            );
        }
        if matches("侧栏最近排序 按更新 按访问 recent_by_visit") {
            rows.push(
                field(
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
                )
                .key("sessions-recent-sort"),
            );
        }
    }
    if matches("终端 本地连接 PTY Shell") {
        let profiles = crate::terminal::profiles();
        if !profiles.is_empty() {
            let names: Vec<_> = profiles.iter().map(|p| p.name.as_str()).collect();
            let selected = profiles
                .iter()
                .position(|p| Some(p.shell) == s.prefs.workbench.shell)
                .unwrap_or(0);
            rows.push(
                rune::col()
                    .w_full()
                    .gap(6.)
                    .key("default-shell-setting")
                    .child(ui::label("默认终端 Shell", 14., 500.))
                    .child(ui::segmented(
                        ui::segments("default-shell", &names, selected, 490.).on_pick(
                            move |s: &mut State, index, _| {
                                s.prefs.workbench.shell = Some(profiles[index].shell);
                                s.save_prefs();
                            },
                        ),
                    )),
            );
        }
        rows.push(field(
            "新终端直连本地 PTY",
            ui::toggle(p.workbench.local_pty, false)
                .key("local-pty-setting")
                .label("新终端直连本地 PTY")
                .help("独立于 Codex 服务运行，重连时保持会话")
                .on_press(|s: &mut State| {
                    s.prefs.workbench.local_pty = !s.prefs.workbench.local_pty;
                    s.save_prefs();
                }),
        ));
    }
    if matches("自动跟随展开最新活跃步骤 工作流 子代理 follow_latest") {
        rows.push(
            field(
                "自动跟随展开最新活跃步骤",
                ui::toggle(p.follow_latest, false)
                    .key("follow-latest")
                    .label("自动跟随展开最新活跃步骤")
                    .on_press(|s: &mut State| {
                        s.prefs.follow_latest = !s.prefs.follow_latest;
                        for c in s.sessions.iter_mut() {
                            c.history.set_follow(s.prefs.follow_latest);
                        }
                        s.save_prefs();
                    }),
            )
            .key("sessions-follow-latest"),
        );
    }
    if matches("本地文件与代码行悬停预览 link_preview_local") {
        rows.push(
            field(
                "本地文件与代码行悬停预览",
                ui::toggle(p.link_preview_local, false)
                    .key("link-preview-local")
                    .label("本地文件与代码行悬停预览")
                    .on_press(|s: &mut State| {
                        s.prefs.link_preview_local = !s.prefs.link_preview_local;
                        s.save_prefs();
                    }),
            )
            .key("sessions-link-preview-local"),
        );
    }
    if matches("外部网页与远程链接悬停预览 GitHub link_preview_web") {
        let switch = ui::toggle(p.link_preview_web, false)
            .key("link-preview-web")
            .label("外部网页与远程链接悬停预览")
            .on_press(|s: &mut State| {
                s.prefs.link_preview_web = !s.prefs.link_preview_web;
                s.save_prefs();
            });
        let hint = "开启后，悬停会请求目标网站和封面图片。GitHub 链接优先使用已登录的 gh。";
        rows.push(
            rune::col()
                .key("sessions-link-preview-web")
                .w_full()
                .gap(4.)
                .child(field("外部网页与远程链接悬停预览", switch))
                .child(
                    ui::label(hint, 12., 450.)
                        .color(ui::muted())
                        .wrap_anywhere(),
                ),
        );
    }
    if matches("上下文占用 压缩阈值 上下文用量基准 compact_meter") {
        rows.push(
            field(
                "上下文用量基准",
                ui::segmented(
                    ui::segments(
                        "compact-meter",
                        &["模型窗口", "自动压缩阈值"],
                        usize::from(p.compact_meter),
                        220.,
                    )
                    .on_pick(|s: &mut State, index, _| {
                        s.prefs.compact_meter = index == 1;
                        s.save_prefs();
                    }),
                ),
            )
            .key("sessions-compact-meter"),
        );
    }
}

fn parse_color(input: &str) -> Option<u32> {
    let trimmed = input.trim();
    let raw = trimmed
        .strip_prefix('#')
        .or_else(|| trimmed.strip_prefix("0x"))
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    let value = match raw.len() {
        6 => u32::from_str_radix(raw, 16).ok()? << 8 | 0xff,
        8 => u32::from_str_radix(raw, 16).ok()?,
        _ => return None,
    };
    (value & 0xff != 0).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accent_accepts_visible_colors_across_all_rgb_channels() {
        assert_eq!(parse_color("#8b7dff"), Some(0x8b7dffff));
        assert_eq!(parse_color("#0088ff"), Some(0x0088ffff));
        assert_eq!(parse_color("#00d4ff"), Some(0x00d4ffff));
        assert_eq!(parse_color("#00cc66"), Some(0x00cc66ff));
        assert_eq!(parse_color("#ffffff80"), Some(0xffffff80));
        assert_eq!(parse_color("0x4da3ff"), Some(0x4da3ffff));
        assert_eq!(parse_color("#000000"), Some(0x000000ff));
        assert_eq!(parse_color("#181818"), Some(0x181818ff));
        assert!(parse_color("#ffffff00").is_none());
        assert!(parse_color("red").is_none());
        assert!(parse_color("").is_none());
    }
}
