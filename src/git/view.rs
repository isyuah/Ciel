use super::{
    Changes, Kind, Outcome, Page, checkpoint, page, repo, repository,
    review::{self, Target},
    run,
    worktree::{self, Action},
    write,
};
use crate::{
    State,
    ui::{self, button, icon_button, label, muted, search},
};
use rune::{Color, El, ScrollSpec, TextEdit, TextStyle, Tx, col, el, icon, row};
use rune_kit::diff::{DiffLook, DiffView};
use rune_theme_opencode::{icons as ic, kit};
use std::path::{Component, Path};

fn stats((added, removed, count): (usize, usize, usize)) -> El {
    row()
        .center_y()
        .gap(5.)
        .child(label(format!("+{added}"), 12., 610.).color(Color::srgba(0x7beba1ff)))
        .child(label(format!("−{removed}"), 12., 610.).color(Color::srgba(0xff9991ff)))
        .child(label(format!("· {count} 个文件"), 12., 500.).color(muted()))
}
pub fn header(s: &State) -> El {
    let mut badge = button("")
        .key("git-changes")
        .label("查看 Git 变更")
        .help("变更、代码审查与工作区")
        .gap(4.);
    if super::is_worktree(s, s.active) {
        badge = badge.child(label("Worktree", 12., 580.).color(Color::srgba(0xd2b9ffff)));
    }
    let counts = s
        .git
        .repo
        .as_ref()
        .filter(|_| s.git.scanned.as_ref() == Some(&s.current().project))
        .map(|r| r.total)
        .or_else(|| s.git.history.live.get(&s.active).map(Changes::total));
    if let Some(total) = counts {
        badge = badge.child(stats(total));
    } else {
        badge = badge.child(icon(&ic::OUTLINE_LIST_CHANGELOG, 16.).color(muted()));
    }
    badge.on_press(|s: &mut State| s.open_git(s.active))
}
pub(super) fn copy(tx: &mut Tx, patch: String) {
    tx.copy_then(patch, |s: &mut State, result, _| match result {
        Ok(_) => s.toast("已复制补丁"),
        Err(e) => s.error = Some(e.to_string()),
    });
}
fn selected(title: &str, active: bool) -> El {
    let b = button(title).focusable(true);
    if active {
        b.fill(Color::WHITE.alpha(0.16))
    } else {
        b
    }
}
fn tabs(s: &State, options: &[(Page, &str)]) -> El {
    let mut bar = row().center_y().gap(3.);
    for &(tab, name) in options {
        bar = bar.child(
            selected(name, s.git.drawer.page == tab)
                .key(format!("git-{tab:?}"))
                .on_press(move |s: &mut State| page(s, tab)),
        );
    }
    bar
}
fn note(text: impl Into<String>) -> El {
    label(text, 13., 480.)
        .color(muted())
        .wrap_anywhere()
        .w_full()
}
fn body() -> El {
    col().w_full().gap(9.).grow(1.).shrink().min_h(0.)
}
fn scroll(key: &str) -> El {
    body().key(key.to_owned()).scroll(ScrollSpec::default())
}
fn list(s: &State) -> Option<&Changes> {
    let d = &s.git.drawer;
    match d.page {
        Page::Work => Some(&repository(s)?.work),
        Page::Staged => Some(&repository(s)?.staged),
        Page::Remote => Some(&d.remote.as_ref()?.1),
        Page::Turn => s.git.history.live.get(&d.id),
        Page::Session => s.git.history.sessions.get(&d.id),
        Page::Compare => Some(&d.comparison.as_ref()?.changes),
        _ => None,
    }
}

fn load(s: &mut State, index: Option<usize>, tx: &mut Tx) {
    let d = &s.git.drawer;
    let changes = list(s).unwrap();
    if !matches!(d.page, Page::Work | Page::Staged) {
        if let Some(i) = index {
            s.git
                .drawer
                .show(changes.files[i].clone(), changes.file_patch(i));
        } else {
            copy(tx, changes.patch.clone());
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
fn stage(s: &mut State, paths: Vec<String>) {
    write(s, move |location| {
        repo::stage(&location.current.path, &paths)?;
        Ok(Outcome::Done("已暂存更改".into()))
    });
}
fn file_row(s: &State, index: usize) -> El {
    let file = &list(s).unwrap().files[index];
    let title = file.title();
    let counts = if file.binary {
        "二进制".into()
    } else {
        format!("+{}  −{}", file.additions, file.deletions)
    };
    let color = match file.status {
        'A' => 0x7beba1ff,
        'D' => 0xff9991ff,
        'R' => 0xd2b9ffff,
        _ => 0x99caffff,
    };
    let line = row()
        .h(33.)
        .center_y()
        .gap(8.)
        .px(7.)
        .radius(8.)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .role("button")
        .label(title.clone())
        .hover_fill(Color::WHITE.alpha(0.13))
        .child(
            label(file.status.to_string(), 12., 660.)
                .w(14.)
                .color(Color::srgba(color)),
        )
        .child(
            label(&title, 13., 510.)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .truncate()
                .help(title),
        )
        .child(label(counts, 12., 520.).color(muted()))
        .on_press(move |s: &mut State, tx: &mut Tx| load(s, Some(index), tx));
    let mut entry = row().w_full().center_y().h(36.).child(line);
    if s.git.drawer.page == Page::Work {
        let paths = file.paths();
        entry = entry.child(
            icon_button(&ic::PLUS, "暂存文件")
                .on_press(move |s: &mut State| stage(s, paths.clone())),
        );
    }
    entry
}
fn commit(s: &State) -> El {
    let input = search(&s.git.drawer.commit, "git-subject", "提交说明")
        .on_edit(|s: &mut State| &mut s.git.drawer.commit);
    col().w_full().gap(5.).child(input).child(
        row()
            .justify_end()
            .gap(4.)
            .w_full()
            .child(button("生成提交说明").on_press(|s: &mut State| {
                s.git.drawer.commit = TextEdit::new(repository(s).unwrap().staged.subject())
            }))
            .child(button("提交暂存更改").on_press(|s: &mut State| {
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
            })),
    )
}
fn changes(s: &State) -> El {
    let d = &s.git.drawer;
    let mut panel = body();
    if matches!(d.page, Page::Turn | Page::Session) && s.chats[d.id].project != d.project {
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
    if d.page == Page::Session && s.chats[d.id].cursor.is_some() {
        panel = panel.child(
            button("加载更早的会话变更").on_press(|s: &mut State| s.load_turns(s.git.drawer.id)),
        );
    }
    let Some(changes) = list(s).filter(|c| !c.files.is_empty()) else {
        let message = match d.page {
            Page::Staged => "暂存区为空",
            Page::Work => "没有未暂存的更改",
            Page::Remote if s.git.remote.is_some() => "正在读取远端差异…",
            Page::Compare => "两个工作区内容相同",
            _ => "暂无文件变更",
        };
        return panel.child(note(message));
    };
    let mut bar = row()
        .w_full()
        .center_y()
        .child(stats(changes.total()))
        .child(el().grow(1.))
        .child(button("复制全部 Patch").on_press(|s: &mut State, tx: &mut Tx| load(s, None, tx)));
    if d.page == Page::Work {
        bar = bar.child(button("暂存全部").on_press(|s: &mut State| stage(s, vec![])));
    }
    let files = col().w_full().virtual_rows(
        changes.files.len(),
        36.,
        |s: &State, i| format!("git-file-{:?}-{}-{i}", s.git.drawer.page, s.git.epoch).into(),
        file_row,
    );
    panel = panel
        .child(bar)
        .child(scroll(&format!("git-list-{:?}", d.page)).child(files));
    if d.page == Page::Staged {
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
            s.error = Some(e.to_string());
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
        Err(e) => s.error = Some(format!("无法启动编辑器，{e}")),
    }
}
fn detail(s: &State) -> El {
    let d = &s.git.drawer;
    let detail = d.detail.as_ref().unwrap();
    let mut bar = row()
        .w_full()
        .gap(3.)
        .center_y()
        .child(
            icon_button(&ic::ARROW_LEFT, "返回文件列表")
                .on_press(|s: &mut State| s.git.drawer.detail = None),
        )
        .child(
            label(detail.file.title(), 13., 550.)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .truncate()
                .help(detail.file.title()),
        )
        .child(
            icon_button(&ic::COPY, "复制 Patch").on_press(|s: &mut State, tx: &mut Tx| {
                copy(tx, s.git.drawer.detail.as_ref().unwrap().patch.clone())
            }),
        )
        .child(icon_button(&ic::OPEN_FILE, "在外部编辑器打开").on_press(open_file));
    if d.page == Page::Work {
        let paths = detail.file.paths();
        bar = bar.child(
            icon_button(&ic::PLUS, "暂存文件")
                .on_press(move |s: &mut State| stage(s, paths.clone())),
        );
    }
    if matches!(d.page, Page::Work | Page::Staged) && detail.file.status != 'U' {
        bar = bar.child(
            icon_button(&ic::TRASH, "丢弃此文件更改")
                .on_press(|s: &mut State| s.git.drawer.detail.as_mut().unwrap().confirming = true),
        );
    }
    let mut panel = body().child(bar);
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
                    .child(button("取消").on_press(|s: &mut State| {
                        s.git.drawer.detail.as_mut().unwrap().confirming = false
                    }))
                    .child(button("确认丢弃").fill(Color::srgba(0xa24752bb)).on_press(
                        move |s: &mut State| {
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
                        },
                    )),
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
fn branches(s: &State) -> El {
    let repo = repository(s).unwrap();
    let mut panel = scroll("git-branches").child(note("切换本地分支"));
    for name in &repo.branches {
        let branch = name.clone();
        panel = panel.child(
            selected(name, name == &repo.location.current.branch).on_press(move |s: &mut State| {
                let branch = branch.clone();
                write(s, move |location| {
                    repo::switch(&location.current.path, &branch)?;
                    Ok(Outcome::Done(format!("已切换至 {branch}")))
                });
            }),
        );
    }
    panel
}
fn review(s: &State) -> El {
    let d = &s.git.drawer;
    let draft = &d.review;
    let mut row1 = row().gap(3.);
    for (kind, title) in [
        (Target::Uncommitted, "未提交更改"),
        (Target::Base, "基准分支"),
        (Target::Commit, "指定提交"),
        (Target::Custom, "自定义规则"),
    ] {
        row1 = row1.child(
            selected(title, draft.target == kind)
                .on_press(move |s: &mut State| s.git.drawer.review.target = kind),
        );
    }
    let mut form = scroll("git-review-form")
        .child(note(d.project.display().to_string()))
        .child(row1);
    form = match draft.target {
        Target::Uncommitted => form.child(note("审查本地已暂存和未暂存的更改。")),
        Target::Base => form.child(
            search(&draft.base, "review-base", "基准分支，如 main")
                .on_edit(|s: &mut State| &mut s.git.drawer.review.base),
        ),
        Target::Commit => form.child(
            search(&draft.commit, "review-sha", "提交 SHA")
                .on_edit(|s: &mut State| &mut s.git.drawer.review.commit),
        ),
        Target::Custom => form.child(
            crate::ui::editor(&draft.instructions, TextStyle::new(14., 480.).lh(20.))
                .key("review-instructions")
                .placeholder("说明需要审查的内容和规则", muted())
                .padding(9.)
                .h(108.)
                .w_full()
                .radius(9.)
                .fill(Color::BLACK.alpha(0.2))
                .color(Color::WHITE)
                .on_edit(|s: &mut State| &mut s.git.drawer.review.instructions),
        ),
    };
    if s.chats[d.id].project == d.project {
        form = form.child(
            row()
                .gap(4.)
                .child(
                    selected("当前会话", !draft.separate)
                        .on_press(|s: &mut State| s.git.drawer.review.separate = false),
                )
                .child(
                    selected("独立审查会话", draft.separate)
                        .on_press(|s: &mut State| s.git.drawer.review.separate = true),
                ),
        );
    } else {
        form = form.child(note("将为这个项目新建独立审查会话。"));
    }
    form.child(
        button(if s.git.reviews.contains_key(&d.id) {
            "正在启动…"
        } else {
            "开始审查"
        })
        .key("git-review-start")
        .fill(Color::WHITE.alpha(0.14))
        .on_press(review::start),
    )
}
fn compare(s: &mut State) {
    let location = repository(s).unwrap().location.clone();
    run(s, Kind::Read(s.git.epoch), move || {
        worktree::compare(location).map(Outcome::Compare)
    });
}
fn workspace(s: &State) -> El {
    let d = &s.git.drawer;
    let mut panel = scroll("git-workspace")
        .child(note(d.project.display().to_string()))
        .child(button("在当前工作区新建对话").key("git-new-here").on_press(
            |s: &mut State, tx: &mut Tx| {
                s.new_in(s.git.drawer.project.clone(), s.git.drawer.loose, tx)
            },
        ));
    let Some(repo) = repository(s) else {
        return panel;
    };
    if repo.location.linked() {
        panel = panel
            .child(note(format!(
                "主工作区 · {} · {}",
                repo.location.main.name(),
                repo.location.main.path.display()
            )))
            .child(
                row()
                    .gap(4.)
                    .child(button("对比主工作区").on_press(compare))
                    .child(
                        button("清理 Worktree")
                            .on_press(|s: &mut State| s.git.drawer.confirm = Some(Action::Remove)),
                    ),
            );
        if let Some(action) = d.confirm {
            panel = panel.child(confirm(s, action));
        }
    }
    panel = panel
        .child(label("新建独立 Git Worktree", 14., 600.))
        .child(
            search(
                &d.base,
                "git-base",
                &format!("基准分支 · 默认 {}", repo.location.current.name()),
            )
            .on_edit(|s: &mut State| &mut s.git.drawer.base),
        )
        .child(
            search(&d.branch, "git-branch", "新分支名 · 留空自动生成")
                .on_edit(|s: &mut State| &mut s.git.drawer.branch),
        )
        .child(
            button("创建 Worktree 并新建对话")
                .key("git-create")
                .on_press(|s: &mut State| {
                    let d = &s.git.drawer;
                    let base = d.base.text.trim().to_owned();
                    let branch = d.branch.text.trim().to_owned();
                    let project = d.project.clone();
                    let project_id = crate::sidebar::project_id(s, &project).or_else(|| {
                        s.chats
                            .get(d.id)
                            .filter(|c| c.project == project)
                            .and_then(|c| c.project_id.clone())
                    });
                    let location = repository(s).unwrap().location.clone();
                    run(s, Kind::Write(s.git.epoch), move || {
                        location.verify()?;
                        worktree::create(&location, &project, &base, &branch, project_id)
                    });
                }),
        );
    for path in &repo.linked {
        if path == &repo.location.current.path {
            continue;
        }
        let path = path.clone();
        panel = panel.child(
            button(format!("打开 · {}", path.display()))
                .on_press(move |s: &mut State, tx: &mut Tx| s.new_in(path.clone(), false, tx)),
        );
    }
    panel
}
fn confirm(s: &State, action: Action) -> El {
    let location = &repository(s).unwrap().location;
    let prompt = match action {
        Action::Remove => format!("确认清理 {}？分支将保留。", location.current.path.display()),
        Action::Apply => format!(
            "应用 {} 自分叉以来的更改和未提交文件到 {}？",
            location.current.name(),
            location.main.name()
        ),
        Action::Merge => format!(
            "将 {} 的提交合并进 {}？",
            location.current.name(),
            location.main.name()
        ),
        Action::Pick => format!(
            "将 {} 拣选到 {}？",
            s.git.drawer.sha.text,
            location.main.name()
        ),
    };
    col().gap(4.).w_full().child(note(prompt)).child(
        row()
            .gap(4.)
            .child(button("取消").on_press(|s: &mut State| s.git.drawer.confirm = None))
            .child(
                button(format!("确认{}", action.name())).on_press(move |s: &mut State| {
                    let location = &repository(s).unwrap().location;
                    if action != Action::Remove && super::busy(s, &location.main.path) {
                        s.toast("主工作区有运行中的任务");
                        return;
                    }
                    let d = &s.git.drawer;
                    let sha = d.sha.text.trim().to_owned();
                    let mut expected = String::new();
                    if action != Action::Remove {
                        let comparison = d.comparison.as_ref().unwrap();
                        if &comparison.location != location {
                            s.toast("分支已变化，请重新对比");
                            return;
                        }
                        if action == Action::Apply {
                            expected = comparison.contribution.clone();
                        }
                    }
                    write(s, move |location| {
                        worktree::execute(&location, action, &expected, &sha)
                    });
                }),
            ),
    )
}
fn transfer(s: &State) -> El {
    let d = &s.git.drawer;
    let comparison = d.comparison.as_ref().unwrap();
    if let Some(action) = d.confirm {
        return confirm(s, action);
    }
    let mut bar = row().gap(3.);
    for action in [Action::Apply, Action::Merge, Action::Pick] {
        bar = bar.child(
            button(action.name())
                .on_press(move |s: &mut State| s.git.drawer.confirm = Some(action)),
        );
    }
    let mut panel = col()
        .gap(4.)
        .w_full()
        .child(note(format!(
            "{} → {} · {} 个独有提交",
            comparison.location.current.name(),
            comparison.location.main.name(),
            comparison.commits.len()
        )))
        .child(bar);
    if let Some((sha, title)) = comparison.commits.first() {
        let sha = sha.clone();
        panel = panel.child(
            button(format!("选用最近提交 · {} · {title}", &sha[..8]))
                .on_press(move |s: &mut State| s.git.drawer.sha = TextEdit::new(sha.clone())),
        );
    }
    panel.child(
        search(&d.sha, "git-pick", "拣选提交 SHA").on_edit(|s: &mut State| &mut s.git.drawer.sha),
    )
}
pub fn view(s: &State) -> El {
    let d = &s.git.drawer;
    let repo = repository(s);
    let branch = repo.map(|r| r.location.current.name()).unwrap_or("分支");
    let top = row()
        .w_full()
        .center_y()
        .gap(5.)
        .child(label("Git", 16., 640.))
        .child(
            button(branch)
                .shrink()
                .max_w(220.)
                .help(branch.to_owned())
                .on_press(|s: &mut State| page(s, Page::Branches)),
        )
        .child(el().grow(1.))
        .child(
            icon_button(&ic::REFRESH, "刷新变更").on_press(|s: &mut State| {
                s.git.refresh = true;
                let target = s.git.drawer.page;
                if target == Page::Compare && repository(s).is_some() {
                    compare(s);
                } else {
                    page(s, target);
                }
            }),
        )
        .child(icon_button(&ic::CLOSE, "关闭 Git 面板").on_press(|s: &mut State| s.menu = None));
    let mut panel = ui::floating_panel()
        .pin(None, Some(ui::TITLEBAR_HEIGHT + 6.), Some(7.), Some(7.))
        .w(484.)
        .padding(13.)
        .gap(8.)
        .hit()
        .fill(Color::srgba(0x242426ed))
        .child(top)
        .child(tabs(
            s,
            &[
                (Page::Work, "未暂存"),
                (Page::Staged, "暂存区"),
                (Page::Turn, "本轮"),
                (Page::Session, "会话"),
                (Page::Remote, "远端"),
            ],
        ))
        .child(tabs(
            s,
            &[
                (Page::Branches, "分支"),
                (Page::Review, "代码审查"),
                (Page::Workspace, "工作区与 Worktree"),
            ],
        ));
    if let Some(recovery) = checkpoint::recovery(s) {
        panel = panel.child(recovery);
    }
    if s.git.job.is_some() {
        panel = panel.child(note("Git 正在处理…"));
    }
    if let Some(error) = d.error.as_ref().or_else(|| {
        s.git
            .scan_error
            .as_ref()
            .filter(|_| s.git.scanned.as_ref() == Some(&d.project))
    }) {
        panel = panel.child(
            col()
                .key("git-error")
                .max_h(86.)
                .w_full()
                .scroll(ScrollSpec::default())
                .child(note(error).selectable(true).color(Color::srgba(0xffaaa2ff))),
        );
    }
    let content = match d.page {
        Page::Review => review(s),
        Page::Workspace => workspace(s),
        Page::Work | Page::Staged | Page::Compare | Page::Branches if repo.is_none() => {
            note("请选择可用的 Git 仓库")
        }
        Page::Branches => branches(s),
        _ if d.detail.is_some() => detail(s),
        _ => changes(s),
    };
    panel.child(content)
}
