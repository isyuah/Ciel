use super::{
    Install, Phase, Preferences, Progress, blocked, check, download, feed, restart,
    toggle_auto_restart,
};
use crate::{State, ui};
use rune::{Color, El, ScrollSpec, Tx, col, el, icon, row, tok::motion};
use rune_kit::{Markdown, MarkdownStyle};
use rune_theme_opencode::{icons as ic, kit};

pub fn open(s: &mut State) {
    s.menu = None;
    s.updater.open = true;
    if !matches!(s.updater.phase, Phase::Update(..)) {
        check(s);
    }
}

fn close(s: &mut State) {
    s.updater.open = false;
}

fn releases(s: &mut State, tx: &mut Tx) {
    if let Err(error) = tx.open_url(feed::RELEASES) {
        s.notices.report(error.to_string());
    }
}

pub fn title(s: &State) -> Option<El> {
    let Phase::Update(_, install) = &s.updater.phase else {
        return None;
    };
    let (text, tone, spinning, sym) = match install {
        Install::Downloading(Progress::Full(p) | Progress::Delta(p)) => {
            (format!("下载 {p}%"), ui::Tone::Accent, true, &ic::DOWNLOAD)
        }
        Install::Downloading(_) => ("准备更新".into(), ui::Tone::Accent, true, &ic::DOWNLOAD),
        Install::Ready(_) if s.updater.restart_when_idle => {
            ("等待重启".into(), ui::Tone::Warning, true, &ic::REFRESH)
        }
        Install::Ready(_) => ("重启更新".into(), ui::Tone::Success, false, &ic::REFRESH),
        Install::Failed(_) => ("更新失败".into(), ui::Tone::Danger, false, &ic::WARNING),
        Install::Available => ("发现更新".into(), ui::Tone::Accent, false, &ic::DOWNLOAD),
    };
    let (bg, stroke, ink) = tone.colors();
    let leading = if spinning {
        icon(&ui::SPINNER, 13.)
            .color(ink)
            .looping(rune::LoopSpec::rotation(0.9))
    } else {
        icon(sym, 13.).color(ink)
    };
    Some(
        row()
            .key("update-title")
            .no_window_drag()
            .h(26.)
            .px(10.)
            .gap(6.)
            .center_y()
            .radius(13.)
            .fill(bg)
            .border(0.8, stroke)
            .hover_fill(Color::WHITE.alpha(0.14))
            .role("button")
            .focusable(true)
            .label(text.clone())
            .press_scale(0.97)
            .motion(motion::SNAPPY)
            .child(leading)
            .child(ui::label(text, 12., 560.).color(ink))
            .on_press(open),
    )
}

fn message(text: impl Into<String>) -> El {
    ui::label(text, 12.5, 460.)
        .color(ui::muted())
        .wrap_anywhere()
}

fn notice_banner(text: impl Into<String>, tone: ui::Tone) -> El {
    let (bg, stroke, ink) = tone.colors();
    row()
        .w_full()
        .px(11.)
        .py(8.)
        .gap(8.)
        .center_y()
        .radius(10.)
        .fill(bg)
        .border(0.8, stroke)
        .child(
            ui::label(text, 12.5, 500.)
                .color(ink)
                .grow(1.)
                .shrink()
                .wrap_anywhere(),
        )
}

fn action(title: &str) -> El {
    ui::primary(title).key("update-action")
}

pub fn dialog(s: &State, size: (f32, f32)) -> El {
    let width = 520_f32.min(size.0 - 32.);
    let panel = ui::floating_panel()
        .key("update-modal")
        .role("dialog")
        .label("软件更新")
        .modal(true, close)
        .w(width)
        .max_h(size.1 - 32.)
        .padding(20.)
        .gap(14.)
        .hit();
    let mut footer = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(ui::ghost("GitHub 发布页").on_press(releases))
        .child(el().grow(1.))
        .child(ui::secondary("关闭").key("update-close").on_press(close));
    let mut content = col()
        .w_full()
        .min_h(0.)
        .shrink()
        .gap(10.)
        .key("update-details")
        .scroll(ScrollSpec::default());
    let mut progress_card: Option<El> = None;
    let (heading, status_badge) = match &s.updater.phase {
        Phase::Idle | Phase::Checking => {
            content = content.child(
                ui::inset(row().w_full().padding(14.).gap(10.).center_y())
                    .child(
                        icon(&ui::SPINNER, 16.)
                            .color(ui::accent())
                            .looping(rune::LoopSpec::rotation(0.9)),
                    )
                    .child(ui::label("正在连接更新源检查新版本…", 13.5, 500.)),
            );
            (
                "软件更新".to_owned(),
                Some(("检查中".to_owned(), ui::Tone::Accent)),
            )
        }
        Phase::Latest => {
            content = content.child(
                ui::inset(row().w_full().padding(14.).gap(10.).center_y())
                    .child(icon(&ic::CHECK, 16.).color(ui::Tone::Success.ink()))
                    .child(
                        col()
                            .gap(2.)
                            .grow(1.)
                            .shrink()
                            .child(ui::label("当前已是最新版本", 13.5, 560.))
                            .child(message("没有发现可安装的新版本。")),
                    ),
            );
            (
                "已是最新版本".to_owned(),
                Some(("最新".to_owned(), ui::Tone::Success)),
            )
        }
        Phase::Failed(error) => {
            content = content.child(notice_banner(error, ui::Tone::Danger));
            footer = footer.child(action("重试").on_press(check));
            (
                "检查更新失败".to_owned(),
                Some(("失败".to_owned(), ui::Tone::Danger)),
            )
        }
        Phase::Update(release, install) => {
            let notes = release.notes.trim();
            if !notes.is_empty() {
                let style = MarkdownStyle::from_kit(kit(true));
                content = content.child(
                    ui::inset(col().w_full().padding(12.).gap(8.))
                        .child(ui::label("更新内容", 12., 560.).color(ui::muted()))
                        .child(
                            Markdown::new(notes.to_owned())
                                .selectable(true)
                                .wrap_anywhere(true)
                                .render(&style),
                        ),
                );
            }
            let badge = if s.updater.installed.is_none() {
                content = content.child(
                    ui::inset(row().w_full().padding(11.).gap(8.).center_y())
                        .child(message("从 GitHub 下载安装版后即可在应用内自动更新。")),
                );
                ("有新版本".to_owned(), ui::Tone::Accent)
            } else {
                match install {
                    Install::Available => {
                        footer = footer.child(action("下载更新").on_press(download));
                        ("可下载".to_owned(), ui::Tone::Accent)
                    }
                    Install::Failed(error) => {
                        content = content.child(notice_banner(error, ui::Tone::Danger));
                        footer = footer.child(action("重新下载").on_press(download));
                        ("下载失败".to_owned(), ui::Tone::Danger)
                    }
                    Install::Downloading(progress) => {
                        let (stage, pct) = match progress {
                            Progress::Delta(p) => ("正在下载增量更新包", Some(*p)),
                            Progress::Full(p) => ("正在下载完整更新包", Some(*p)),
                            Progress::Patching => ("正在合并增量更新包…", None),
                            Progress::Verifying => ("正在校验更新包签名…", None),
                        };
                        let mut card = ui::inset(col().w_full().padding(12.).gap(8.)).child(
                            row()
                                .w_full()
                                .center_y()
                                .gap(8.)
                                .child(
                                    icon(&ui::SPINNER, 14.)
                                        .color(ui::accent())
                                        .looping(rune::LoopSpec::rotation(0.9)),
                                )
                                .child(ui::label(stage, 13., 540.).grow(1.))
                                .children(pct.map(|p| {
                                    ui::label(format!("{p}%"), 12.5, 600.).color(ui::accent())
                                })),
                        );
                        if let Some(p) = pct {
                            let track_w = (width - 64.).max(80.);
                            let fill_w = track_w * f32::from(p) / 100.;
                            let track_fill = if ui::is_solid() {
                                Color::srgba(0x282828ff)
                            } else {
                                Color::WHITE.alpha(0.12)
                            };
                            card = card.child(
                                el().w(track_w)
                                    .h(5.)
                                    .radius(2.5)
                                    .fill(track_fill)
                                    .child(el().w(fill_w).h(5.).radius(2.5).fill(ui::accent())),
                            );
                        }
                        progress_card = Some(card);
                        (
                            pct.map_or_else(|| "处理中".into(), |p| format!("{p}%")),
                            ui::Tone::Accent,
                        )
                    }
                    Install::Ready(_) => {
                        let busy = blocked(s);
                        let armed = s.updater.restart_when_idle;
                        if armed {
                            content = content.child(notice_banner(
                                "已预约自动重启：所有进行中任务完成后将自动重启并应用更新。",
                                ui::Tone::Warning,
                            ));
                            footer = footer.child(
                                ui::secondary("取消自动重启")
                                    .key("update-action")
                                    .on_press(toggle_auto_restart),
                            );
                            ("等待重启".to_owned(), ui::Tone::Warning)
                        } else if busy {
                            content = content.child(notice_banner(
                                "当前有正在运行的任务，可预约在全部任务结束后自动重启并应用更新。",
                                ui::Tone::Warning,
                            ));
                            footer = footer
                                .child(action("任务结束后重启").on_press(toggle_auto_restart));
                            ("等待空闲".to_owned(), ui::Tone::Warning)
                        } else {
                            content = content.child(notice_banner(
                                "更新包已下载并校验完成，重启应用即可生效。",
                                ui::Tone::Success,
                            ));
                            footer = footer.child(action("重启并更新").on_press(restart));
                            ("准备就绪".to_owned(), ui::Tone::Success)
                        }
                    }
                }
            };
            (format!("Ciel {}", release.version), Some(badge))
        }
    };
    let mut meta = row().center_y().gap(6.).flex_wrap().child(ui::badge(
        concat!("当前 ", env!("CARGO_PKG_VERSION")),
        ui::Tone::Neutral,
    ));
    if let Some((text, tone)) = status_badge {
        meta = meta.child(ui::badge(text, tone));
    }
    let header = row()
        .w_full()
        .center_y()
        .gap(12.)
        .child(ui::brand(s, 38.))
        .child(
            col()
                .gap(4.)
                .grow(1.)
                .shrink()
                .child(ui::label(heading, 18., 630.).truncate())
                .child(meta),
        );
    let mut body = panel.child(header.key("update-header"));
    if let Some(card) = progress_card {
        body = body.child(card.key("update-progress"));
    }
    el().pin(Some(0.), Some(0.), Some(0.), Some(0.))
        .center()
        .hit()
        .fill(ui::modal_scrim(false))
        .child(
            body.child(content)
                .child(ui::divider().key("update-footer-divider"))
                .child(footer.key("update-footer")),
        )
}

fn toggle(s: &State, key: &str, label: &str, field: fn(&mut Preferences) -> &mut bool) -> El {
    let active = *field(&mut s.prefs.updates.clone());
    row()
        .key(format!("{key}-row"))
        .w_full()
        .center_y()
        .gap(10.)
        .child(ui::label(label, 13.5, 510.).grow(1.).shrink())
        .child(
            ui::segments(key, &["关闭", "开启"], usize::from(active), 116.)
                .on_pick(move |s: &mut State, choice, tx| {
                    let p = &mut s.prefs.updates;
                    let preview = p.preview;
                    let automatic = p.automatic;
                    *field(p) = choice == 1;
                    if p.preview != preview {
                        s.updater.events = None;
                        s.updater.phase = Phase::Idle;
                    }
                    if automatic != p.automatic || p.preview != preview {
                        s.updater.schedule(p, tx.clock());
                        tx.request_poll();
                    }
                    s.save_prefs();
                })
                .build(&ui::segment_theme()),
        )
}

fn save_proxy(s: &mut State) {
    let template = s.updater.editor.text.trim();
    match feed::proxy_url(template, feed::RELEASES) {
        Ok(_) => {
            s.prefs.updates.template = template.to_owned();
            s.save_prefs();
            s.toast("已保存下载代理");
        }
        Err(error) => s.toast(error.to_string()),
    }
}

pub fn settings(s: &State) -> El {
    let (status_btn, status_badge) = match &s.updater.phase {
        Phase::Idle if s.updater.installed.is_none() => ("手动检查", None),
        Phase::Idle => ("检查更新", None),
        Phase::Checking => ("正在检查…", Some(("检查中".to_owned(), ui::Tone::Accent))),
        Phase::Latest => ("再次检查", Some(("已是最新".to_owned(), ui::Tone::Success))),
        Phase::Failed(_) => ("重新检查", Some(("检查失败".to_owned(), ui::Tone::Danger))),
        Phase::Update(release, Install::Ready(_)) => (
            "重启更新",
            Some((format!("v{} 就绪", release.version), ui::Tone::Success)),
        ),
        Phase::Update(release, _) => (
            "查看更新",
            Some((format!("发现 v{}", release.version), ui::Tone::Accent)),
        ),
    };
    let mut header_left = row()
        .center_y()
        .flex_wrap()
        .gap(6.)
        .grow(1.)
        .shrink()
        .child(ui::label("软件更新", 15., 600.))
        .child(ui::badge(
            concat!("Ciel ", env!("CARGO_PKG_VERSION")),
            ui::Tone::Neutral,
        ));
    if let Some((text, tone)) = status_badge {
        header_left = header_left.child(ui::badge(text, tone));
    }
    let mut panel = ui::section_card()
        .child(
            row()
                .key("update-header")
                .w_full()
                .center_y()
                .gap(8.)
                .child(header_left)
                .child(
                    ui::secondary(status_btn)
                        .h(29.)
                        .px(11.)
                        .key("update-check")
                        .on_press(open),
                ),
        )
        .child(ui::divider().key("update-divider"))
        .child(toggle(s, "update-auto", "自动检查更新", |p| {
            &mut p.automatic
        }))
        .child(toggle(
            s,
            "update-download",
            "自动下载，重启前询问",
            |p| &mut p.download,
        ))
        .child(toggle(s, "update-preview", "接收预发布版本", |p| {
            &mut p.preview
        }))
        .child(toggle(
            s,
            "update-proxy",
            "使用 GitHub 下载代理",
            |p| &mut p.proxy,
        ));
    if s.prefs.updates.proxy {
        panel = panel
            .child(
                row()
                    .key("update-template-row")
                    .w_full()
                    .center_y()
                    .gap(8.)
                    .child(
                        ui::search(
                            &s.updater.editor,
                            "update-template",
                            "https://gh-proxy.com/{url}",
                        )
                        .grow(1.)
                        .shrink()
                        .on_edit(|s: &mut State| &mut s.updater.editor)
                        .on_submit(|s: &mut State, _: &mut Tx| save_proxy(s)),
                    )
                    .child(
                        ui::secondary("保存")
                            .h(36.)
                            .px(12.)
                            .key("update-save")
                            .on_press(save_proxy),
                    ),
            )
            .child(
                message("用 {url} 代表原始下载地址。代理同时用于更新清单、签名和更新包。")
                    .key("update-proxy-hint"),
            );
    }
    if s.updater.installed.is_none() {
        panel = panel.child(
            ui::inset(row().w_full().padding(10.).center_y())
                .key("update-install-hint")
                .child(message("自动检查和下载适用于 Windows x64 安装版。")),
        );
    }
    panel
}
