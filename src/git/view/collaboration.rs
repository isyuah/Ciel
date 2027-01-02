use super::*;
use crate::git::{
    operations::{self, Branch, StashAction, Sync},
    repo::Repo,
};

pub(super) fn sync_bar(s: &State, repo: &Repo) -> El {
    let refs = &repo.refs;
    let tracking = refs.upstream.as_ref();
    let mut bar = row()
        .key("git-sync")
        .w_full()
        .center_y()
        .gap(4.)
        .flex_wrap();
    if let Some(up) = tracking {
        bar = bar.child(
            ui::badge(format!("↑ {}  ↓ {}", up.ahead, up.behind), ui::Tone::Accent).help(format!(
                "相对 {} 领先 {}，落后 {}",
                up.name, up.ahead, up.behind
            )),
        );
    } else {
        bar = bar.child(ui::badge("未跟踪", ui::Tone::Neutral));
    }
    bar = bar.child(el().grow(1.));
    for action in [Sync::Fetch, Sync::Pull, Sync::Push] {
        let enabled = match action {
            Sync::Fetch => true,
            Sync::Pull => tracking.is_some(),
            Sync::Push => tracking.is_some() || refs.push_remote.is_some(),
        };
        let hint = match action {
            Sync::Fetch => "获取全部远端更新".into(),
            Sync::Pull => "快进拉取上游分支".into(),
            Sync::Push => {
                if let Some(up) = tracking {
                    format!("推送至 {}", up.name)
                } else if let Some(remote) = &refs.push_remote {
                    format!(
                        "发布到 {remote}/{} 并设置上游",
                        repo.location.current.branch
                    )
                } else {
                    "请先设置上游分支".into()
                }
            }
        };
        bar = bar.child(
            ui::secondary(action.title())
                .key(format!("git-{}", action.title()))
                .help(hint)
                .px(7.)
                .h(26.)
                .disabled(!enabled || s.git.job.is_some())
                .on_press(move |s: &mut State| {
                    let refs = &repository(s).unwrap().refs;
                    let upstream = refs.upstream.clone();
                    let remote = refs.push_remote.clone();
                    write(s, move |location| {
                        action.run(&location.current, upstream.as_ref(), remote.as_deref())?;
                        Ok(Outcome::Done(format!("{} 已完成", action.title())))
                    });
                }),
        );
    }
    bar
}
fn start(s: &mut State, action: Branch, tx: &mut Tx) {
    let d = &mut s.git.drawer;
    d.branch_name = match &action {
        Branch::Rename(name) => TextEdit::new(name.clone()),
        _ => TextEdit::default(),
    };
    if !matches!(action, Branch::Delete(_)) {
        tx.focus("git-branch-name", true);
    }
    d.branch_action = Some(action);
    tx.scroll_to_y("git-branches", 0.);
}
fn submit(s: &mut State) {
    let action = s.git.drawer.branch_action.clone().unwrap();
    let name = s.git.drawer.branch_name.text.trim().to_owned();
    write(s, move |location| {
        action.run(&location.current.path, &name)?;
        Ok(Outcome::Done("分支已更新".into()))
    });
}
pub(super) fn branch_form(s: &State) -> El {
    let d = &s.git.drawer;
    let Some(action) = &d.branch_action else {
        return ui::secondary("新建分支")
            .key("git-new-branch")
            .h(28.)
            .on_press(|s: &mut State, tx: &mut Tx| start(s, Branch::Create, tx));
    };
    let mut form = col().w_full().gap(6.);
    let button = if let Branch::Delete(name) = action {
        form = form.child(note(format!("删除已合并的本地分支 {name}？")));
        ui::danger("确认删除")
    } else {
        form = form.child(
            search(&d.branch_name, "git-branch-name", "本地分支名")
                .on_edit(|s: &mut State| &mut s.git.drawer.branch_name)
                .on_submit(|s: &mut State, _: &mut Tx| submit(s)),
        );
        ui::primary(if matches!(action, Branch::Create) {
            "创建并切换"
        } else {
            "确认重命名"
        })
    };
    form.child(
        row()
            .gap(5.)
            .child(
                button
                    .key("git-branch-submit")
                    .disabled(s.git.job.is_some())
                    .on_press(submit),
            )
            .child(ui::ghost("取消").on_press(|s: &mut State| s.git.drawer.branch_action = None)),
    )
}
pub(super) fn branch_row(s: &State, name: &str, pos: usize, current: bool, switch: El) -> El {
    let old = name.to_owned();
    let branch = old.clone();
    let mut line = row()
        .key(format!("local-branch-{pos}"))
        .w_full()
        .center_y()
        .gap(4.)
        .child(switch)
        .child(
            icon_button(&ic::PENCIL_LINE, "重命名分支")
                .key(format!("git-rename-{pos}"))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    start(s, Branch::Rename(old.clone()), tx)
                }),
        );
    if !current {
        line = line.child(
            ui::ghost("删除")
                .key(format!("git-delete-{pos}"))
                .px(6.)
                .h(26.)
                .disabled(s.git.job.is_some())
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    start(s, Branch::Delete(branch.clone()), tx)
                }),
        );
    }
    line
}
pub(super) fn remotes(s: &State) -> El {
    let refs = &repository(s).unwrap().refs;
    let mut panel = card("远端分支").key("git-remote-branches");
    if refs.remote.is_empty() {
        return panel.child(note("暂无远端分支"));
    }
    for (i, name) in refs
        .remote
        .iter()
        .enumerate()
        .filter(|(_, name)| s.git.drawer.branch_filter.matches(&[name.as_str()]))
    {
        let remote = name.clone();
        panel = panel.child(
            row()
                .key(format!("remote-{i}"))
                .w_full()
                .center_y()
                .gap(5.)
                .child(
                    label(name, 13., 520.)
                        .shrink()
                        .grow(1.)
                        .min_w(0.)
                        .truncate()
                        .help(name.clone()),
                )
                .child(
                    ui::secondary("检出")
                        .h(26.)
                        .key(format!("track-{i}"))
                        .disabled(s.git.job.is_some())
                        .on_press(move |s: &mut State| {
                            let action = Branch::Track(remote.clone());
                            write(s, move |location| {
                                action.run(&location.current.path, "")?;
                                Ok(Outcome::Done("已检出远端分支".into()))
                            });
                        }),
                ),
        );
    }
    panel
}
pub(super) fn base_branches(s: &State) -> El {
    let mut panel = col().key("review-base").w_full().gap(4.);
    let Some(repo) = repository(s) else {
        return panel.child(note("暂无可选分支"));
    };
    let refs = &repo.refs;
    let count = refs.local.len() + refs.remote.len();
    if count == 0 {
        return panel.child(note("暂无可选分支"));
    }
    let selected = &s.git.drawer.review.base;
    if !selected.is_empty() {
        panel = panel.child(ui::kv_text("基准分支", selected));
    }
    let rows = col().w_full().virtual_rows(
        count,
        32.,
        |_: &State, i| format!("review-branch-{i}").into(),
        |s: &State, i| {
            let refs = &repository(s).unwrap().refs;
            let branch = if i < refs.local.len() {
                &refs.local[i]
            } else {
                &refs.remote[i - refs.local.len()]
            };
            let name = branch.clone();
            ui::option_card(*branch == s.git.drawer.review.base)
                .h(30.)
                .w_full()
                .center_y()
                .gap(5.)
                .child(icon(&ic::BRANCH, 14.).color(subdued()))
                .child(
                    label(branch, 12., 520.)
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .truncate()
                        .help(name.clone()),
                )
                .on_press(move |s: &mut State| s.git.drawer.review.base = name.clone())
        },
    );
    panel.child(
        col()
            .key("review-base-list")
            .w_full()
            .h((count.min(5) * 32) as f32)
            .scroll(ScrollSpec::default())
            .child(rows),
    )
}
fn stash_action(s: &mut State, i: usize, action: StashAction) {
    let stash = s.git.drawer.log.as_ref().unwrap().stashes[i].clone();
    write(s, move |location| {
        action.run(&location.current.path, &stash)?;
        Ok(Outcome::Done("Stash 操作完成".into()))
    });
}
fn stashes(s: &State, log: &operations::Log) -> El {
    let d = &s.git.drawer;
    let repo = repository(s).unwrap();
    let mut panel = card("Stash").child(
        row()
            .w_full()
            .gap(5.)
            .center_y()
            .child(
                search(&d.stash_name, "git-stash-name", "保存说明（可选）")
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .on_edit(|s: &mut State| &mut s.git.drawer.stash_name),
            )
            .child(
                ui::secondary("保存更改")
                    .key("git-stash")
                    .help("包含暂存区和未跟踪文件")
                    .disabled(
                        s.git.job.is_some()
                            || (repo.work.files.is_empty() && repo.staged.files.is_empty()),
                    )
                    .on_press(|s: &mut State| {
                        let message = s.git.drawer.stash_name.text.trim().to_owned();
                        write(s, move |location| {
                            operations::stash(&location.current.path, &message)?;
                            Ok(Outcome::Done("已保存到 Stash".into()))
                        });
                    }),
            ),
    );
    for (i, item) in log.stashes.iter().enumerate() {
        let id = item.id.clone();
        let mut actions = row().w_full().center_y().gap(6.);
        if d.drop_stash.as_ref() == Some(&id) {
            actions = actions
                .child(
                    ui::danger("确认删除")
                        .on_press(move |s: &mut State| stash_action(s, i, StashAction::Drop)),
                )
                .child(ui::ghost("取消").on_press(|s: &mut State| s.git.drawer.drop_stash = None));
        } else {
            actions = actions
                .child(ui::badge(&item.key, ui::Tone::Neutral))
                .child(
                    ui::ghost("应用")
                        .h(26.)
                        .on_press(move |s: &mut State| stash_action(s, i, StashAction::Apply)),
                )
                .child(
                    ui::ghost("弹出")
                        .h(26.)
                        .on_press(move |s: &mut State| stash_action(s, i, StashAction::Pop)),
                )
                .child(
                    ui::ghost("删除")
                        .h(26.)
                        .on_press(move |s: &mut State| s.git.drawer.drop_stash = Some(id.clone())),
                );
        }
        panel = panel.child(
            col()
                .w_full()
                .gap(3.)
                .key(format!("stash-{i}"))
                .child(label(&item.title, 12., 520.).wrap_anywhere())
                .child(actions),
        );
    }
    panel
}
fn amend(s: &State, id: &str, message: &TextEdit) -> El {
    ui::inline_panel()
        .key("amend-form")
        .padding(8.)
        .gap(6.)
        .w_full()
        .child(note(format!("替换提交 {}，包含当前暂存的更改", &id[..8])))
        .child(
            ui::editor(message, TextStyle::new(13., 480.).lh(20.))
                .key("git-amend-message")
                .w_full()
                .h(86.)
                .wrap_anywhere()
                .on_edit(|s: &mut State| &mut s.git.drawer.amend.as_mut().unwrap().1),
        )
        .child(
            row()
                .gap(6.)
                .child(
                    ui::primary("确认 Amend")
                        .key("git-amend-confirm")
                        .disabled(s.git.job.is_some())
                        .on_press(|s: &mut State| {
                            let (id, message) = s.git.drawer.amend.as_ref().unwrap();
                            let repo = repository(s).unwrap();
                            if id != &repo.location.current.head {
                                s.toast("当前提交已变化，请重新选择");
                                return;
                            }
                            let expected = repo.staged.clone();
                            let message = message.text.trim().to_owned();
                            write(s, move |location| {
                                repo::commit(&location.current.path, &message, &expected, true)?;
                                Ok(Outcome::Done("已修改最近提交".into()))
                            });
                        }),
                )
                .child(ui::ghost("取消").on_press(|s: &mut State| s.git.drawer.amend = None)),
        )
}
pub(super) fn history(s: &State) -> El {
    let d = &s.git.drawer;
    let Some(log) = &d.log else {
        return if d.error.is_none() {
            note("正在读取历史…")
        } else {
            el()
        };
    };
    let mut panel = scroll("git-log-scroll")
        .child(stashes(s, log))
        .child(heading("提交历史"));
    if let Some((id, message)) = &d.amend {
        panel = panel.child(amend(s, id, message));
    }
    if log.entries.is_empty() {
        panel = panel.child(note("暂无提交"));
    }
    for (i, c) in log.entries.iter().enumerate() {
        let id = c.id.clone();
        let mut top = row()
            .w_full()
            .center_y()
            .gap(5.)
            .child(ui::badge(&c.id[..8], ui::Tone::Accent))
            .child(
                label(&c.author, 12., 500.)
                    .grow(1.)
                    .min_w(0.)
                    .shrink()
                    .truncate(),
            )
            .child(label(&c.date, 12., 460.).color(subdued()))
            .child(
                icon_button(&ic::COPY, "复制提交 SHA")
                    .on_press(move |_: &mut State, tx: &mut Tx| tx.copy(id.clone())),
            );
        if i == 0 && log.start == 0 && d.amend.is_none() {
            top = top.child(
                ui::secondary("Amend")
                    .key("git-amend")
                    .h(26.)
                    .px(6.)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        let d = &mut s.git.drawer;
                        let commit = &d.log.as_ref().unwrap().entries[0];
                        d.amend = Some((
                            commit.id.clone(),
                            TextEdit::new(
                                format!("{}\n\n{}", commit.subject, commit.body).trim_end(),
                            ),
                        ));
                        tx.focus("git-amend-message", false);
                    }),
            );
        }
        let mut entry = ui::inline_panel()
            .w_full()
            .padding(9.)
            .gap(5.)
            .key(format!("commit-{}", c.id))
            .child(top)
            .child(
                label(&c.subject, 13., 550.)
                    .wrap_anywhere()
                    .selectable(true),
            );
        if !c.body.is_empty() {
            entry = entry.child(note(c.body.trim_end()).selectable(true));
        }
        panel = panel.child(entry);
    }
    let mut pages = row().w_full().justify_end().gap(6.);
    for (title, offset, disabled) in [
        (
            "上一页",
            log.start.saturating_sub(operations::PAGE),
            log.start == 0,
        ),
        ("下一页", log.start + operations::PAGE, !log.more),
    ] {
        pages = pages.child(
            ui::secondary(title)
                .disabled(disabled || s.git.job.is_some())
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    page(s, Page::Log);
                    s.git.drawer.log_offset = offset;
                    tx.request_poll();
                    tx.scroll_to_y("git-log-scroll", 0.);
                }),
        );
    }
    panel.child(pages)
}
