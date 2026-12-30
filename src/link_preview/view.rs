use super::{Content, Hover, Phase, Route, github, local, web::PageKind};
use crate::{State, links, tooltip, ui};
use rune::{Align, Color, El, ScrollSpec, Side, TextStyle, Tx, col, el, icon, row};
use rune_kit::syntax::SyntaxTheme;
use rune_theme_opencode::{icons as ic, kit};

fn detail(text: impl Into<String>) -> El {
    ui::label(text, 12., 470.)
        .color(ui::muted())
        .w_full()
        .truncate()
}

fn meta_chips(items: &[String]) -> Option<El> {
    if items.is_empty() {
        return None;
    }
    let mut strip = row().w_full().center_y().flex_wrap().gap(6.);
    for item in items {
        strip = strip.child(ui::badge(item, ui::Tone::Neutral).h(20.).px(7.));
    }
    Some(strip)
}

fn snippet(lines: &[local::Line]) -> El {
    let theme = SyntaxTheme::from_kit(kit(true));
    let mut body = ui::inset(col().w_full().py(6.));
    for line in lines {
        let mut strip = row().w_full().h(18.).center_y().gap(9.).px(8.);
        if line.selected {
            strip = strip.fill(ui::accent().alpha(0.18));
        }
        body = body.child(
            strip
                .child(
                    ui::label(format!("{:>5}", line.number), 11., 500.)
                        .font(TextStyle::new(11., 500.).mono())
                        .color(Color::WHITE.alpha(if line.selected { 0.96 } else { 0.45 })),
                )
                .child(
                    rune::rich(line.text.clone(), theme.spans(&line.highlights, 0))
                        .font(TextStyle::new(12., 450.).mono())
                        .color(Color::WHITE)
                        .shrink()
                        .truncate(),
                ),
        );
    }
    body
}

fn picture(panel: El, image: &rune::Image) -> El {
    if let Some([w, h]) = image.intrinsic_size() {
        panel
            .child(
                ui::inset(
                    el().w_full()
                        .h(184.)
                        .pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
                )
                .key("photo"),
            )
            .child(
                row()
                    .key("dimensions")
                    .w_full()
                    .justify_end()
                    .child(ui::badge(format!("{w:.0} × {h:.0} px"), ui::Tone::Neutral).h(20.)),
            )
    } else {
        panel
    }
}

fn github_header(link: &github::Link, status: Option<github::Status>) -> El {
    let mut header = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(icon(&ic::GITHUB, 15.).color(Color::WHITE.alpha(0.88)))
        .child(
            ui::label(&link.repo, 13., 560.)
                .color(ui::muted())
                .grow(1.)
                .shrink()
                .truncate(),
        );
    if !matches!(link.kind, github::Kind::Repo | github::Kind::Blob { .. }) {
        header = header.child(ui::badge(link.suffix(), ui::Tone::Neutral).h(20.).px(7.));
    }
    if let Some(state) = status {
        use github::Status;
        let (text, tone) = match state {
            Status::Open => ("Open", ui::Tone::Success),
            Status::Merged => ("Merged", ui::Tone::Accent),
            Status::Closed => ("Closed", ui::Tone::Danger),
            Status::Draft => ("Draft", ui::Tone::Neutral),
        };
        header = header.child(ui::badge(text, tone).h(20.).px(7.));
    }
    header
}

fn github_body(mut panel: El, link: &github::Link, info: &github::Details) -> El {
    panel = panel.child(github_header(link, info.status));
    if !info.title.is_empty() {
        panel = panel.child(
            ui::label(&info.title, 15., 620.)
                .w_full()
                .wrap_anywhere()
                .max_lines(3),
        );
    }
    if let Some(meta) = meta_chips(&info.meta) {
        panel = panel.child(meta);
    }
    if !info.labels.is_empty() {
        let mut labels = row().w_full().flex_wrap().gap(5.);
        for label in &info.labels {
            labels = labels.child(ui::badge(label, ui::Tone::Accent).h(20.).px(7.));
        }
        panel = panel.child(labels);
    }
    if let Some(changes) = &info.changes {
        panel = panel.child(
            row()
                .center_y()
                .gap(8.)
                .child(
                    ui::label(format!("+{}", changes.additions), 12.5, 600.)
                        .color(ui::Tone::Success.ink()),
                )
                .child(
                    ui::label(format!("−{}", changes.deletions), 12.5, 600.)
                        .color(ui::Tone::Danger.ink()),
                )
                .child(
                    ui::badge(format!("{} 个文件", changes.files), ui::Tone::Neutral)
                        .h(20.)
                        .px(7.),
                ),
        );
    }
    if !info.summary.is_empty() {
        panel = panel.child(
            ui::label(&info.summary, 13., 460.)
                .color(ui::muted())
                .w_full()
                .wrap_anywhere()
                .max_lines(4),
        );
    }
    if let Some(lines) = &info.lines {
        panel = panel.child(snippet(lines));
    }
    panel
}

fn web_body(mut panel: El, page: &super::web::Page, has_image: bool) -> El {
    let host_icon = if page.github_host {
        &ic::GITHUB
    } else {
        &ic::GLOBE
    };
    match &page.kind {
        PageKind::File { kind_label, size } => {
            let mut source = row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(icon(host_icon, 14.).color(ui::muted()))
                .child(
                    ui::label(&page.site, 12.5, 550.)
                        .color(ui::muted())
                        .grow(1.)
                        .shrink()
                        .truncate(),
                )
                .child(ui::badge(kind_label, ui::Tone::Accent).h(20.).px(7.));
            if let Some(size) = size {
                source = source.child(ui::badge(size, ui::Tone::Neutral).h(20.).px(7.));
            }
            panel = panel.child(source);
            let file_icon = if has_image {
                &ic::OUTLINE_PHOTO
            } else {
                &ic::DOWNLOAD
            };
            panel = panel.child(
                ui::inset(row().w_full().padding(11.).gap(10.).center_y())
                    .child(icon(file_icon, 18.).color(ui::accent()))
                    .child(
                        col()
                            .gap(3.)
                            .grow(1.)
                            .shrink()
                            .child(
                                ui::label(&page.title, 14., 620.)
                                    .w_full()
                                    .wrap_anywhere()
                                    .max_lines(2),
                            )
                            .child(detail(&page.url)),
                    ),
            );
        }
        PageKind::Web => {
            panel = panel.child(
                row()
                    .w_full()
                    .center_y()
                    .gap(6.)
                    .child(icon(host_icon, 14.).color(ui::muted()))
                    .child(
                        ui::label(&page.site, 12.5, 550.)
                            .color(ui::muted())
                            .grow(1.)
                            .shrink()
                            .truncate(),
                    ),
            );
            if !page.title.is_empty() {
                panel = panel.child(
                    ui::label(&page.title, 15., 620.)
                        .w_full()
                        .wrap_anywhere()
                        .max_lines(3),
                );
            }
            if !page.description.is_empty() {
                panel = panel.child(
                    ui::label(&page.description, 13., 460.)
                        .max_lines(4)
                        .w_full()
                        .wrap_anywhere()
                        .color(ui::muted()),
                );
            }
            panel = panel.child(
                ui::label(&page.url, 11.5, 450.)
                    .color(Color::WHITE.alpha(0.45))
                    .w_full()
                    .truncate(),
            );
        }
    }
    panel
}

fn file_body(mut panel: El, file: &local::FileInfo, has_image: bool) -> El {
    let symbol = if file.directory {
        &ic::FOLDER
    } else if has_image {
        &ic::OUTLINE_PHOTO
    } else {
        &ic::FILE_DOCUMENT
    };
    let name = file
        .path
        .file_name()
        .unwrap_or(file.path.as_os_str())
        .to_string_lossy();
    let path = file.path.to_string_lossy();
    let mut header = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(icon(symbol, 16.).color(ui::accent()))
        .child(ui::label(name, 14., 620.).grow(1.).shrink().truncate())
        .child(ui::badge(&file.kind, ui::Tone::Neutral).h(20.).px(7.));
    if let Some(size) = &file.size {
        header = header.child(ui::badge(size, ui::Tone::Neutral).h(20.).px(7.));
    }
    panel = panel.child(header).child(
        ui::label(path.trim_start_matches(r"\\?\"), 11.5, 460.)
            .w_full()
            .wrap_anywhere()
            .color(ui::muted()),
    );
    if let Some(modified) = &file.modified {
        panel = panel.child(
            ui::label(modified, 11.5, 450.)
                .color(Color::WHITE.alpha(0.48))
                .w_full(),
        );
    }
    if let Some(lines) = &file.lines {
        panel = panel.child(snippet(lines));
    }
    panel
}

pub(super) fn card(s: &State, h: &Hover) -> Option<El> {
    let token = h.token;
    let frame = ui::floating_panel()
        .key("link-preview")
        .w(448.)
        .max_h(490.)
        .padding(14.)
        .gap(10.)
        .hit()
        .anchored_rect_fit(h.rect, Side::Bottom, Align::Start, 5.)
        .on_hover_change(move |s: &mut State, inside, tx| {
            s.link_preview.card_hover(token, inside, tx)
        });
    let mut panel = col().w_full().gap(9.);
    let body = match &h.phase {
        Phase::Waiting(_) => return None,
        Phase::Thread => {
            let Route::Thread(key) = &h.route else {
                unreachable!()
            };
            if let Some(&id) = s.sessions.threads.get(key) {
                tooltip::thread_panel(s, id, panel.key("thread"))
            } else {
                panel.key("thread-id").child(
                    row()
                        .w_full()
                        .gap(8.)
                        .center_y()
                        .child(icon(&ic::NEW_SESSION, 15.).color(ui::accent()))
                        .child(ui::label(key, 13.5, 600.).grow(1.).shrink().truncate()),
                )
            }
        }
        Phase::Loading => panel.key("loading").child(
            row()
                .w_full()
                .py(4.)
                .gap(8.)
                .center_y()
                .child(
                    icon(&ui::SPINNER, 14.)
                        .color(ui::accent())
                        .looping(rune::LoopSpec::rotation(0.9)),
                )
                .child(ui::label("正在加载预览…", 13., 500.).color(ui::muted())),
        ),
        Phase::Ready(None) => {
            panel = panel.key("unavailable");
            if let Route::Github(_, link) = &h.route {
                panel = panel.child(github_header(link, None));
                if matches!(link.kind, github::Kind::Blob { .. }) {
                    panel = panel.child(detail(link.suffix()));
                }
                panel.child(detail(&h.address))
            } else {
                panel.child(
                    row()
                        .w_full()
                        .gap(8.)
                        .center_y()
                        .child(icon(&ic::LINK, 15.).color(ui::accent()))
                        .child(
                            ui::label(&h.address, 13., 520.)
                                .grow(1.)
                                .shrink()
                                .truncate(),
                        ),
                )
            }
        }
        Phase::Ready(Some(card)) => {
            match &card.content {
                Content::Github(info) => {
                    let Route::Github(_, link) = &h.route else {
                        unreachable!()
                    };
                    panel = github_body(panel, link, info);
                }
                Content::Web(page) => {
                    panel = web_body(panel, page, card.image.is_some());
                }
                Content::File(file) => {
                    panel = file_body(panel, file, card.image.is_some());
                }
            }
            if let Some(image) = &card.image {
                panel = picture(panel, image);
            }
            panel.key("content")
        }
    };
    let open = h.address.clone();
    let copy = h.address.clone();
    Some(
        frame
            .child(
                col()
                    .key("preview-body")
                    .w_full()
                    .min_h(0.)
                    .shrink()
                    .max_h(404.)
                    .scroll(ScrollSpec::default())
                    .child(body),
            )
            .child(ui::divider().key("rule"))
            .child(
                row()
                    .key("actions")
                    .w_full()
                    .center_y()
                    .justify_end()
                    .gap(8.)
                    .child(
                        ui::ghost("复制链接")
                            .h(28.)
                            .px(10.)
                            .key("preview-copy")
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                tx.copy(copy.clone());
                                s.link_preview.dismiss();
                            }),
                    )
                    .child(
                        ui::primary("打开")
                            .h(28.)
                            .px(12.)
                            .key("preview-open")
                            .on_press(move |s: &mut State, tx: &mut Tx| links::open(s, &open, tx)),
                    ),
            ),
    )
}
