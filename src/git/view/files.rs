use super::{body, heading, icon_button, note, scroll, search, stats, subdued, transfer};
use crate::git::{Discard, repo::HunkAction};
use crate::workbench::reader;
use crate::{
    State,
    git::{Changes, Kind, Outcome, Page, repo, repository, run, write},
    ui::{self, label},
};
use rune::{Color, El, TextEdit, TextStyle, Tx, col, el, icon, row};
use rune_kit::diff::{Annotation, DiffView, LineRange, Side};
use rune_theme_opencode::icons as ic;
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

fn status_chip(status: char) -> El {
    let tone = match status {
        'A' => ui::Tone::Success,
        'D' => ui::Tone::Danger,
        'R' => ui::Tone::Accent,
        _ => ui::Tone::Warning,
    };
    ui::badge(status.to_string(), tone)
        .size(22., 22.)
        .px(0.)
        .radius(6.)
}

fn more_actions(s: &State) -> El {
    let d = &s.git.drawer;
    let detail = d.detail.as_ref().unwrap();
    let mut menu = ui::popup(
        "git-detail-more",
        rune::Side::Bottom,
        rune::Align::End,
        176.,
    )
    .key("git-file-actions")
    .modal(true, |s: &mut State| {
        s.git.drawer.detail.as_mut().unwrap().more_open = false
    })
    .modal_escape_dismiss(false)
    .child(
        ui::action(&ic::COPY, "复制补丁", false)
            .key("git-copy-file")
            .on_press(|s: &mut State, tx: &mut Tx| {
                let detail = s.git.drawer.detail.as_mut().unwrap();
                detail.more_open = false;
                super::copy(tx, detail.patch.clone());
            }),
    )
    .child(
        ui::action(&ic::OPEN_FILE, "在外部编辑器打开", false).on_press(
            |s: &mut State, tx: &mut Tx| {
                s.git.drawer.detail.as_mut().unwrap().more_open = false;
                open_file(s, true, tx);
            },
        ),
    );
    if matches!(d.page, Page::Work | Page::Staged) && detail.file.status != 'U' {
        menu = menu.child(ui::divider()).child(
            ui::danger("丢弃更改…")
                .key("git-discard-file")
                .disabled(s.git.job.is_some())
                .on_press(|s: &mut State| {
                    let detail = s.git.drawer.detail.as_mut().unwrap();
                    detail.more_open = false;
                    detail.confirming = Some(crate::git::Discard::File);
                }),
        );
    }
    menu
}

fn file_row(s: &State, index: usize) -> El {
    let page = s.git.drawer.page;
    let file = &list(s, page).unwrap().files[index];
    let selected = s
        .git
        .drawer
        .detail
        .as_ref()
        .is_some_and(|d| d.file.path == file.path);
    let title = file.title();
    let (dir, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
    let badge = status_chip(file.status);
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
        ui::badge("二进制", ui::Tone::Neutral)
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
        .fill(if selected {
            ui::accent().alpha(0.17)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(crate::ui::hover())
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
    let input = search(&s.git.drawer.commit, "git-subject", "提交标题")
        .on_edit(|s: &mut State| &mut s.git.drawer.commit);
    let description = ui::editor(&s.git.drawer.body, TextStyle::new(13., 450.).lh(20.))
        .key("git-commit-body")
        .label("提交正文")
        .placeholder("正文（可选）", ui::muted())
        .w_full()
        .wrap_anywhere()
        .on_edit(|s: &mut State| &mut s.git.drawer.body);
    ui::inset(col().padding(9.).gap(6.).w_full())
        .key("git-commit")
        .child(input)
        .child(
            ui::inline_panel()
                .px(8.)
                .py(5.)
                .child(rune::auto_grow(description, 1, 4)),
        )
        .child(
            row()
                .justify_end()
                .gap(8.)
                .w_full()
                .child(crate::git::message::button(s))
                .child(
                    ui::primary("提交暂存更改")
                        .key("git-commit-submit")
                        .disabled(s.git.job.is_some() || s.git.drawer.generation.is_some())
                        .on_press(|s: &mut State| {
                            let mut message = s.git.drawer.commit.text.trim().to_owned();
                            if message.is_empty() {
                                s.toast("请填写或生成提交说明");
                                return;
                            }
                            let body = s.git.drawer.body.text.trim();
                            if !body.is_empty() {
                                message.push_str("\n\n");
                                message.push_str(body);
                            }
                            let expected = repository(s).unwrap().staged.clone();
                            write(s, move |location| {
                                repo::commit(&location.current.path, &message, &expected, false)?;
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
            icon_button(&ic::COPY, "复制全部 Patch")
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
        panel = panel.child(ui::kv_text("远端基准", sha));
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

fn target(s: &State, old: bool) -> Result<std::path::PathBuf, &'static str> {
    let d = &s.git.drawer;
    let file = &d.detail.as_ref().unwrap().file;
    let name = if old {
        file.old_path.as_ref().unwrap_or(&file.path)
    } else {
        &file.path
    };
    let path = Path::new(name);
    if path
        .components()
        .any(|p| !matches!(p, Component::Normal(_)))
    {
        return Err("无效文件路径");
    }
    let root = repository(s).map_or(&d.project, |r| &r.location.current.path);
    Ok(root.join(path))
}
fn open_file(s: &mut State, external: bool, tx: &mut Tx) {
    let path = match target(s, false) {
        Ok(path) => path,
        Err(error) => return s.toast(error),
    };
    if !path.is_file() {
        s.toast("此文件在工作区中已不存在");
        return;
    }
    let diff = &s.git.drawer.detail.as_ref().unwrap().diff;
    let location = diff.selection().and_then(|range| {
        let line = |at: rune_kit::diff::LineRef| {
            if at.side == Side::New {
                return Some(at.line);
            }
            let row = diff.row_of_line(range.file, Side::Old, at.line)?;
            (row..diff.row_count()).find_map(|r| diff.row_meta(r)?.new_line)
        };
        let a = line(range.start)? as usize;
        let b = line(range.end)? as usize;
        Some(crate::link_preview::local::Location {
            start: a.min(b),
            end: a.max(b),
            column: None,
        })
    });
    if external {
        crate::links::external(s, &path, location, tx);
    } else {
        s.menu = None;
        crate::links::open_local(s, path, location, tx);
    }
}
fn selected_code(s: &State, range: LineRange) -> Result<crate::references::Code, &'static str> {
    let path = target(s, range.start.side == Side::Old)?;
    reader::diff_code(&s.git.drawer.detail.as_ref().unwrap().diff, range, path)
}
fn annotate(s: &mut State, range: LineRange, tx: &mut Tx) {
    let code = match selected_code(s, range) {
        Ok(code) => code,
        Err(error) => return s.toast(error),
    };
    let detail = s.git.drawer.detail.as_mut().unwrap();
    if detail
        .note
        .as_ref()
        .is_some_and(|(_, text)| !text.text.is_empty())
    {
        tx.focus("git-note", false);
        tx.scroll_into_view("git-note");
        return;
    }
    detail.note = Some((code, TextEdit::default()));
    detail
        .diff
        .set_annotations(vec![Annotation::new(range.file, range.end, "draft")]);
    tx.focus("git-note", false);
    tx.scroll_into_view("git-note");
}
fn take_note(s: &mut State) -> (crate::references::Code, TextEdit) {
    let detail = s.git.drawer.detail.as_mut().unwrap();
    detail.diff.set_annotations(vec![]);
    detail.note.take().unwrap()
}
fn comment(s: &State, _: &Annotation) -> El {
    let (code, text) = s.git.drawer.detail.as_ref().unwrap().note.as_ref().unwrap();
    ui::inline_panel()
        .w_full()
        .gap(6.)
        .padding(8.)
        .child(
            reader::note_input(text, "git-note").on_edit(|s: &mut State| {
                &mut s
                    .git
                    .drawer
                    .detail
                    .as_mut()
                    .unwrap()
                    .note
                    .as_mut()
                    .unwrap()
                    .1
            }),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(label(code.lines(), 12., 510.).color(subdued()).grow(1.))
                .child(ui::ghost("取消").h(26.).on_press(|s: &mut State| {
                    take_note(s);
                }))
                .child(
                    ui::primary("添加批注")
                        .key("git-note-save")
                        .h(26.)
                        .disabled(text.text.trim().is_empty())
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let (mut code, text) = take_note(s);
                            code.comment = text.text.trim().to_owned();
                            reader::insert_code(s, &code, None, tx);
                        }),
                ),
        )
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

fn selected_hunk(detail: &crate::git::Detail, range: LineRange) -> Option<usize> {
    if detail.file.status != 'M' || detail.diff.files().len() != 1 {
        return None;
    }
    let contains = |h: &rune_kit::diff::Hunk, at: rune_kit::diff::LineRef| {
        (h.first_u64(at.side)..h.end_u64(at.side)).contains(&u64::from(at.line))
    };
    detail.diff.files()[0]
        .hunks
        .iter()
        .position(|h| contains(h, range.start) && contains(h, range.end))
}

fn hunk_action(s: &mut State, hunk: usize, discard: bool) {
    let staged = s.git.drawer.page == Page::Staged;
    let detail = s.git.drawer.detail.as_ref().unwrap();
    let paths = detail.file.paths();
    let expected = detail.patch.clone();
    let (action, message) = match (staged, discard) {
        (false, false) => (HunkAction::Stage, "已暂存变更块"),
        (true, false) => (HunkAction::Unstage, "已取消暂存变更块"),
        (false, true) => (HunkAction::Discard, "已丢弃变更块"),
        (true, true) => (HunkAction::DiscardStaged, "已从暂存区和工作区丢弃变更块"),
    };
    write(s, move |location| {
        repo::apply_hunk(&location.current.path, action, &paths, &expected, hunk)?;
        Ok(Outcome::Done(message.into()))
    });
}
fn hunk_header(s: &State, index: usize) -> El {
    let d = &s.git.drawer;
    let hunk = &d.detail.as_ref().unwrap().diff.files()[0].hunks[index];
    let title = format!(
        "@@ -{} +{} @@",
        hunk.first_u64(Side::Old),
        hunk.first_u64(Side::New)
    );
    row()
        .key(format!("hunk-{index}"))
        .w_full()
        .h_full()
        .center_y()
        .gap(5.)
        .px(6.)
        .sticky_left(0.)
        .child(
            label(title, 12., 530.)
                .color(subdued())
                .grow(1.)
                .shrink()
                .min_w(0.)
                .truncate(),
        )
        .child(
            ui::secondary(if d.page == Page::Staged {
                "取消暂存"
            } else {
                "暂存"
            })
            .key(format!("hunk-stage-{index}"))
            .h(22.)
            .px(6.)
            .disabled(s.git.job.is_some())
            .on_press(move |s: &mut State| hunk_action(s, index, false)),
        )
        .child(
            ui::ghost("丢弃")
                .key(format!("hunk-discard-{index}"))
                .h(22.)
                .px(6.)
                .disabled(s.git.job.is_some())
                .on_press(move |s: &mut State| {
                    s.git.drawer.detail.as_mut().unwrap().confirming = Some(Discard::Hunk(index));
                }),
        )
}

pub(super) fn detail(s: &State, paired: bool) -> El {
    let d = &s.git.drawer;
    let detail = d.detail.as_ref().unwrap();
    let mut bar = row()
        .key("git-detail-header")
        .w_full()
        .gap(7.)
        .center_y()
        .child(
            icon_button(
                if paired { &ic::CLOSE } else { &ic::ARROW_LEFT },
                if paired {
                    "收起差异"
                } else {
                    "返回文件列表"
                },
            )
            .key("git-back")
            .on_press(|s: &mut State| {
                s.git.epoch += 1;
                s.git.drawer.detail = None;
            }),
        )
        .child(status_chip(detail.file.status))
        .child(
            label(detail.file.title(), 13., 560.)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .truncate()
                .help(detail.file.title()),
        )
        .child(navigation(s, &detail.file.path));
    if matches!(d.page, Page::Work | Page::Staged) {
        bar = bar.child(stage_button(s, detail.file.paths()).key("git-stage-file"));
    }

    let tools = row()
        .key("git-detail-tools")
        .w_full()
        .center_y()
        .gap(4.)
        .flex_wrap()
        .child(
            ui::action(
                if d.split { &ic::UNIFIED } else { &ic::SPLIT },
                if d.split {
                    "统一差异"
                } else {
                    "左右对比"
                },
                false,
            )
            .h(27.)
            .px(7.)
            .gap(5.)
            .key("git-diff-mode")
            .on_press(|s: &mut State| {
                let d = &mut s.git.drawer;
                d.split = !d.split;
                d.detail.as_mut().unwrap().diff.set_mode(if d.split {
                    rune_kit::diff::DiffMode::Split
                } else {
                    rune_kit::diff::DiffMode::Unified
                });
            }),
        )
        .child(
            ui::action(&ic::FILE_DOCUMENT, "预览源文件", false)
                .h(27.)
                .px(7.)
                .gap(5.)
                .key("git-source")
                .help("在工作区预览源文件")
                .on_press(|s: &mut State, tx: &mut Tx| open_file(s, false, tx)),
        )
        .child(el().grow(1.))
        .child(
            icon_button(&ic::OUTLINE_DOTS, "更多文件操作")
                .key("git-detail-more")
                .on_press(|s: &mut State| s.git.drawer.detail.as_mut().unwrap().more_open = true),
        );

    let actions = detail.diff.selection().map(|range| {
        let mut actions = row()
            .center_y()
            .w_full()
            .gap(6.)
            .child(ui::ghost("引用").key("git-quote").h(27.).on_press(
                move |s: &mut State, tx: &mut Tx| match selected_code(s, range) {
                    Ok(code) => reader::insert_code(s, &code, None, tx),
                    Err(error) => s.toast(error),
                },
            ))
            .child(
                ui::ghost("批注")
                    .key("git-comment")
                    .h(27.)
                    .on_press(move |s: &mut State, tx: &mut Tx| annotate(s, range, tx)),
            );
        if matches!(d.page, Page::Work | Page::Staged)
            && let Some(hunk) = selected_hunk(detail, range)
        {
            let staged = d.page == Page::Staged;
            actions = actions.child(el().grow(1.)).child(
                ui::secondary(if staged {
                    "取消暂存此块"
                } else {
                    "暂存此块"
                })
                .key("git-stage-hunk")
                .h(27.)
                .disabled(s.git.job.is_some())
                .help("应用选区所在的完整变更块")
                .on_press(move |s: &mut State| hunk_action(s, hunk, false)),
            );
        }
        actions
    });
    let mut panel = body()
        .key("git-detail")
        .child(bar)
        .child(tools)
        .children(actions);
    if let Some(discard) = detail.confirming {
        let staged = d.page == Page::Staged;
        let action = if matches!(discard, Discard::Hunk(_)) {
            if staged {
                "从暂存区和工作区丢弃选中变更块"
            } else {
                "丢弃选中变更块"
            }
        } else if staged {
            "从暂存区和工作区移除这份更改"
        } else if detail.file.status == 'A' {
            "删除此新增文件"
        } else {
            "丢弃未暂存的更改"
        };
        panel = panel.child(
            ui::inset(col().w_full().padding(9.).gap(7.))
                .key("git-discard-confirm")
                .border(1., ui::Tone::Danger.colors().1)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(6.)
                        .child(icon(&ic::WARNING, 14.).color(ui::Tone::Danger.ink()))
                        .child(
                            label(format!("确认{action}？{}", detail.file.title()), 12.5, 520.)
                                .color(ui::Tone::Danger.ink())
                                .grow(1.)
                                .shrink()
                                .min_w(0.)
                                .wrap_anywhere(),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .justify_end()
                        .gap(6.)
                        .child(ui::ghost("取消").h(26.).on_press(|s: &mut State| {
                            s.git.drawer.detail.as_mut().unwrap().confirming = None
                        }))
                        .child(
                            ui::danger("确认丢弃")
                                .h(26.)
                                .on_press(move |s: &mut State| {
                                    if let Discard::Hunk(index) = discard {
                                        hunk_action(s, index, true);
                                        return;
                                    }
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
                                }),
                        ),
                ),
        );
    }
    let interactive = matches!(d.page, Page::Work | Page::Staged)
        && detail.file.status == 'M'
        && detail.diff.files().len() == 1
        && !detail.diff.files()[0].hunks.is_empty();
    // Rune emits gap rows before hunks with preceding unchanged lines. At line
    // one the file header takes the place of the missing initial gap.
    let first_header = interactive && detail.diff.files()[0].hunks[0].first_u64(Side::Old) <= 1;
    let view = DiffView::new(
        |s: &State| &s.git.drawer.detail.as_ref().unwrap().diff,
        |s: &mut State| &mut s.git.drawer.detail.as_mut().unwrap().diff,
    )
    .key(format!("git-patch-{}", detail.file.path))
    .look(
        ui::DiffTheme {
            light: !ui::is_dark(),
        }
        .look(TextStyle::new(13., 450.).mono().lh(22.)),
    )
    .header_height(if first_header { 28. } else { 0. })
    .sticky_headers(false)
    .file_header(move |s, _, _| {
        if first_header {
            hunk_header(s, 0)
        } else {
            el()
        }
    })
    .decorate_row(move |s, meta, original| {
        if interactive
            && let rune_kit::diff::DiffRowKind::Gap(index) = meta.kind
            && index
                < s.git.drawer.detail.as_ref().unwrap().diff.files()[0]
                    .hunks
                    .len()
        {
            hunk_header(s, index)
        } else {
            original
        }
    })
    .scroll_bar(true)
    .focusable(true)
    .on_comment(annotate)
    .annotation(comment)
    .build(s, crate::ui::kit())
    .w_full()
    .grow(1.)
    .shrink()
    .min_h(0.)
    .clip_rounded(9.);
    panel
        .child(view)
        .children(detail.more_open.then(|| more_actions(s)))
}
