use super::{body, card, heading, icon_button, note, scroll, search, stats, subdued, transfer};
use crate::{
    State,
    git::{Changes, Kind, Outcome, Page, repo, repository, run, write},
    ui::{self, label},
};
use rune::{Color, El, TextEdit, TextStyle, Tx, col, el, row};
use rune_kit::diff::{DiffLook, DiffView};
use rune_theme_opencode::{icons as ic, kit};
use std::path::{Component, Path};

pub(super) fn list(s: &State, page: Page) -> Option<&Changes> {
    let d = &s.git.drawer;
    match page {
        Page::Work => Some(&repository(s)?.work),
        Page::Staged => Some(&repository(s)?.staged),
        Page::Remote => Some(&d.remote.as_ref()?.1),
        Page::Turn | Page::Session if s.sessions[d.id].workspace.project != d.project => None,
        Page::Turn => s.git.history.live.get(&d.id),
        Page::Session => s.git.history.sessions.get(&d.id),
        Page::Compare => Some(&d.comparison.as_ref()?.changes),
        _ => None,
    }
}

fn load(s: &mut State, index: Option<usize>, tx: &mut Tx) {
    let d = &s.git.drawer;
    let changes = list(s, d.page).unwrap();
    if !matches!(d.page, Page::Work | Page::Staged) {
        if let Some(i) = index {
            s.git
                .drawer
                .show(changes.files[i].clone(), changes.file_patch(i));
        } else {
            super::copy(tx, changes.patch.clone());
        }
        return;
    }
    let file = index.map(|i| changes.files[i].clone());
    let staged = d.page == Page::Staged;
    let root = repository(s).unwrap().location.current.path.clone();
    run(s, Kind::Read(s.git.epoch), move || {
        let paths = file.as_ref().map(|f| f.paths()).unwrap_or_default();
        let bytes = repo::local_patch(&root, staged, &paths)?;
        if bytes.is_empty() {
            return Err("变更已更新，请刷新".into());
        }
        let patch = repo::text(bytes)?;
        Ok(match file {
            Some(file) => Outcome::Detail(file, patch),
            None => Outcome::Copy(patch),
        })
    });
}
fn change_stage(s: &mut State, paths: Vec<String>) {
    let staged = s.git.drawer.page == Page::Staged;
    write(s, move |location| {
        let root = &location.current.path;
        if staged {
            repo::unstage(root, &paths)?;
            Ok(Outcome::Done("已取消暂存".into()))
        } else {
            repo::stage(root, &paths)?;
            Ok(Outcome::Done("已暂存更改".into()))
        }
    });
}

fn stage_button(s: &State, paths: Vec<String>) -> El {
    let button = if s.git.drawer.page == Page::Staged {
        icon_button(&ic::MINUS, "取消暂存文件")
    } else {
        icon_button(&ic::PLUS, "暂存文件")
    };
    button
        .disabled(s.git.job.is_some())
        .on_press(move |s: &mut State| change_stage(s, paths.clone()))
}

fn file_row(s: &State, index: usize) -> El {
    let page = s.git.drawer.page;
    let file = &list(s, page).unwrap().files[index];
    let title = file.title();
    let (dir, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
    let color = match file.status {
        'A' => super::added(),
        'D' => super::removed(),
        'R' => Color::srgba(0xd2b9ffff),
        _ => Color::srgba(0x99caffff),
    };
    let badge = row()
        .size(22., 22.)
        .center()
        .radius(6.)
        .fill(color.alpha(0.16))
        .child(label(file.status.to_string(), 12., 660.).color(color));
    let mut path = row()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .center_y()
        .gap(7.)
        .child(label(name, 13., 570.).truncate().shrink());
    if !dir.is_empty() {
        path = path.child(
            label(dir, 12., 450.)
                .color(subdued())
                .truncate()
                .shrink()
                .min_w(0.),
        );
    }
    let counts = if file.binary {
        label("二进制", 12., 500.).color(subdued())
    } else {
        super::delta(file.additions, file.deletions)
    };
    let line = row()
        .h(34.)
        .center_y()
        .gap(8.)
        .px(6.)
        .radius(8.)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .role("button")
        .focusable(true)
        .label(title.clone())
        .help(title)
        .hover_fill(Color::WHITE.alpha(0.10))
        .child(badge)
        .child(path)
        .child(counts)
        .on_press(move |s: &mut State, tx: &mut Tx| load(s, Some(index), tx));
    let mut entry = row().w_full().center_y().gap(4.).h(38.).child(line);
    if matches!(page, Page::Work | Page::Staged) {
        entry = entry.child(stage_button(s, file.paths()));
    }
    entry
}

fn commit(s: &State) -> El {
    let input = search(&s.git.drawer.commit, "git-subject", "提交说明")
        .on_edit(|s: &mut State| &mut s.git.drawer.commit);
    card("提交").key("git-commit").child(input).child(
        row()
            .justify_end()
            .gap(8.)
            .w_full()
            .child(
                ui::secondary("生成提交说明")
                    .key("git-generate")
                    .on_press(|s: &mut State| {
                        s.git.drawer.commit = TextEdit::new(repository(s).unwrap().staged.subject())
                    }),
            )
            .child(
                ui::primary("提交暂存更改")
                    .disabled(s.git.job.is_some())
                    .on_press(|s: &mut State| {
                        let message = s.git.drawer.commit.text.trim().to_owned();
                        if message.is_empty() {
                            s.toast("请填写或生成提交说明");
                            return;
                        }
                        let expected = repository(s).unwrap().staged.clone();
                        write(s, move |location| {
                            repo::commit(&location.current.path, &message, &expected)?;
                            Ok(Outcome::Committed)
                        });
                    }),
            ),
    )
}

fn file_list(s: &State) -> El {
    let d = &s.git.drawer;
    let panel = ui::inset(col().w_full().padding(10.).gap(8.));
    let Some(changes) = list(s, d.page).filter(|c| !c.files.is_empty()) else {
        let message = match d.page {
            Page::Staged => "暂存区为空",
            Page::Work => "没有未暂存的更改",
            Page::Remote if s.git.remote.is_some() => "正在读取远端差异…",
            Page::Compare => "两个工作区内容相同",
            _ => "暂无文件变更",
        };
        return panel
            .key("git-empty")
            .child(heading("文件变更"))
            .child(note(message));
    };
    let mut bar = row()
        .w_full()
        .gap(6.)
        .center_y()
        .child(heading("文件变更"))
        .child(el().grow(1.))
        .child(
            ui::secondary("复制全部 Patch")
                .px(10.)
                .on_press(|s: &mut State, tx: &mut Tx| load(s, None, tx)),
        );
    if matches!(d.page, Page::Work | Page::Staged) {
        let title = if d.page == Page::Staged {
            "取消暂存全部"
        } else {
            "暂存全部"
        };
        bar = bar.child(
            ui::secondary(title)
                .key("git-stage-all")
                .px(10.)
                .disabled(s.git.job.is_some())
                .on_press(|s: &mut State| change_stage(s, vec![])),
        );
    }
    let files = col().w_full().virtual_rows(
        changes.files.len(),
        38.,
        |s: &State, i| format!("git-file-{:?}-{}-{i}", s.git.drawer.page, s.git.epoch).into(),
        file_row,
    );
    panel
        .key("git-files")
        .grow(1.)
        .shrink()
        .min_h(0.)
        .child(bar)
        .child(stats(changes.total()))
        .child(ui::divider())
        .child(scroll(&format!("git-list-{:?}", d.page)).child(files))
}

pub(super) fn changes(s: &State) -> El {
    let d = &s.git.drawer;
    let mut panel = body().key("git-changes-page");
    if matches!(d.page, Page::Turn | Page::Session)
        && s.sessions[d.id].workspace.project != d.project
    {
        return panel.child(note("请先在此项目中打开对话。"));
    }
    if let Some((sha, _)) = &d.remote
        && d.page == Page::Remote
    {
        panel = panel.child(note(format!("远端基准 · {sha}")));
    }
    if d.page == Page::Compare {
        panel = panel.child(transfer(s));
    }
    if d.page == Page::Session && s.sessions[d.id].history.cursor.is_some() {
        panel = panel.child(
            ui::secondary("加载更早的会话变更")
                .on_press(|s: &mut State| s.load_turns(s.git.drawer.id)),
        );
    }
    panel = panel.child(file_list(s));
    if matches!(d.page, Page::Work | Page::Staged)
        && !repository(s).unwrap().staged.files.is_empty()
    {
        panel = panel.child(commit(s));
    }
    panel
}

fn open_file(s: &mut State, tx: &mut Tx) {
    let d = &s.git.drawer;
    let path = Path::new(&d.detail.as_ref().unwrap().file.path);
    if path
        .components()
        .any(|p| !matches!(p, Component::Normal(_)))
    {
        s.toast("无效文件路径");
        return;
    }
    let root = repository(s).map_or(&d.project, |r| &r.location.current.path);
    let path = root.join(path);
    if !path.is_file() {
        s.toast("此文件在工作区中已不存在");
        return;
    }
    let editor = s.prefs.editor.trim();
    if editor.is_empty() && !cfg!(windows) {
        if let Err(e) = tx.reveal_path(path) {
            s.notices.report(e.to_string());
        }
        return;
    }
    let program = if editor.is_empty() {
        "notepad.exe"
    } else {
        editor
    };
    match std::process::Command::new(program).arg(path).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => s.notices.report(format!("无法启动编辑器，{e}")),
    }
}
fn navigation(s: &State, path: &str) -> El {
    let Some(changes) = list(s, s.git.drawer.page) else {
        return label("变更已更新", 12., 500.).color(subdued());
    };
    let files = &changes.files;
    let index = files.iter().position(|f| f.path == path);
    let prev = index.and_then(|i| i.checked_sub(1));
    let next = index.map(|i| i + 1).filter(|&i| i < files.len());
    let arrow = |control: El, dest: Option<usize>| {
        let disabled = dest.is_none() || s.git.job.is_some();
        control
            .disabled(disabled)
            .opacity(if disabled { 0.38 } else { 1. })
            .on_press(move |s: &mut State, tx: &mut Tx| {
                if let Some(i) = dest {
                    load(s, Some(i), tx);
                }
            })
    };
    let position = index.map_or_else(
        || "已更新".into(),
        |i| format!("{} / {}", i + 1, files.len()),
    );
    row()
        .gap(7.)
        .center_y()
        .child(arrow(
            icon_button(&ic::CHEVRON_LEFT, "上一文件").key("git-prev"),
            prev,
        ))
        .child(label(position, 12., 550.).color(subdued()))
        .child(arrow(
            icon_button(&ic::CHEVRON_RIGHT, "下一文件").key("git-next"),
            next,
        ))
}

pub(super) fn detail(s: &State) -> El {
    let d = &s.git.drawer;
    let detail = d.detail.as_ref().unwrap();
    let mut bar = row()
        .w_full()
        .gap(7.)
        .center_y()
        .child(
            icon_button(&ic::ARROW_LEFT, "返回文件列表")
                .key("git-back")
                .on_press(|s: &mut State| {
                    s.git.epoch += 1;
                    s.git.drawer.detail = None;
                }),
        )
        .child(
            label(detail.file.title(), 13., 550.)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .truncate()
                .help(detail.file.title()),
        )
        .child(navigation(s, &detail.file.path))
        .child(
            icon_button(&ic::COPY, "复制 Patch").on_press(|s: &mut State, tx: &mut Tx| {
                super::copy(tx, s.git.drawer.detail.as_ref().unwrap().patch.clone())
            }),
        )
        .child(icon_button(&ic::OPEN_FILE, "在外部编辑器打开").on_press(open_file));
    if matches!(d.page, Page::Work | Page::Staged) {
        bar = bar.child(stage_button(s, detail.file.paths()).key("git-stage-file"));
    }
    if matches!(d.page, Page::Work | Page::Staged) && detail.file.status != 'U' {
        bar = bar.child(
            icon_button(&ic::TRASH, "丢弃此文件更改")
                .on_press(|s: &mut State| s.git.drawer.detail.as_mut().unwrap().confirming = true),
        );
    }
    let mut panel = body().key("git-detail").child(bar);
    if detail.confirming {
        let staged = d.page == Page::Staged;
        let action = if staged {
            "从暂存区和工作区移除这份更改"
        } else if detail.file.status == 'A' {
            "删除此新增文件"
        } else {
            "丢弃未暂存的更改"
        };
        panel = panel
            .child(note(format!("确认{action}？{}", detail.file.title())))
            .child(
                row()
                    .gap(4.)
                    .child(ui::secondary("取消").on_press(|s: &mut State| {
                        s.git.drawer.detail.as_mut().unwrap().confirming = false
                    }))
                    .child(ui::danger("确认丢弃").on_press(move |s: &mut State| {
                        let detail = s.git.drawer.detail.as_ref().unwrap();
                        let paths = detail.file.paths();
                        let expected = detail.patch.clone();
                        write(s, move |location| {
                            repo::discard(
                                &location.current.path,
                                staged,
                                &paths,
                                expected.as_bytes(),
                            )?;
                            Ok(Outcome::Done("已丢弃文件更改".into()))
                        });
                    })),
            );
    }
    let view = DiffView::new(
        |s: &State| &s.git.drawer.detail.as_ref().unwrap().diff,
        |s: &mut State| &mut s.git.drawer.detail.as_mut().unwrap().diff,
    )
    .key(format!("git-patch-{}", detail.file.path))
    .look(DiffLook::from_kit(kit(true)).code_font(TextStyle::new(13., 450.).mono().lh(22.)))
    .scroll_bar(true)
    .build(s, kit(true))
    .w_full()
    .grow(1.)
    .shrink()
    .min_h(0.)
    .clip_rounded(9.);
    panel.child(view)
}
