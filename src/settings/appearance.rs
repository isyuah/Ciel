use super::*;
use crate::preferences::ThemeMode;

fn set_theme(s: &mut State, mode: ThemeMode, tx: &mut Tx) {
    s.prefs.theme = mode;
    tx.set_color_scheme(mode.native());
    s.save_prefs();
}

fn recent_wallpapers(s: &State) -> El {
    let mut list = row().w_full().gap(9.).scroll_x().scroll_x_wheel(true);
    for (i, file) in s.wallpaper.appearance.recent.iter().enumerate() {
        let select = file.clone();
        let remove = file.clone();
        let preview =
            s.wallpaper
                .preview(file, s.cache.as_ref().unwrap(), s.waker.as_ref().unwrap());
        list = list.child(
            col()
                .w(98.)
                .gap(4.)
                .child(
                    col()
                        .key(format!("wallpaper-{i}"))
                        .gap(4.)
                        .child(preview)
                        .child(
                            label(
                                file.file_name().unwrap_or_default().to_string_lossy(),
                                11.,
                                490.,
                            )
                            .w(98.)
                            .truncate(),
                        )
                        .help(file.display().to_string())
                        .on_press(move |s: &mut State| s.load(Some(select.clone()))),
                )
                .child(
                    icon_button(&ic::CLOSE_SMALL, "移除记录")
                        .key(format!("remove-wallpaper-{i}"))
                        .size(22., 22.)
                        .pin(None, Some(2.), Some(2.), None)
                        .fill(if is_solid() {
                            elevated()
                        } else {
                            glass_fill(0.86)
                        })
                        .border(0.8, tint(0.18))
                        .on_press(move |s: &mut State| {
                            s.wallpaper.forget(&remove);
                            s.save();
                        }),
                ),
        );
    }
    col()
        .key("recent-wallpapers")
        .w_full()
        .gap(7.)
        .child(label("最近使用的壁纸", 13., 550.).color(muted()))
        .child(list)
}
fn choose_wallpaper(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions::new()
        .filter(
            "图片和视频",
            &[wallpaper::PICTURES, wallpaper::VIDEOS].concat(),
        )
        .filter("图片", wallpaper::PICTURES)
        .filter("视频", wallpaper::VIDEOS);
    tx.open_file(options, |s: &mut State, answer, _| match answer {
        Ok(Some(file)) => s.load(Some(file)),
        Err(e) => s.notices.report(e.to_string()),
        Ok(None) => (),
    });
}

fn slider(
    name: &'static str,
    value: f32,
    limit: f32,
    unit: &str,
    update: impl Fn(&mut Appearance, f32) + 'static,
) -> El {
    col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .child(label(name, 14.0, 500.0))
                .child(label(format!("{value:.0}{unit}"), 13.0, 540.0).color(accent())),
        )
        .child(
            Slider::new(name, value)
                .range(0.0..=limit)
                .step(1.0)
                .label(name)
                .hide_label()
                .fill()
                .on_change(move |s: &mut State, v, done| {
                    update(&mut s.wallpaper.appearance, v);
                    if done {
                        s.save();
                    }
                })
                .build(kit())
                .w_full(),
        )
}

fn surface_controls(a: &Appearance, sidebar: bool) -> El {
    let area = if sidebar { &a.sidebar } else { &a.content };
    let key = if sidebar { "sidebar" } else { "content" };
    let select: fn(&mut Appearance) -> &mut wallpaper::Surface = if sidebar {
        |a| &mut a.sidebar
    } else {
        |a| &mut a.content
    };
    let modes = [Glass::Plain, Glass::Soft, Glass::Frosted, Glass::Liquid];
    let control = segmented(
        segments(
            &format!("{key}-glass"),
            &["平面", "柔和", "磨砂", "液态"],
            modes.iter().position(|m| *m == area.glass).unwrap(),
            255.,
        )
        .segment_key(0, format!("{key}-plain"))
        .segment_key(1, format!("{key}-soft"))
        .segment_key(2, format!("{key}-frosted"))
        .segment_key(3, format!("{key}-liquid"))
        .on_pick(move |s: &mut State, i, _| {
            select(&mut s.wallpaper.appearance).glass = modes[i];
            s.save();
        }),
    );
    let mut panel = col()
        .key(format!("{key}-surface"))
        .w_full()
        .gap(13.)
        .child(rune::el().w_full().h(1.).fill(border()))
        .child(field(
            if sidebar {
                "侧栏材质"
            } else {
                "主内容区材质"
            },
            control,
        ))
        .child(slider(
            if sidebar {
                "侧栏遮罩"
            } else {
                "主内容区遮罩"
            },
            area.shade,
            95.,
            "%",
            move |a, v| select(a).shade = v,
        ));
    if area.glass != Glass::Plain {
        panel = panel
            .child(slider(
                if sidebar {
                    "侧栏模糊强度"
                } else {
                    "主内容区模糊强度"
                },
                area.frost,
                48.,
                "",
                move |a, v| select(a).frost = v,
            ))
            .child(slider(
                if sidebar {
                    "侧栏饱和度"
                } else {
                    "主内容区饱和度"
                },
                area.saturation,
                200.,
                "%",
                move |a, v| select(a).saturation = v,
            ));
    }
    panel
}

pub(super) fn rows(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    let a = &s.wallpaper.appearance;
    let use_wallpaper = a.background == Background::Wallpaper;
    if matches("颜色主题 跟随系统 浅色 深色 外观 light dark theme") {
        let modes = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark];
        let theme = segmented(
            segments(
                "theme-mode",
                &["跟随系统", "浅色", "深色"],
                modes
                    .iter()
                    .position(|mode| *mode == s.prefs.theme)
                    .unwrap(),
                244.,
            )
            .segment_key(0, "theme-system")
            .segment_key(1, "theme-light")
            .segment_key(2, "theme-dark")
            .on_pick(move |s: &mut State, i, tx| set_theme(s, modes[i], tx)),
        );
        rows.push(field("颜色主题", theme).key("appearance-theme"));
    }
    if matches("背景 纯色 壁纸 图片 视频 动态 最近使用的壁纸") {
        let mode = segmented(
            segments(
                "background-mode",
                &["纯色", "壁纸"],
                usize::from(use_wallpaper),
                156.,
            )
            .segment_key(0, "bg-solid")
            .segment_key(1, "bg-wallpaper")
            .on_pick(|s: &mut State, i, _| {
                if i == 0 {
                    s.clear_wallpaper();
                } else {
                    s.enable_wallpaper();
                }
            }),
        );
        rows.push(field("背景模式", mode).key("appearance-bg-mode"));
        if use_wallpaper {
            let mut picker = row().center_y().gap(6.);
            if s.wallpaper.is_custom() {
                picker = picker.child(
                    secondary("内置壁纸")
                        .h(30.)
                        .px(10.)
                        .key("default-wallpaper")
                        .on_press(|s: &mut State| s.load(None)),
                );
            }
            picker = picker.child(
                secondary("选择图片或视频")
                    .h(30.)
                    .px(11.)
                    .key("choose")
                    .on_press(choose_wallpaper),
            );
            rows.push(field(&a.name(), picker).key("appearance-wallpaper-source"));
        } else {
            rows.push(
                row()
                    .key("appearance-solid-hint")
                    .w_full()
                    .center_y()
                    .gap(12.)
                    .child(
                        label("纯色背景可减少模糊渲染开销", 12.5, 460.)
                            .color(faint())
                            .grow(1.)
                            .shrink()
                            .wrap_anywhere(),
                    )
                    .child(
                        secondary("选择图片或视频")
                            .h(30.)
                            .px(11.)
                            .key("choose")
                            .on_press(choose_wallpaper),
                    ),
            );
        }
        if !a.recent.is_empty() {
            rows.push(recent_wallpapers(s));
        }
        if use_wallpaper && s.wallpaper.is_video() {
            rows.push(
                field(
                    "动态壁纸播放",
                    secondary(if s.wallpaper.paused {
                        "继续播放"
                    } else {
                        "暂停视频"
                    })
                    .h(30.)
                    .px(11.)
                    .key("pause")
                    .on_press(|s: &mut State| {
                        s.wallpaper.toggle();
                    }),
                )
                .key("appearance-video-playback"),
            );
        }
    }
    if cfg!(windows) && use_wallpaper && matches("硬件缓存 1080p 视频 转码 显存 内存 分辨率 性能")
    {
        let enabled = a.hardware_cache;
        let mut right = row().center_y().gap(8.);
        if s.wallpaper.is_transcoding() {
            right = right.child(badge("硬件转码中", Tone::Accent).key("cache-status"));
        } else if s.wallpaper.is_using_cache() {
            right = right.child(badge("1080p 缓存", Tone::Success).key("cache-status"));
        }
        right = right.child(
            toggle(enabled, false)
                .key("wallpaper-hardware-cache")
                .label("视频壁纸 1080p 硬件缓存")
                .on_press(move |s: &mut State| s.set_hardware_cache(!enabled)),
        );
        rows.push(
            col()
                .key("appearance-hardware-cache")
                .w_full()
                .gap(4.)
                .child(field("视频壁纸 1080p 硬件缓存", right))
                .child(
                    label(
                        "高于 1080p 的视频自动硬件转码并本地缓存，大幅降低显存与内存占用；关闭后恢复原片分辨率",
                        12.,
                        450.,
                    )
                    .color(faint())
                    .wrap_anywhere(),
                ),
        );
    }
    if use_wallpaper && matches("背景遮罩 暗度") {
        rows.push(slider("背景遮罩", a.dim, 95., "%", |a, v| a.dim = v).key("appearance-dim"));
    }
    if use_wallpaper && matches("背景模糊") {
        rows.push(slider("背景模糊", a.blur, 32., " px", |a, v| a.blur = v).key("appearance-blur"));
    }
    if use_wallpaper {
        for (sidebar, name) in [(true, "侧栏 侧边栏"), (false, "主内容区")] {
            if matches(&format!(
                "{name}材质 平面 柔和玻璃 磨砂玻璃 液态玻璃 遮罩 暗度 背景模糊强度 饱和度"
            )) {
                rows.push(surface_controls(a, sidebar));
            }
        }
    }
    if matches("恢复默认外观") {
        rows.push(
            field(
                "外观重置",
                ghost("恢复默认外观").h(30.).px(11.).key("reset").on_press(
                    |s: &mut State, tx: &mut Tx| {
                        set_theme(s, ThemeMode::default(), tx);
                        let recent = std::mem::take(&mut s.wallpaper.appearance.recent);
                        s.wallpaper.appearance = Appearance::default();
                        s.wallpaper.appearance.recent = recent;
                        s.clear_wallpaper();
                    },
                ),
            )
            .key("appearance-reset"),
        );
    }
    if matches("阅读宽度 对话") {
        rows.push(
            field(
                "阅读宽度",
                segmented(
                    segments(
                        "reading-width",
                        &["适中", "较宽", "铺满"],
                        s.prefs.reading_width,
                        226.,
                    )
                    .on_pick(|s: &mut State, i, _| {
                        s.prefs.reading_width = i;
                        s.save_prefs();
                    }),
                ),
            )
            .key("appearance-reading-width"),
        );
    }
    preferences::appearance(s, matches, rows);
}

pub(crate) fn tools(s: &State, matches: &impl Fn(&str) -> bool, rows: &mut Vec<El>) {
    if matches("外部编辑器 VS Code Cursor Zed") {
        rows.push(
            field(
                "外部编辑器",
                segmented(
                    segments(
                        "file-editor",
                        &["系统", "Code", "Cursor", "Zed"],
                        ["", "code", "cursor", "zed"]
                            .iter()
                            .position(|v| *v == s.prefs.editor)
                            .unwrap_or(0),
                        258.,
                    )
                    .on_pick(|s: &mut State, i, _| {
                        s.prefs.editor = ["", "code", "cursor", "zed"][i].into();
                        s.save_prefs();
                    }),
                ),
            )
            .key("appearance-file-editor"),
        );
    }
}
