mod collaboration;
mod files;

use super::{
    BRANCH_FILTER_KEY, Changes, Kind, Outcome, Page, checkpoint, page, repo, repository,
    review::{self, Target},
    run,
    worktree::{self, Action},
    write,
};
use crate::{
    State, type_filter,
    ui::{self, label},
};
use rune::{Color, El, Icon, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, icon, row};
use rune_theme_opencode::icons as ic;
use std::path::Path;

fn subdued() -> Color {
    crate::ui::faint()
}
fn added() -> Color {
    ui::Tone::Success.ink()
}
fn removed() -> Color {
    ui::Tone::Danger.ink()
}
fn delta(plus: usize, minus: usize) -> El {
    row()
        .center_y()
        .gap(6.)
        .child(label(format!("+{plus}"), 12., 610.).color(added()))
        .child(label(format!("−{minus}"), 12., 610.).color(removed()))
}
fn stats((plus, minus, count): (usize, usize, usize)) -> El {
    delta(plus, minus).child(label(format!("{count} 个文件"), 12., 500.).color(subdued()))
}
fn icon_button(symbol: &'static Icon, title: &'static str) -> El {
    ui::icon_button(symbol, title)
        .size(28., 28.)
        .radius(8.)
        .fill(crate::ui::tint(0.065))
        .border(1., crate::ui::tint(0.08))
}
fn heading(title: &str) -> El {
    label(title, 13., 640.)
}
fn card(title: &str) -> El {
    ui::section_card()
        .padding(12.)
        .gap(10.)
        .child(heading(title))
}
fn search(input: &TextEdit, key: &str, prompt: &str) -> El {
    ui::search(input, key, prompt).placeholder(prompt.to_owned(), subdued())
}
fn project_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
pub fn header(s: &State, width: f32) -> El {
    let mut badge = ui::chip_button(super::visible(s))
        .key("git-changes")
        .label("查看 Git 变更")
        .help("变更、代码审查与工作区")
        .gap(4.);
    let worktree = super::is_worktree(s, s.sessions.active);
    if worktree && width >= 650. {
        badge = badge.child(ui::badge("Worktree", ui::Tone::Accent));
    }
    let counts = s
        .git
        .repo
        .as_ref()
        .filter(|_| s.git.scanned.as_ref() == Some(&s.current().workspace.project))
        .map(|r| r.total)
        .or_else(|| {
            s.git
                .history
                .live
                .get(&s.sessions.active)
                .map(Changes::total)
        });
    if let Some((added, removed, files)) = counts {
        let scope = if worktree { "Worktree" } else { "Git" };
        badge = badge.help(format!(
            "{scope} 变更（{files} 个文件，新增 {added} 行，删除 {removed} 行）"
        ));
        if width < 500. {
            badge = badge
                .child(icon(&ic::OUTLINE_LIST_CHANGELOG, 16.).color(subdued()))
                .child(label(files.to_string(), 12., 540.));
        } else if width < 650. {
            badge = badge.child(delta(added, removed));
        } else {
            badge = badge.child(stats((added, removed, files)));
        }
    } else {
        badge = badge.child(icon(&ic::OUTLINE_LIST_CHANGELOG, 16.).color(subdued()));
    }
    badge.on_press(|s: &mut State, tx: &mut Tx| {
        s.open_git(s.sessions.active);
        tx.request_poll();
    })
}
pub(super) fn copy(tx: &mut Tx, patch: String) {
    tx.copy_then(patch, |s: &mut State, result, _| match result {
        Ok(_) => s.toast("已复制补丁"),
        Err(e) => s.notices.report(e.to_string()),
    });
}
fn note(text: impl Into<String>) -> El {
    label(text, 13., 480.)
        .color(subdued())
        .wrap_anywhere()
        .w_full()
}
fn body() -> El {
    col().w_full().gap(9.).grow(1.).shrink().min_h(0.)
}
fn scroll(key: &str) -> El {
    body().key(key.to_owned()).scroll(ScrollSpec::default())
}

fn is_not_git_repo(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.contains("not a git repository")
}

pub(super) fn parse_git_error(raw: &str) -> (String, Option<&str>) {
    let lower = raw.to_ascii_lowercase();
    let summary = if raw.starts_with("gitDiffToRemote：") {
        Some("读取远端差异失败")
    } else if raw.starts_with("review/start：")
        || raw.starts_with("thread/start：")
        || raw.starts_with("thread/resume：")
    {
        Some("启动代码审查失败")
    } else if lower.contains("not a git repository") {
        Some("当前目录不是 Git 仓库")
    } else if lower.contains("无法启动 git") || lower.contains("program not found") {
        Some("未检测到 Git，请确认已安装并加入 PATH")
    } else if lower.contains("nothing to commit") {
        Some("暂存区没有可提交的更改")
    } else if lower.contains("conflict")
        || lower.contains("could not apply")
        || raw.contains("补丁冲突")
    {
        Some("存在合并或补丁冲突，请先解决冲突后再重试")
    } else if lower.contains("your local changes")
        || lower.contains("would be overwritten")
        || raw.contains("还有本地文件变更")
    {
        Some("工作区有未提交的本地更改，请先处理后再操作")
    } else if lower.contains("authentication failed")
        || lower.contains("permission denied")
        || lower.contains("could not read username")
    {
        Some("Git 身份认证失败，请检查凭据或 SSH 配置")
    } else if lower.contains("index.lock") {
        Some("仓库索引已锁定，请等待其他 Git 操作完成后重试")
    } else if lower.contains("already exists") {
        Some("目标分支或 Worktree 名称已存在")
    } else if lower.contains("not a valid object name")
        || lower.contains("unknown revision")
        || lower.contains("invalid reference")
        || lower.contains("did not match any")
    {
        Some("找不到指定的分支、引用或提交")
    } else if lower.contains("unable to access") || lower.contains("could not resolve host") {
        Some("无法连接远端仓库，请检查网络或代理设置")
    } else if lower.contains("dubious ownership") {
        Some("Git 安全目录校验未通过，请将该目录添加到 safe.directory")
    } else if lower.contains("please tell me who you are")
        || lower.contains("author identity unknown")
    {
        Some("尚未配置 Git 提交者身份（user.name / user.email）")
    } else {
        None
    };
    if let Some(summary) = summary {
        return (summary.to_owned(), (raw != summary).then_some(raw));
    }
    if raw.starts_with("Git 退出")
        || lower.contains("fatal:")
        || lower.contains("error:")
        || raw.contains('\n')
    {
        return ("Git 操作未能完成，可展开查看原始输出".to_owned(), Some(raw));
    }
    (raw.to_owned(), None)
}

fn error_banner(s: &State, error: &str, dismissible: bool) -> El {
    let (summary, detail) = parse_git_error(error);
    let expanded = s.git.drawer.error_expanded;
    let mut header = row()
        .w_full()
        .center_y()
        .gap(6.)
        .child(icon(&ic::WARNING, 14.).color(ui::Tone::Danger.ink()))
        .child(
            label(summary, 12.5, 540.)
                .color(ui::Tone::Danger.ink())
                .grow(1.)
                .shrink()
                .min_w(0.)
                .wrap_anywhere(),
        );
    if detail.is_some() {
        header = header.child(
            ui::ghost(if expanded {
                "收起详情"
            } else {
                "原始输出"
            })
            .key("git-error-toggle")
            .h(24.)
            .px(7.)
            .on_press(|s: &mut State| {
                s.git.drawer.error_expanded = !s.git.drawer.error_expanded;
            }),
        );
    }
    if dismissible {
        header = header.child(
            ui::icon_button(&ic::CLOSE, "关闭提示")
                .key("git-error-dismiss")
                .size(22., 22.)
                .on_press(|s: &mut State| {
                    s.git.drawer.error = None;
                    s.git.drawer.error_expanded = false;
                }),
        );
    }
    let mut box_el = ui::inset(col().w_full().padding(9.).gap(7.))
        .key("git-error")
        .border(1., ui::Tone::Danger.colors().1)
        .child(header);
    if expanded && let Some(raw) = detail {
        box_el = box_el.child(
            ui::inset(
                col()
                    .w_full()
                    .max_h(104.)
                    .padding(7.)
                    .scroll(ScrollSpec::default())
                    .child(
                        label(raw, 11.5, 450.)
                            .font(TextStyle::new(11.5, 450.).mono().lh(17.))
                            .color(subdued())
                            .wrap_anywhere()
                            .selectable(true),
                    ),
            )
            .key("git-error-raw"),
        );
    }
    box_el
}

fn non_git_empty_state(s: &State) -> El {
    let project = &s.git.drawer.project;
    let empty_text = if project.as_os_str().is_empty() {
        "当前尚未选择项目目录。打开包含 .git 的本地项目后，即可在此查看文件差异、管理暂存区、切换分支和创建 Worktree。"
    } else {
        "当前目录未初始化 Git 仓库。打开包含 .git 的项目目录，或先在终端执行 git init 后刷新。"
    };
    let mut card_el = ui::section_card()
        .key("git-non-repo")
        .items_center()
        .padding(18.)
        .gap(8.)
        .child(icon(&ic::BRANCH, 26.).color(subdued()))
        .child(label("当前目录不是 Git 仓库", 14., 600.))
        .child(
            label(empty_text, 12.5, 460.)
                .color(subdued())
                .wrap_anywhere()
                .w_full(),
        );
    if !project.as_os_str().is_empty() {
        card_el = card_el.child(
            ui::inset(row().w_full().px(9.).py(6.)).child(
                label(project.display().to_string(), 11.5, 450.)
                    .font(TextStyle::new(11.5, 450.).mono())
                    .color(subdued())
                    .truncate()
                    .selectable(true)
                    .w_full(),
            ),
        );
    }
    col().w_full().grow(1.).justify_center().child(card_el)
}

fn navigation(s: &State, width: f32) -> El {
    let current = s.git.drawer.page;
    let active = match current {
        Page::Review => 1,
        Page::Workspace | Page::Compare => 2,
        Page::Log => 3,
        Page::Branches => 4,
        _ => 0,
    };
    let main = ui::segments(
        "git-nav",
        &["变更", "审查", "工作区", "历史"],
        active,
        width,
    )
    .as_tabs()
    .segment_key(0, "git-Changes")
    .segment_key(1, "git-Review")
    .segment_key(2, "git-Workspace")
    .segment_key(3, "git-Log")
    .on_pick(|s: &mut State, index, tx| {
        page(
            s,
            [Page::Work, Page::Review, Page::Workspace, Page::Log][index],
        );
        tx.request_poll();
    });
    let mut nav = col()
        .key("git-navigation")
        .w_full()
        .gap(10.)
        .child(ui::segmented(main));
    if active == 0 {
        let mut filters = row().w_full().flex_wrap().gap(5.).center_y();
        for (tab, name) in [
            (Page::Work, "未暂存"),
            (Page::Staged, "暂存区"),
            (Page::Turn, "本轮"),
            (Page::Session, "会话"),
            (Page::Remote, "远端"),
        ] {
            let selected = tab == current;
            let ink = if selected {
                crate::ui::ink()
            } else {
                subdued()
            };
            let mut filter = ui::chip_button(selected)
                .h(27.)
                .px(9.)
                .label(name)
                .key(format!("git-{tab:?}"))
                .child(label(name, 12.5, 560.).color(ink))
                .on_press(move |s: &mut State| page(s, tab));
            if let Some(changes) = files::list(s, tab).filter(|c| !c.files.is_empty()) {
                let count = changes.files.len();
                filter = filter.child(
                    ui::badge(
                        count.to_string(),
                        if selected {
                            ui::Tone::Accent
                        } else {
                            ui::Tone::Neutral
                        },
                    )
                    .h(18.)
                    .px(5.),
                );
            }
            filters = filters.child(filter);
        }
        nav = nav
            .child(filters.key("git-filters"))
            .child(ui::divider().key("git-divider"));
    }
    nav
}

fn filtered_branches(s: &State) -> Vec<String> {
    let Some(repo) = repository(s) else {
        return Vec::new();
    };
    let filter = &s.git.drawer.branch_filter;
    repo.refs
        .local
        .iter()
        .filter(|name| filter.matches(&[name.as_str()]))
        .cloned()
        .collect()
}

fn branch_filter_clear(s: &mut State, tx: &mut Tx) {
    s.git.drawer.branch_filter.reset();
    tx.focus(BRANCH_FILTER_KEY, false);
}

fn branch_filter_changed(s: &mut State, tx: &mut Tx) {
    s.git.drawer.branch_filter.cursor = 0;
    tx.scroll_to_y("git-branches", 0.);
}

fn branch_filter_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    let matches = filtered_branches(s);
    match s.git.drawer.branch_filter.handle_key(key, matches.len()) {
        type_filter::FilterAction::Move(idx) => {
            tx.scroll_key_to(format!("git-branch-{idx}"), 0.5);
        }
        type_filter::FilterAction::Pick(idx) => {
            let branch = matches[idx].clone();
            let is_current = repository(s).is_some_and(|r| r.location.current.branch == branch);
            if !is_current {
                write(s, move |location| {
                    repo::switch(&location.current.path, &branch)?;
                    Ok(Outcome::Done(format!("已切换至 {branch}")))
                });
            }
        }
        type_filter::FilterAction::Unhandled => return false,
    }
    true
}

fn branches(s: &State) -> El {
    let repo = repository(s).unwrap();
    let filter = &s.git.drawer.branch_filter;
    let active = filter.active();
    let matches = filtered_branches(s);
    let highlighted = filter.highlighted(matches.len());
    let mut panel = card("本地分支").child(collaboration::branch_form(s));
    if repo.refs.local.is_empty() {
        panel = panel.child(note("首次提交后可切换分支。"));
    } else if matches.is_empty() && active {
        panel = panel.child(type_filter::empty("没有匹配的本地分支"));
    } else {
        for (pos, name) in matches.iter().enumerate() {
            let branch = name.clone();
            let selected = name == &repo.location.current.branch;
            let ink = if selected {
                crate::ui::ink()
            } else {
                subdued()
            };
            let mut entry = ui::option_card(selected)
                .key(format!("git-branch-{pos}"))
                .role("button")
                .label(name.clone())
                .focusable(true)
                .child(icon(&ic::BRANCH, 15.).color(ink))
                .child(
                    label(name, 13., 540.)
                        .color(ink)
                        .grow(1.)
                        .shrink()
                        .truncate(),
                );
            if highlighted == Some(pos) && !selected {
                entry = entry.fill(ui::accent().alpha(0.16));
            }
            if selected {
                entry = entry.child(ui::badge("当前", ui::Tone::Accent));
            }
            let switch = entry
                .grow(1.)
                .shrink()
                .min_w(0.)
                .disabled(selected)
                .on_press(move |s: &mut State| {
                    let branch = branch.clone();
                    write(s, move |location| {
                        repo::switch(&location.current.path, &branch)?;
                        Ok(Outcome::Done(format!("已切换至 {branch}")))
                    });
                });
            panel = panel.child(collaboration::branch_row(s, name, pos, selected, switch));
        }
    }
    let bar = type_filter::bar(
        filter,
        BRANCH_FILTER_KEY,
        "筛选本地分支",
        matches.len(),
        repo.refs.local.len(),
        |s| &mut s.git.drawer.branch_filter.query,
        branch_filter_changed,
        branch_filter_key,
        branch_filter_clear,
    );
    col()
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .gap(8.)
        .child(bar)
        .child(
            scroll("git-branches")
                .child(panel)
                .child(collaboration::remotes(s)),
        )
}

fn review(s: &State, width: f32) -> El {
    let d = &s.git.drawer;
    let draft = &d.review;
    let targets = [
        Target::Uncommitted,
        Target::Base,
        Target::Commit,
        Target::Custom,
    ];
    let active = targets.iter().position(|t| *t == draft.target).unwrap();
    let mut form = card("审查目标")
        .child(note(d.project.display().to_string()))
        .child(ui::segmented(
            ui::segments(
                "git-review-target",
                &["未提交更改", "基准分支", "指定提交", "自定义规则"],
                active,
                width - 24.,
            )
            .on_pick(move |s: &mut State, i, _| s.git.drawer.review.target = targets[i]),
        ));
    form = match draft.target {
        Target::Uncommitted => {
            form.child(note("审查本地已暂存和未暂存的更改。").key("review-uncommitted"))
        }
        Target::Base => form.child(collaboration::base_branches(s)),
        Target::Commit => form.child(
            search(&draft.commit, "review-sha", "提交 SHA")
                .on_edit(|s: &mut State| &mut s.git.drawer.review.commit),
        ),
        Target::Custom => form.child(
            ui::inset(
                crate::ui::editor(&draft.instructions, TextStyle::new(14., 480.).lh(20.))
                    .key("review-instructions")
                    .placeholder("说明需要审查的内容和规则", subdued())
                    .padding(9.)
                    .h(108.)
                    .w_full()
                    .color(crate::ui::ink())
                    .on_edit(|s: &mut State| &mut s.git.drawer.review.instructions),
            )
            .radius(9.),
        ),
    };
    form = form.child(ui::divider()).child(heading("审查会话"));
    if s.sessions[d.id].workspace.project == d.project {
        form = form.child(ui::segmented(
            ui::segments(
                "git-review-mode",
                &["当前会话", "独立审查会话"],
                usize::from(draft.separate),
                width - 24.,
            )
            .on_pick(|s: &mut State, i, _| s.git.drawer.review.separate = i == 1),
        ));
    } else {
        form = form.child(note("将为这个项目新建独立审查会话。"));
    }
    let starting = s.git.reviews.contains_key(&d.id);
    scroll("git-review-form").child(
        form.child(
            ui::primary(if starting {
                "正在启动…"
            } else {
                "开始审查"
            })
            .key("git-review-start")
            .w_full()
            .disabled(starting)
            .on_press(review::start),
        ),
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
    let mut here = card("当前工作区")
        .key("git-current-workspace")
        .child(
            label(project_name(&d.project), 16., 610.)
                .w_full()
                .truncate(),
        )
        .child(note(d.project.display().to_string()).selectable(true))
        .child(
            ui::primary("在当前工作区新建对话")
                .w_full()
                .key("git-new-here")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.new_in(
                        s.git.drawer.project.clone(),
                        crate::chat::WorkspaceKind::from_loose(s.git.drawer.loose),
                        tx,
                    )
                }),
        );
    let panel = scroll("git-workspace");
    let Some(repo) = repository(s) else {
        return panel.child(here);
    };
    if repo.location.linked() {
        here = here
            .child(ui::kv_row(
                "主工作区分支",
                ui::badge(repo.location.main.name(), ui::Tone::Neutral),
            ))
            .child(ui::kv_text(
                "主工作区路径",
                repo.location.main.path.display().to_string(),
            ))
            .child(
                row()
                    .gap(6.)
                    .flex_wrap()
                    .child(ui::secondary("对比主工作区").on_press(compare))
                    .child(
                        ui::danger("清理 Worktree")
                            .on_press(|s: &mut State| s.git.drawer.confirm = Some(Action::Remove)),
                    ),
            );
        if let Some(action) = d.confirm {
            here = here.child(confirm(s, action));
        }
    }
    let create = card("新建独立 Worktree")
        .key("git-new-worktree")
        .child(
            search(
                &d.base,
                "git-base",
                &format!("基准分支（默认 {}）", repo.location.current.name()),
            )
            .on_edit(|s: &mut State| &mut s.git.drawer.base),
        )
        .child(
            search(&d.branch, "git-branch", "新分支名（留空自动生成）")
                .on_edit(|s: &mut State| &mut s.git.drawer.branch),
        )
        .child(
            ui::primary(if d.switch_after_create {
                "创建 Worktree 并切换当前对话"
            } else {
                "创建 Worktree 并新建对话"
            })
            .w_full()
            .disabled(s.git.job.is_some())
            .key("git-create")
            .on_press(|s: &mut State| {
                let d = &s.git.drawer;
                if d.switch_after_create
                    && let Some(reason) = s.directory_blocker(d.id)
                {
                    return s.toast(reason);
                }
                let base = d.base.text.trim().to_owned();
                let branch = d.branch.text.trim().to_owned();
                let project = d.project.clone();
                let project_id = crate::sidebar::project_id(s, &project).or_else(|| {
                    let chat = &s.sessions[d.id];
                    (chat.workspace.project == project)
                        .then(|| chat.workspace.project_id.clone())
                        .flatten()
                });
                let location = repository(s).unwrap().location.clone();
                run(s, Kind::Write(s.git.epoch), move || {
                    location.verify()?;
                    worktree::create(&location, &project, &base, &branch, project_id)
                });
            }),
        );
    let mut panel = panel.child(here).child(create);
    for tree in repo.trees.iter().skip(1) {
        let path = &tree.path;
        if path == &repo.location.current.path {
            continue;
        }
        let path = path.clone();
        panel = panel.child(
            ui::secondary(&format!("打开 Worktree：{}", project_name(&path)))
                .key(format!("git-open-{}", path.display()))
                .help(path.display().to_string())
                .w_full()
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.new_in(path.clone(), crate::chat::WorkspaceKind::Project, tx)
                }),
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
        Action::Pick => format!("将 {} 拣选到 {}？", s.git.drawer.sha, location.main.name()),
    };
    let title = format!("确认{}", action.name());
    let confirm = if action == Action::Remove {
        ui::danger(&title)
    } else {
        ui::primary(&title)
    };
    col().gap(4.).w_full().child(note(prompt)).child(
        row()
            .gap(4.)
            .child(ui::secondary("取消").on_press(|s: &mut State| s.git.drawer.confirm = None))
            .child(confirm.on_press(move |s: &mut State| {
                let location = &repository(s).unwrap().location;
                if action != Action::Remove && super::busy(s, &location.main.path) {
                    s.toast("主工作区有运行中的任务");
                    return;
                }
                let d = &s.git.drawer;
                let sha = d.sha.clone();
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
            })),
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
            ui::secondary(action.name())
                .disabled(action == Action::Pick && d.sha.is_empty())
                .on_press(move |s: &mut State| s.git.drawer.confirm = Some(action)),
        );
    }
    let mut panel = col()
        .gap(6.)
        .w_full()
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .flex_wrap()
                .child(
                    label(
                        format!(
                            "{} → {}",
                            comparison.location.current.name(),
                            comparison.location.main.name()
                        ),
                        12.5,
                        540.,
                    )
                    .color(subdued()),
                )
                .child(ui::badge(
                    format!("{} 个独有提交", comparison.commits.len()),
                    ui::Tone::Accent,
                )),
        )
        .child(bar);
    if !comparison.commits.is_empty() {
        let rows = col().w_full().virtual_rows(
            comparison.commits.len(),
            32.,
            |_: &State, i| format!("worktree-commit-{i}").into(),
            |s: &State, i| {
                let d = &s.git.drawer;
                let (sha, title) = &d.comparison.as_ref().unwrap().commits[i];
                let selected = sha == &d.sha;
                let sha = sha.clone();
                ui::option_card(selected)
                    .h(30.)
                    .w_full()
                    .center_y()
                    .gap(6.)
                    .child(ui::badge(&sha[..8], ui::Tone::Neutral))
                    .child(
                        label(title, 12., 500.)
                            .grow(1.)
                            .shrink()
                            .min_w(0.)
                            .truncate()
                            .help(title.clone()),
                    )
                    .children(selected.then(|| icon(&ic::CHECK, 13.).color(ui::accent())))
                    .on_press(move |s: &mut State| s.git.drawer.sha = sha.clone())
            },
        );
        panel = panel.child(
            col()
                .key("git-pick")
                .w_full()
                .h((comparison.commits.len().min(4) * 32) as f32)
                .scroll(ScrollSpec::default())
                .child(rows),
        );
    }
    panel
}
fn titlebar(s: &State) -> El {
    let d = &s.git.drawer;
    let branch = repository(s)
        .map(|r| r.location.current.name())
        .unwrap_or("分支");
    row()
        .w_full()
        .center_y()
        .gap(8.)
        .child(label("Git", 17., 650.))
        .child(
            label(project_name(&d.project), 13., 510.)
                .color(subdued())
                .shrink()
                .min_w(0.)
                .truncate()
                .help(d.project.display().to_string()),
        )
        .child(
            ui::chip_button(d.page == Page::Branches)
                .key("git-Branches")
                .label("切换分支")
                .max_w(210.)
                .shrink()
                .min_w(0.)
                .help(branch.to_owned())
                .child(icon(&ic::BRANCH, 14.).color(crate::ui::ink()))
                .child(label(branch, 12.5, 560.).truncate().shrink().min_w(0.))
                .on_press(|s: &mut State, tx: &mut Tx| {
                    page(s, Page::Branches);
                    tx.focus(BRANCH_FILTER_KEY, false);
                }),
        )
        .child(el().grow(1.))
        .child(
            icon_button(&ic::REFRESH, "刷新变更").on_press(|s: &mut State, tx: &mut Tx| {
                s.git.refresh = true;
                tx.request_poll();
                let target = s.git.drawer.page;
                if target == Page::Compare && repository(s).is_some() {
                    compare(s);
                } else {
                    page(s, target);
                }
            }),
        )
        .child(
            icon_button(
                if s.git.docked {
                    &ic::LAYOUT_RIGHT_FULL
                } else {
                    &ic::LAYOUT_RIGHT
                },
                if s.git.docked {
                    "切换为浮层"
                } else {
                    "停靠到工作区右侧"
                },
            )
            .key("git-toggle-dock")
            .on_press(|s: &mut State| {
                s.git.docked = !s.git.docked;
                s.menu = (!s.git.docked).then_some(crate::Menu::Git);
            }),
        )
        .child(
            icon_button(&ic::CLOSE, "关闭 Git 面板")
                .key("git-close")
                .on_press(super::close),
        )
}

pub fn view(s: &State, window_width: f32) -> El {
    let d = &s.git.drawer;
    let repo = repository(s);
    let width = if s.git.docked {
        window_width
    } else {
        (window_width - 14.).clamp(1., if d.detail.is_some() { 1120. } else { 484. })
    };
    let inner = (width - 26.).max(1.);
    let surface = if s.git.docked {
        ui::inline_panel().h_full()
    } else {
        ui::floating_panel().pin(None, Some(ui::TITLEBAR_HEIGHT + 6.), Some(7.), Some(7.))
    };
    let mut panel = surface
        .w(width)
        .padding(13.)
        .gap(10.)
        .hit()
        .child(titlebar(s).key("git-titlebar"))
        .child(navigation(s, inner));
    if matches!(
        d.page,
        Page::Work | Page::Staged | Page::Log | Page::Branches | Page::Remote
    ) && d.detail.is_none()
        && let Some(repo) = repo
    {
        panel = panel.child(collaboration::sync_bar(s, repo));
    }
    if let Some(recovery) = checkpoint::recovery(s) {
        panel = panel.child(recovery.key("git-recovery"));
    }
    let scanning =
        s.git.refresh || matches!(s.git.job.as_ref().map(|j| &j.kind), Some(Kind::Scan(_)));
    if scanning {
        panel = panel.child(
            ui::inset(row().w_full().padding(10.))
                .key("git-scanning")
                .child(note("正在扫描 Git 仓库和工作区…")),
        );
    } else if s.git.job.is_some() {
        panel = panel.child(note("Git 正在处理…").key("git-processing"));
    }
    let shows_non_repo_state = !scanning
        && repo.is_none()
        && matches!(
            d.page,
            Page::Work | Page::Staged | Page::Compare | Page::Branches | Page::Log
        );
    let active_error = d.error.as_deref().map(|e| (e, true)).or_else(|| {
        s.git
            .scan_error
            .as_deref()
            .filter(|_| s.git.scanned.as_ref() == Some(&d.project))
            .filter(|e| !(shows_non_repo_state && is_not_git_repo(e)))
            .map(|e| (e, false))
    });
    if let Some((error, dismissible)) = active_error {
        panel = panel.child(error_banner(s, error, dismissible));
    }
    let content = match d.page {
        Page::Review => review(s, inner),
        Page::Workspace => workspace(s),
        Page::Work | Page::Staged | Page::Compare | Page::Branches | Page::Log
            if repo.is_none() =>
        {
            if scanning {
                el()
            } else {
                non_git_empty_state(s)
            }
        }
        Page::Branches => branches(s),
        Page::Log => collaboration::history(s),
        _ if d.detail.is_some() && inner >= 790. => {
            let rail = (inner * 0.35).clamp(310., 360.);
            row()
                .w_full()
                .min_h(0.)
                .shrink()
                .grow(1.)
                .gap(10.)
                .child(col().w(rail).h_full().child(files::changes(s)))
                .child(files::detail(s, true).min_w(0.))
        }
        _ if d.detail.is_some() => files::detail(s, false),
        _ => files::changes(s),
    };
    panel.child(content)
}
