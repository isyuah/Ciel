use super::{
    Disposition, Lane, Status, layout,
    list::{Layout, Task},
};
use crate::sidebar::{
    catalog,
    menu::{self, tasks as actions},
    rename,
    rows::relative,
};
use crate::{ChatId, State, tooltip::Tip, ui::*};
use rune::{Color, El, Phase, Tx, col, el, icon, row, tok::motion};
use rune_theme_opencode::icons as ic;

fn quick_actions(key: &str, task: &Task, info: El, anchor: String) -> El {
    let mut buttons = row().key("quick").h(23.).center_y().group_opacity(0., 1.);
    let mut width = 0.;
    if task.allows(Disposition::Later(None)) && task.lane != Lane::Settled {
        let target = key.to_owned();
        buttons = buttons.child(
            icon_button(&ic::NOTIFICATIONS, "稍后提醒")
                .size(24., 23.)
                .key(format!("later-{key}"))
                .on_press(move |s: &mut State| {
                    actions::later(s, anchor.clone(), vec![target.clone()])
                }),
        );
        width += 24.;
    }
    let restore = matches!(task.lane, Lane::Later | Lane::Settled);
    if restore || task.allows(Disposition::Settled(0)) {
        let target = key.to_owned();
        let (icon, title) = if restore {
            (&ic::OUTLINE_UNDO, "回到待处理")
        } else {
            (&ic::CIRCLE_CHECK, "办结事项")
        };
        buttons = buttons.child(
            icon_button(icon, title)
                .size(24., 23.)
                .key(format!("finish-{key}"))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let next = if restore {
                        Disposition::Open
                    } else {
                        Disposition::Settled(super::super::now())
                    };
                    super::apply(s, std::slice::from_ref(&target), next, tx);
                }),
        );
        width += 24.;
    }
    if width == 0. {
        return info;
    }
    row()
        .key("task-actions")
        .h(23.)
        .min_w(width)
        .center_y()
        .child(el().grow(1.))
        .child(info.group_opacity(1., 0.))
        .child(buttons.pin(None, Some(0.), Some(0.), None))
}

fn status(task: &Task, status: Status, now: i64, updated: i64) -> El {
    if let Disposition::Later(due) = task.item.disposition {
        return label(super::due_label(due), 11., 500.).color(Tone::Accent.ink());
    }
    if task.item.reminded && status < Status::Error {
        return badge("已到期", Tone::Warning);
    }
    if status == Status::Idle {
        return label(relative(updated, now), 11., 460.).color(muted());
    }
    if status == Status::Unread {
        return badge("待查看", Tone::Success);
    }
    let (name, _, tone) = status.style();
    badge(name, tone)
}

pub(super) fn group(s: &State, key: &str, task: &Task, index: usize) -> El {
    let id = task.group.unwrap();
    let name = &s.prefs.tasks.groups[&id];
    let closed = s.prefs.tasks.collapsed.contains(&id) && s.nav.query.text.trim().is_empty();
    let target = key.to_owned();
    let more = key.to_owned();
    let mut open = row()
        .min_w(0.)
        .grow(1.)
        .shrink()
        .h_full()
        .center_y()
        .gap(5.)
        .child(
            icon(
                if closed {
                    &ic::CHEVRON_RIGHT
                } else {
                    &ic::CHEVRON_DOWN
                },
                13.,
            )
            .color(muted()),
        )
        .child(
            label(name, 13.5, 620.)
                .grow(1.)
                .min_w(0.)
                .shrink()
                .truncate(),
        )
        .child(label(task.members.len().to_string(), 11., 490.).color(muted()))
        .role("button")
        .label(name)
        .focusable(true)
        .help(name.clone())
        .on_press(move |s: &mut State| {
            if !s.prefs.tasks.collapsed.remove(&id) {
                s.prefs.tasks.collapsed.insert(id);
            }
            super::changed(s);
        });
    if task.status != Status::Idle || task.item.reminded || task.lane == Lane::Later {
        let (text, symbol, tone) = task.status.style();
        let indicator = if super::super::width(s) < 250. && task.status != Status::Idle {
            icon(symbol, 15.).color(tone.ink()).help(text)
        } else {
            status(task, task.status, super::super::now(), task.updated)
        };
        let focus = task.target;
        open = open.child(
            indicator
                .key("group-status")
                .on_press(move |s: &mut State, tx: &mut Tx| s.select(focus, tx)),
        );
    }
    base(s, key, task, index, 38.)
        .on_secondary_press(move |s: &mut State, _, _| actions::open(s, target.clone()))
        .child(open)
        .child(
            icon_button(&ic::OUTLINE_DOTS, "事项操作")
                .key(format!("task-menu-{id}"))
                .size(24., 26.)
                .on_press(move |s: &mut State| actions::open(s, more.clone())),
        )
}

fn base(s: &State, key: &str, task: &Task, index: usize, height: f32) -> El {
    let board = &s.nav.tasks;
    let mut line = row()
        .w_full()
        .h(height)
        .center_y()
        .gap(4.)
        .pl(4.)
        .pr(4.)
        .radius(10.)
        .hover_group()
        .hover_fill(Color::WHITE.alpha(0.1))
        .motion(motion::SNAPPY);
    if board.choosing {
        let selected = board.selection.contains(key);
        let target = key.to_owned();
        line = line.child(
            icon_button(
                if selected {
                    &ic::CIRCLE_CHECK_BOLD
                } else {
                    &ic::CIRCLE_CHECK
                },
                "选择事项",
            )
            .key(format!("choose-{key}"))
            .size(23., 26.)
            .on_press(move |s: &mut State| {
                if !s.nav.tasks.selection.remove(&target) {
                    s.nav.tasks.selection.insert(target.clone());
                }
            }),
        );
        if selected {
            line = line.fill(accent().alpha(0.16));
        }
    } else if matches!(task.lane, Lane::Pinned | Lane::Inbox)
        && !task.has_draft
        && !layout(s).filtered
    {
        let target = key.to_owned();
        line = line.child(
            el().size(13., height - 4.)
                .center()
                .key(format!("drag-{key}"))
                .child(icon(&ic::DOT_GRID, 13.).color(muted()))
                .group_opacity(0., 1.)
                .help("拖动调整顺序")
                .on_drag(move |s: &mut State, d, _| {
                    if d.cancelled || d.escaped {
                        s.nav.tasks.drag = None;
                        return;
                    }
                    let list = layout(s);
                    if let Some(dest) = list.destination(index, &target, d.dy) {
                        if d.phase == Phase::Up {
                            s.nav.tasks.drag = None;
                            if dest != target {
                                list.reorder(s, &target, dest);
                            }
                        } else {
                            s.nav.tasks.drag = Some((target.clone(), dest.to_owned()));
                        }
                    } else {
                        s.nav.tasks.drag = None;
                    }
                }),
        );
        if board
            .drag
            .as_ref()
            .is_some_and(|(from, to)| from != to && to == key)
        {
            line = line.border(1., accent());
        }
    } else {
        line = line.pl(9.);
    }
    line
}

pub(super) fn chat(s: &State, list: &Layout, id: ChatId, key: &str, index: usize, now: i64) -> El {
    let c = &s.sessions[id];
    let task = &list.tasks[key];
    if s.nav.rename == Some(id) {
        return el().h(56.).w_full().center_y().child(rename::rename(s, id));
    }
    let child = id != task.members[0] || task.group.is_some();
    let mut line = if child {
        row()
            .w_full()
            .h(55.)
            .center_y()
            .gap(4.)
            .pl(if c.meta.subagent { 39. } else { 29. })
            .pr(4.)
            .radius(10.)
            .hover_group()
            .hover_fill(Color::WHITE.alpha(0.1))
            .motion(motion::SNAPPY)
    } else {
        base(s, key, task, index, 55.)
    };
    let active = id == s.sessions.active && !s.stress;
    if active {
        line = line.fill(Color::WHITE.alpha(0.14));
    }
    if let Some(ids) = list.agents.get(&id) {
        let expanded = s.nav.tasks.agents.contains(&id);
        line = line.child(
            icon_button(
                if expanded {
                    &ic::CHEVRON_DOWN
                } else {
                    &ic::CHEVRON_RIGHT
                },
                "子智能体",
            )
            .key(format!("task-agents-{id}"))
            .size(17., 28.)
            .help(format!("{} 个子智能体", ids.len()))
            .on_press(move |s: &mut State| {
                if !s.nav.tasks.agents.remove(&id) {
                    s.nav.tasks.agents.insert(id);
                }
                s.nav.tasks.invalidate();
            }),
        );
    }
    let mut project = catalog::project_name(s, id);
    if project.is_empty() {
        project = c
            .workspace
            .project
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
    }
    if project.is_empty() {
        project = "无项目".into();
    }
    let mut detail = row()
        .w_full()
        .h(21.)
        .center_y()
        .gap(5.)
        .child(
            icon(
                if c.meta.subagent {
                    &ic::FORK
                } else {
                    &ic::FOLDER
                },
                12.,
            )
            .color(muted()),
        )
        .child(
            label(project, 11.5, 490.)
                .color(muted())
                .max_w(90.)
                .shrink()
                .truncate(),
        );
    if super::super::width(s) >= 260.
        && !matches!(
            c.workspace.branch.as_str(),
            "" | "main" | "master" | "HEAD" | "trunk"
        )
    {
        detail = detail
            .child(icon(&ic::BRANCH, 12.).key("branch").color(muted()))
            .child(
                label(&c.workspace.branch, 11., 450.)
                    .key("branch-name")
                    .color(muted())
                    .shrink()
                    .truncate(),
            );
    }
    let state = if child { Status::of(c) } else { task.status };
    let info = if c.meta.thread.is_none() && !c.busy() {
        super::super::view::draft_tag()
    } else {
        status(task, state, now, c.meta.updated)
    };
    let mut info = info.key("status");
    if task.target != id && !child && task.status >= Status::Unread {
        let target = task.target;
        info = info
            .help("打开有新进展的子智能体")
            .on_press(move |s: &mut State, tx: &mut Tx| s.select(target, tx));
    }
    if !child && !s.nav.tasks.choosing && (task.target == id || task.status == Status::Idle) {
        info = quick_actions(key, task, info, format!("chat-{id}"));
    }
    detail = detail.child(el().key("space").grow(1.)).child(info);
    let title = if c.meta.thread.is_none() && !c.input.draft.empty() {
        c.input.draft.summary()
    } else {
        c.title()
    };
    let mut open = col()
        .key(format!("chat-{id}"))
        .h_full()
        .justify_center()
        .min_w(0.)
        .grow(1.)
        .shrink()
        .gap(2.)
        .role("button")
        .focusable(true)
        .label(&title)
        .child(detail)
        .child(
            label(
                title,
                13.5,
                if c.meta.unread || active { 610. } else { 500. },
            )
            .color(if active || state >= Status::Unread {
                Color::WHITE
            } else {
                Color::WHITE.alpha(0.83)
            })
            .truncate(),
        )
        .on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx));
    if c.meta.thread.is_some() {
        open =
            open.on_double_press(move |s: &mut State, tx: &mut Tx| rename::begin_rename(s, id, tx));
    }
    line = line
        .on_secondary_press(move |s: &mut State, _, _| menu::chat(s, id))
        .child(open)
        .child(
            icon_button(&ic::OUTLINE_DOTS, "会话操作")
                .key(format!("chat-menu-{id}"))
                .size(23., 27.)
                .group_opacity(0., 1.)
                .on_press(move |s: &mut State| menu::chat(s, id)),
        );
    Tip::Thread(id).bind(line)
}
