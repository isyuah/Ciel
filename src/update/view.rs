use super::{Install, Phase, Preferences, Progress, blocked, check, download, feed, restart};
use crate::{State, ui};
use rune::{Color, El, ScrollSpec, Tx, col, el, row};
use rune_kit::{Markdown, MarkdownStyle};
use rune_theme_opencode::kit;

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
        s.error = Some(error.to_string());
    }
}

pub fn title(s: &State) -> Option<El> {
    let Phase::Update(_, install) = &s.updater.phase else {
        return None;
    };
    let label = match install {
        Install::Downloading(Progress::Full(p) | Progress::Delta(p)) => format!("下载 {p}%"),
        Install::Downloading(_) => "准备中".into(),
        Install::Ready(_) => "重启更新".into(),
        _ => "更新".into(),
    };
    Some(
        ui::button(label)
            .key("update-title")
            .no_window_drag()
            .h(26.)
            .px(12.)
            .radius(13.)
            .fill(Color::srgba(0x558bff42))
            .hover_fill(Color::srgba(0x558bff70))
            .on_press(open),
    )
}

fn message(text: impl Into<String>) -> El {
    ui::label(text, 13., 480.)
        .color(ui::muted())
        .wrap_anywhere()
}

fn action(title: &str) -> El {
    ui::primary(title).key("update-action")
}

pub fn dialog(s: &State, size: (f32, f32)) -> El {
    let width = 506_f32.min(size.0 - 32.);
    let mut panel = ui::floating_panel()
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
    let heading = match &s.updater.phase {
        Phase::Idle | Phase::Checking => "正在检查更新…".into(),
        Phase::Latest => "已是最新版本".into(),
        Phase::Failed(error) => {
            content = content.child(message(error));
            footer = footer.child(action("重试").on_press(check));
            "检查更新失败".into()
        }
        Phase::Update(release, install) => {
            let style = MarkdownStyle::from_kit(kit(true));
            content = content.child(
                Markdown::new(release.notes.clone())
                    .selectable(true)
                    .wrap_anywhere(true)
                    .render(&style),
            );
            if s.updater.installed.is_none() {
                content = content.child(message("从 GitHub 下载安装版后即可在应用内更新。"));
            } else {
                match install {
                    Install::Available | Install::Failed(_) => {
                        if let Install::Failed(error) = install {
                            content = content.child(message(error));
                        }
                        footer = footer.child(
                            action(if matches!(install, Install::Failed(_)) {
                                "重新下载"
                            } else {
                                "下载更新"
                            })
                            .on_press(download),
                        );
                    }
                    Install::Downloading(progress) => {
                        let label = match progress {
                            Progress::Delta(p) => format!("正在下载增量包 · {p}%"),
                            Progress::Full(p) => format!("正在下载完整包 · {p}%"),
                            Progress::Patching => "正在合并增量包…".into(),
                            Progress::Verifying => "正在校验更新包…".into(),
                        };
                        if let Progress::Full(p) | Progress::Delta(p) = progress {
                            panel = panel.child(
                                el().w_full()
                                    .h(4.)
                                    .radius(2.)
                                    .fill(Color::WHITE.alpha(0.12))
                                    .child(
                                        el().w((width - 40.) * f32::from(*p) / 100.)
                                            .h(4.)
                                            .radius(2.)
                                            .fill(Color::srgba(0x82afffff)),
                                    ),
                            );
                        }
                        panel = panel.child(message(label));
                    }
                    Install::Ready(_) => {
                        let busy = blocked(s);
                        if busy {
                            content = content.child(message("任务结束后即可重启更新。"));
                        }
                        footer =
                            footer.child(action("重启并更新").disabled(busy).on_press(restart));
                    }
                }
            }
            format!("Ciel {}", release.version)
        }
    };
    let header = row().center_y().gap(12.).child(ui::brand(s, 38.)).child(
        col()
            .gap(3.)
            .shrink()
            .child(ui::label(heading, 19., 630.).truncate())
            .child(message(concat!("当前版本  ", env!("CARGO_PKG_VERSION")))),
    );
    el().pin(Some(0.), Some(0.), Some(0.), Some(0.))
        .center()
        .hit()
        .fill(Color::BLACK.alpha(0.42))
        .child(
            panel
                .child(header)
                .child(content)
                .child(ui::divider())
                .child(footer),
        )
}

fn toggle(s: &State, key: &str, label: &str, field: fn(&mut Preferences) -> &mut bool) -> El {
    let active = *field(&mut s.prefs.updates.clone());
    row()
        .w_full()
        .center_y()
        .gap(10.)
        .child(ui::label(label, 14., 510.).grow(1.).shrink())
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
    let status = match &s.updater.phase {
        Phase::Idle if s.updater.installed.is_none() => "手动检查",
        Phase::Idle => "检查更新",
        Phase::Checking => "正在检查…",
        Phase::Latest => "再次检查",
        Phase::Failed(_) => "重新检查",
        Phase::Update(..) => "查看更新",
    };
    let mut panel = col()
        .w_full()
        .gap(9.)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    ui::label(
                        concat!("软件更新 · Ciel ", env!("CARGO_PKG_VERSION")),
                        15.,
                        590.,
                    )
                    .grow(1.),
                )
                .child(ui::secondary(status).key("update-check").on_press(open)),
        )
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
                            .key("update-save")
                            .on_press(save_proxy),
                    ),
            )
            .child(message(
                "用 {url} 代表原始下载地址。代理同时用于更新清单、签名和更新包。",
            ));
    }
    if s.updater.installed.is_none() {
        panel = panel.child(message("自动检查和下载适用于 Windows x64 安装版。"));
    }
    panel
}
