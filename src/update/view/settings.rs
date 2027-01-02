use super::*;

fn toggle(s: &State, key: &str, label: &str, field: fn(&mut Preferences) -> &mut bool) -> El {
    let active = *field(&mut s.prefs.updates.clone());
    row()
        .key(format!("{key}-row"))
        .w_full()
        .center_y()
        .min_h(36.)
        .gap(10.)
        .child(ui::label(label, 13.5, 510.).grow(1.).shrink())
        .child(
            ui::toggle(active, false)
                .key(key.to_owned())
                .label(label.to_owned())
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let p = &mut s.prefs.updates;
                    let preview = p.preview;
                    let automatic = p.automatic;
                    let slot = field(p);
                    *slot = !*slot;
                    if p.preview != preview {
                        s.updater.events = None;
                        s.updater.phase = Phase::Idle;
                    }
                    if automatic != p.automatic || p.preview != preview {
                        s.updater.schedule(p, tx.clock());
                        tx.request_poll();
                    }
                    s.save_prefs();
                }),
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
            READY_LABEL,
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
            if cfg!(target_os = "macos") {
                "自动下载 .dmg 安装包，手动安装"
            } else if cfg!(target_os = "linux") {
                "自动下载 .deb 安装包，手动安装"
            } else {
                "自动下载，重启前询问"
            },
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
                .child(message(if cfg!(target_os = "macos") {
                    "自动检查和下载适用于 Apple 芯片的 Mac。"
                } else if cfg!(target_os = "linux") {
                    "自动检查和下载适用于 Linux amd64。"
                } else {
                    "自动检查和下载适用于 Windows x64 安装版。"
                })),
        );
    }
    panel
}
