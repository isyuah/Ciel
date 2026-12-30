use super::{Content, Hover, Phase, Route, github, local};
use crate::{State, links, tooltip, ui};
use rune::{Align, Color, El, Side, TextStyle, Tx, col, el, icon, row};
use rune_kit::syntax::SyntaxTheme;
use rune_theme_opencode::{icons as ic, kit};

fn detail(text: impl Into<String>) -> El {
    ui::label(text, 12., 480.)
        .color(ui::muted())
        .w_full()
        .truncate()
}
fn heading(symbol: &'static rune::Icon, title: &str) -> El {
    row()
        .w_full()
        .gap(8.)
        .center_y()
        .child(icon(symbol, 16.).color(ui::accent()))
        .child(ui::label(title, 14., 620.).grow(1.).shrink().truncate())
}
fn snippet(lines: &[local::Line]) -> El {
    let theme = SyntaxTheme::from_kit(kit(true));
    let mut body = ui::inset(col().w_full().py(6.));
    for line in lines {
        let mut strip = row().w_full().h(18.).center_y().gap(9.).px(8.);
        if line.selected {
            strip = strip.fill(Color::srgba(0x78aeff33));
        }
        body = body.child(
            strip
                .child(
                    ui::label(format!("{:>5}", line.number), 11., 500.)
                        .font(TextStyle::new(11., 500.).mono())
                        .color(Color::WHITE.alpha(if line.selected { 1. } else { 0.5 })),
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
                        .h(186.)
                        .pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
                )
                .key("photo"),
            )
            .child(detail(format!("{w:.0} × {h:.0} px")).key("dimensions"))
    } else {
        panel
    }
}
fn pill(text: &str, ink: Color) -> El {
    row()
        .radius(10.)
        .px(8.)
        .h(21.)
        .center_y()
        .max_w(126.)
        .shrink()
        .fill(ink.alpha(0.14))
        .child(ui::label(text, 11.5, 560.).color(ink).shrink().truncate())
}
fn github_header(link: &github::Link, status: Option<github::Status>) -> El {
    let mut header = row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(icon(&ic::GITHUB, 17.).color(Color::WHITE))
        .child(
            ui::label(&link.repo, 14., 620.)
                .grow(1.)
                .shrink()
                .truncate(),
        );
    if let Some(state) = status {
        use github::Status;
        let (text, color) = match state {
            Status::Open => ("Open", 0x63df92ff),
            Status::Merged => ("Merged", 0xc398ffff),
            Status::Closed => ("Closed", 0xff858bff),
            Status::Draft => ("Draft", 0xb7b9c0ff),
        };
        header = header.child(pill(text, Color::srgba(color)));
    }
    if !matches!(link.kind, github::Kind::Repo | github::Kind::Blob { .. }) {
        header = header.child(ui::label(link.suffix(), 13., 560.).color(ui::muted()));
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
    if !info.byline.is_empty() {
        panel = panel.child(detail(&info.byline));
    }
    if !info.labels.is_empty() {
        let mut labels = row().w_full().gap(5.);
        for label in &info.labels {
            labels = labels.child(pill(label, Color::srgba(0xa7ceffff)));
        }
        panel = panel.child(labels);
    }
    if let Some(changes) = &info.changes {
        panel = panel.child(
            row()
                .center_y()
                .gap(10.)
                .child(
                    ui::label(format!("+{}", changes.additions), 13., 570.)
                        .color(Color::srgba(0x63df92ff)),
                )
                .child(
                    ui::label(format!("−{}", changes.deletions), 13., 570.)
                        .color(Color::srgba(0xff858bff)),
                )
                .child(
                    ui::label(format!("{} 个文件变更", changes.files), 12., 470.)
                        .color(ui::muted()),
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
pub(super) fn card(s: &State, h: &Hover) -> Option<El> {
    let token = h.token;
    let frame = ui::floating_panel()
        .key("link-preview")
        .w(448.)
        .max_h(490.)
        .padding(14.)
        .gap(8.)
        .scroll(rune::ScrollSpec::default())
        .hit()
        .anchored_rect_fit(h.rect, Side::Bottom, Align::Start, 5.)
        .on_hover_change(move |s: &mut State, inside, tx| {
            s.link_preview.card_hover(token, inside, tx)
        });
    let mut panel = col().w_full().gap(8.);
    let body = match &h.phase {
        Phase::Waiting(_) => return None,
        Phase::Thread => {
            let Route::Thread(key) = &h.route else {
                unreachable!()
            };
            if let Some(&id) = s.rpc.threads.get(key) {
                tooltip::thread_panel(s, id, panel.key("thread"))
            } else {
                panel.key("thread-id").child(heading(&ic::NEW_SESSION, key))
            }
        }
        Phase::Loading => panel.key("loading").child(detail("正在加载预览…")),
        Phase::Ready(None) => {
            panel = panel.key("unavailable");
            if let Route::Github(_, link) = &h.route {
                panel = panel.child(github_header(link, None));
                if matches!(link.kind, github::Kind::Blob { .. }) {
                    panel = panel.child(detail(link.suffix()));
                }
                panel.child(detail(&h.address))
            } else {
                panel.child(heading(&ic::LINK, &h.address))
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
                    panel = panel
                        .child(heading(&ic::GLOBE, &page.site))
                        .child(detail(&page.url));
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
                }
                Content::File(file) => {
                    let symbol = if file.directory {
                        &ic::FOLDER
                    } else if card.image.is_some() {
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
                    panel = panel
                        .child(heading(symbol, &name))
                        .child(
                            ui::label(path.trim_start_matches(r"\\?\"), 12., 480.)
                                .w_full()
                                .wrap_anywhere()
                                .color(ui::muted()),
                        )
                        .child(detail(&file.metadata));
                    if let Some(lines) = &file.lines {
                        panel = panel.child(snippet(lines));
                    }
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
        frame.child(body).child(ui::divider().key("rule")).child(
            row()
                .key("actions")
                .w_full()
                .justify_end()
                .gap(6.)
                .child(ui::ghost("复制链接").key("preview-copy").on_press(
                    move |s: &mut State, tx: &mut Tx| {
                        tx.copy(copy.clone());
                        s.link_preview.dismiss();
                    },
                ))
                .child(
                    ui::secondary("打开")
                        .key("preview-open")
                        .on_press(move |s: &mut State, tx: &mut Tx| links::open(s, &open, tx)),
                ),
        ),
    )
}
