use super::*;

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
    let mut status_card: Option<El> = None;
    let (heading, status_badge) = match &s.updater.phase {
        Phase::Idle | Phase::Checking => {
            content = content.child(checking());
            (
                "软件更新".to_owned(),
                Some(("检查中".to_owned(), ui::Tone::Accent)),
            )
        }
        Phase::Latest => {
            content = content.child(latest());
            (
                "已是最新版本".to_owned(),
                Some(("最新".to_owned(), ui::Tone::Success)),
            )
        }
        Phase::Failed(error) => {
            content = content.child(notice_banner(error, ui::Tone::Danger));
            footer = footer.child(action("重试").on_press(check));
            (
                "更新失败".to_owned(),
                Some(("失败".to_owned(), ui::Tone::Danger)),
            )
        }
        Phase::Update(release, install) => {
            if let Some(notes) = release_notes(release.notes.trim()) {
                content = content.child(notes);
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
                        status_card =
                            Some(notice_banner(error, ui::Tone::Danger).key("update-error"));
                        footer = footer.child(action("重试").on_press(download));
                        ("更新失败".to_owned(), ui::Tone::Danger)
                    }
                    Install::Downloading(progress) => {
                        let (card, caption) = download_progress(progress, width);
                        status_card = Some(card.key("update-progress"));
                        (caption, ui::Tone::Accent)
                    }
                    #[cfg(unix)]
                    Install::Ready(package) => {
                        let path = package.path.clone();
                        let instructions = if cfg!(target_os = "macos") {
                            "退出 Ciel 后打开磁盘映像，将 Ciel 拖到“应用程序”替换旧版。"
                        } else {
                            "请用系统软件包管理器安装，完成后重新打开 Ciel。"
                        };
                        status_card = Some(notice_banner(
                            format!("安装包已校验。{instructions}\n{}", path.display()),
                            ui::Tone::Success,
                        ));
                        footer = footer.child(action("打开所在文件夹").on_press(
                            move |s: &mut State, tx: &mut Tx| {
                                if !path.is_file() {
                                    s.updater.fail("安装包已被移除，请重新下载".into());
                                } else if let Err(error) = tx.reveal_path(&path) {
                                    s.notices.report(error.to_string());
                                }
                            },
                        ));
                        ("已下载".to_owned(), ui::Tone::Success)
                    }
                    #[cfg(windows)]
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
    let header = header(s, heading, status_badge);
    let mut body = panel.child(header.key("update-header"));
    if let Some(card) = status_card {
        body = body.child(card);
    }
    ui::dialog_layer().hit().child(
        body.child(content)
            .child(ui::divider().key("update-footer-divider"))
            .child(footer.key("update-footer")),
    )
}
fn header(s: &State, heading: String, status_badge: Option<(String, ui::Tone)>) -> El {
    let mut meta = row().center_y().gap(6.).flex_wrap().child(ui::badge(
        concat!("当前 ", env!("CARGO_PKG_VERSION")),
        ui::Tone::Neutral,
    ));
    if let Some((text, tone)) = status_badge {
        meta = meta.child(ui::badge(text, tone));
    }
    row()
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
        )
}
fn checking() -> El {
    ui::inset(row().w_full().padding(14.).gap(10.).center_y())
        .child(
            icon(&ui::SPINNER, 16.)
                .color(ui::accent())
                .looping(rune::LoopSpec::rotation(0.9)),
        )
        .child(ui::label("正在连接更新源检查新版本…", 13.5, 500.))
}
fn latest() -> El {
    ui::inset(row().w_full().padding(14.).gap(10.).center_y())
        .child(icon(&ic::CHECK, 16.).color(ui::Tone::Success.ink()))
        .child(
            col()
                .gap(2.)
                .grow(1.)
                .shrink()
                .child(ui::label("当前已是最新版本", 13.5, 560.))
                .child(message("没有发现可安装的新版本。")),
        )
}
fn release_notes(notes: &str) -> Option<El> {
    if notes.is_empty() {
        return None;
    }
    let style = MarkdownStyle::from_kit(crate::ui::kit());
    Some(
        ui::inset(col().w_full().padding(12.).gap(8.))
            .child(ui::label("更新内容", 12., 560.).color(ui::muted()))
            .child(
                Markdown::new(notes.to_owned())
                    .selectable(true)
                    .wrap_anywhere(true)
                    .render(&style),
            ),
    )
}
fn download_progress(progress: &Progress, width: f32) -> (El, String) {
    let (stage, pct) = match progress {
        #[cfg(windows)]
        Progress::Delta(p) => ("正在下载增量更新包", Some(*p)),
        Progress::Full(p) => ("正在下载完整更新包", Some(*p)),
        #[cfg(windows)]
        Progress::Patching => ("正在合并增量更新包…", None),
        Progress::Verifying => ("正在校验更新包…", None),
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
            .children(pct.map(|p| ui::label(format!("{p}%"), 12.5, 600.).color(ui::accent()))),
    );
    if let Some(p) = pct {
        let track_w = (width - 64.).max(80.);
        let fill_w = track_w * f32::from(p) / 100.;
        let track_fill = if ui::is_solid() {
            ui::pair(0x282828ff, 0xe5e5e5ff)
        } else {
            crate::ui::tint(0.12)
        };
        card = card.child(
            el().w(track_w)
                .h(5.)
                .radius(2.5)
                .fill(track_fill)
                .child(el().w(fill_w).h(5.).radius(2.5).fill(ui::accent())),
        );
    }
    (
        card,
        pct.map_or_else(|| "处理中".into(), |p| format!("{p}%")),
    )
}
