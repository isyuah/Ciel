use super::{
    Disposition, Lane, Status, details, layout,
    list::{ChatRow, Layout, Row, Task},
};
use crate::sidebar::{
    menu::{self, tasks as actions},
    rename,
};
use crate::{State, tooltip::Tip, ui::*};
use rune::{Color, El, Phase, Tx, col, el, icon, row, tok::motion};
use rune_theme_opencode::icons as ic;

// Keep the trailing edge fixed as hover controls replace the timestamp or status.
fn quick_actions(key: &str, task: Option<&Task>, info: El, more: El, anchor: String) -> El {
    let mut buttons = row().key("quick").h(23.).center_y().group_opacity(0., 1.);
    let mut width = 24.;
    if let Some(task) = task {
        if task.allows(Disposition::Later(None)) && task.lane != Lane::Settled {
            let target = key.to_owned();
            let anchor = anchor.clone();
            buttons = buttons.child(
                icon_button(&details::CLOCK, "稍后提醒")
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
                (&ic::CIRCLE_CHECK, "标记为完成")
            };
            buttons = buttons.child(
                icon_button(icon, title)
                    .size(24., 23.)
                    .key(format!("finish-{key}"))
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if restore {
                            super::apply(s, std::slice::from_ref(&target), Disposition::Open, tx);
                        } else {
                            actions::settle(s, &anchor, std::slice::from_ref(&target), tx);
                        }
                    }),
            );
            width += 24.;
        }
    }
    let buttons = buttons.child(more.size(24., 23.));
    row()
        .key("task-actions")
        .h(23.)
        .min_w(width)
        .center_y()
        .child(el().grow(1.))
        .child(info.group_opacity(1., 0.))
        .child(buttons.pin(None, Some(0.), Some(0.), None))
}

pub(super) fn group(
    s: &State,
    key: &str,
    task: &Task,
    index: usize,
    pending: crate::drafts::Pending,
) -> El {
    let id = task.group.unwrap();
    let name = &s.prefs.tasks.groups[&id];
    let searching = !s.nav.query.text.trim().is_empty();
    let closed = s.prefs.tasks.collapsed.contains(&id);
    let target = key.to_owned();
    let more = key.to_owned();
    let menu = icon_button(&ic::OUTLINE_DOTS, "事项操作")
        .key(format!("task-menu-{id}"))
        .on_press(move |s: &mut State| actions::open(s, more.clone()));
    let compact = super::super::width(s) < 250. || s.nav.tasks.choosing;
    let count = badge(task.members.len().to_string(), Tone::Neutral)
        .key("count")
        .px(5.)
        .h(18.)
        .help(format!("{} 个会话", task.members.len()));
    let mut open = row()
        .key(format!("group-open-{id}"))
        .min_w(0.)
        .grow(1.)
        .shrink()
        .h_full()
        .center_y()
        .gap(4.)
        .children((!searching && !task.members.is_empty()).then(|| {
            icon_button(
                if closed {
                    &ic::CHEVRON_RIGHT
                } else {
                    &ic::CHEVRON_DOWN
                },
                if closed {
                    "展开事项"
                } else {
                    "收起事项"
                },
            )
            .key(format!("group-toggle-{id}"))
            .size(20., 26.)
            .on_press(move |s: &mut State| {
                if !s.prefs.tasks.collapsed.remove(&id) {
                    s.prefs.tasks.collapsed.insert(id);
                }
                super::changed(s);
            })
        }))
        .child(icon(&ic::CHECKLIST, 16.).key("task-icon").color(accent()))
        .children(
            task.item
                .pinned
                .then(|| icon(&PIN, 12.).key("pinned").color(muted()).help("已置顶")),
        )
        .child(
            label(name, 14., 610.)
                .key("group-name")
                .min_w(0.)
                .shrink()
                .truncate(),
        )
        .role("button")
        .label(name)
        .focusable(true)
        .help(name.clone())
        .on_press(move |s: &mut State, tx: &mut Tx| crate::sidebar::open_task(s, id, tx));
    if task.status != Status::Idle
        && (!task.item.reminded || task.status >= Status::Error)
        && task.lane != Lane::Later
    {
        let (text, tone) = task.status.style();
        let indicator = if compact {
            task.status.icon(15.).color(tone.ink()).help(text)
        } else {
            details::status(None, task.status, super::super::now(), task.updated)
        };
        let focus = task.target.unwrap();
        let trailing = if compact {
            quick_actions(key, None, count, menu, format!("task-{key}"))
        } else {
            open = open.child(count);
            menu.size(24., 23.).group_opacity(0., 1.)
        };
        open = open
            .child(el().key("space").grow(1.))
            .child(
                indicator
                    .key("group-status")
                    .role("button")
                    .focusable(true)
                    .label(text)
                    .on_press(move |s: &mut State, tx: &mut Tx| s.select(focus, tx)),
            )
            .child(trailing);
    } else {
        let summary = if !compact {
            open = open.child(count);
            details::status(Some(task), task.status, super::super::now(), task.updated)
        } else {
            let reminder = match task.item.disposition {
                Disposition::Later(due) => Some((Tone::Accent, super::due_label(due))),
                _ if task.item.reminded => Some((Tone::Warning, "已到期".into())),
                _ => None,
            };
            row()
                .center_y()
                .gap(4.)
                .children(reminder.map(|(tone, time)| {
                    icon(&details::CLOCK, 14.)
                        .key("reminder")
                        .color(tone.ink())
                        .help(time)
                }))
                .child(count)
        };
        open = open.child(el().key("space").grow(1.)).child(quick_actions(
            key,
            (!s.nav.tasks.choosing).then_some(task),
            summary,
            menu,
            format!("task-{key}"),
        ));
    }
    let height = layout(s).rows[index].height() - 2.;
    let info = row()
        .key("task-info")
        .center_y()
        .gap(6.)
        .pl(if task.members.is_empty() || searching {
            0.
        } else {
            24.
        })
        .children(
            s.prefs.tasks.briefs[&id]
                .progress()
                .map(|progress| badge(progress, Tone::Accent).key("progress")),
        )
        .child(
            label(task.project(s).unwrap_or("无项目"), 12., 460.)
                .color(muted())
                .min_w(0.)
                .shrink()
                .truncate(),
        )
        .on_press(move |s: &mut State, tx: &mut Tx| crate::sidebar::open_task(s, id, tx));
    let content = col()
        .min_w(0.)
        .grow(1.)
        .shrink()
        .justify_center()
        .gap(2.)
        .child(open.h(26.).w_full())
        .child(info)
        .children(details::pending(pending, false).map(|tags| tags.pl(18.)));
    base(s, key, task, index, height)
        .on_secondary_press(move |s: &mut State, _, _| actions::open(s, target.clone()))
        .child(content)
}

fn surface(height: f32) -> El {
    row()
        .w_full()
        .h(height)
        .center_y()
        .gap(4.)
        .pl(14.)
        .pr(10.)
        .radius(10.)
        .hover_group()
        .hover_fill(Color::WHITE.alpha(0.065))
        .motion(motion::SNAPPY)
}

fn base(s: &State, key: &str, task: &Task, index: usize, height: f32) -> El {
    let board = &s.nav.tasks;
    let mut line = surface(height);
    if task.group.is_some() && task.group == s.active_task() {
        line = line.fill(Color::WHITE.alpha(0.11));
    }
    if board.choosing {
        let selected = board.selection.contains(key);
        let target = key.to_owned();
        line = line.pl(3.).child(
            icon_button(
                if selected {
                    &ic::CIRCLE_CHECK_BOLD
                } else {
                    &details::UNCHECKED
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
        && !task.has_local
        && !layout(s).filtered
    {
        let target = key.to_owned();
        line = line.child(
            el().size(14., height - 4.)
                .absolute(0., 2.)
                .center()
                .key(format!("drag-{key}"))
                .child(icon(&ic::CHEVRON_GRABBER_VERTICAL, 14.).color(muted()))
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
                        } else if dest != target {
                            s.nav.tasks.drag = Some(super::DragTarget {
                                to: dest.to_owned(),
                                after: d.dy > 0.,
                            });
                        } else {
                            s.nav.tasks.drag = None;
                        }
                    } else {
                        s.nav.tasks.drag = None;
                    }
                }),
        );
        if let Some(drag) = board.drag.as_ref()
            && drag.to == key
        {
            line = line.child(crate::sidebar::drag::indicator(drag.after));
        }
    }
    line
}

fn nested(list: &Layout, entry: &ChatRow, index: usize) -> El {
    let mut line = surface(entry.height - 3.).pl(14. + f32::from(entry.depth) * 18.);
    let next_depth = match list.rows.get(index + 1) {
        Some(Row::Chat(next)) if next.key == entry.key => next.depth,
        _ => 0,
    };
    let ink = Color::WHITE.alpha(0.19);
    for level in 1..=entry.depth {
        let x = 20. + f32::from(level - 1) * 18.;
        let height = if level > next_depth {
            21.
        } else {
            entry.height
        };
        line = line.child(
            el().key(format!("guide-{level}"))
                .absolute(x, 0.)
                .size(1., height)
                .fill(ink),
        );
        if level == entry.depth {
            line = line.child(el().key("elbow").absolute(x, 20.).size(8., 1.).fill(ink));
        }
    }
    line
}

pub(super) fn chat(s: &State, list: &Layout, entry: &ChatRow, index: usize, now: i64) -> El {
    let id = entry.id;
    let key = &entry.key;
    let c = &s.sessions[id];
    let task = &list.tasks[key];
    if s.nav.rename == Some(id) {
        return el()
            .h(entry.height)
            .w_full()
            .center_y()
            .child(rename::rename(s, id));
    }
    let child = entry.depth > 0;
    let mut line = if child {
        nested(list, entry, index)
    } else {
        base(s, key, task, index, entry.height - 3.)
    };
    let active = id == s.sessions.active && !s.stress && s.active_task().is_none();
    if active {
        line = line.fill(Color::WHITE.alpha(0.11));
    }
    if s.nav.query.text.trim().is_empty()
        && let Some(ids) = list.agents.get(&id)
    {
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
    let state = if child { Status::of(c) } else { task.status };
    let root = (!child).then_some(task);
    let info = if state >= Status::Input && super::super::width(s) < 250. {
        let (name, tone) = state.style();
        let short = if state == Status::Approval {
            "待审批"
        } else {
            "待输入"
        };
        label(short, 11.5, 530.).color(tone.ink()).help(name)
    } else if c.meta.thread.is_none()
        && state == Status::Idle
        && root.is_none_or(|task| task.lane != Lane::Later && !task.item.reminded)
    {
        el()
    } else {
        details::status(root, state, now, c.meta.updated)
    };
    let more = icon_button(&ic::OUTLINE_DOTS, "会话操作")
        .key(format!("chat-menu-{id}"))
        .on_press(move |s: &mut State| menu::chat(s, id));
    let detail = details::project(s, id, !child && task.item.pinned);
    let agent_link = !child && task.target != Some(id) && state >= Status::Unread;
    let detail = if agent_link || state >= Status::Input {
        let info = if agent_link {
            let target = task.target.unwrap();
            info.help("打开有新进展的子智能体")
                .on_press(move |s: &mut State, tx: &mut Tx| s.select(target, tx))
        } else {
            info
        };
        detail
            .child(info.key("status"))
            .child(more.size(24., 23.).group_opacity(0., 1.))
    } else {
        detail.child(quick_actions(
            key,
            root.filter(|_| !s.nav.tasks.choosing),
            info,
            more,
            format!("chat-{id}"),
        ))
    };
    let title = if c.meta.thread.is_none() {
        s.local_title(id)
    } else {
        c.title()
    };
    let mut pending = list.pending.get(&id).copied().unwrap_or_default();
    if !s.nav.tasks.agents.contains(&id)
        && s.nav.query.text.trim().is_empty()
        && let Some(agents) = list.agents.get(&id)
    {
        for agent in agents {
            if let Some(value) = list.pending.get(agent) {
                pending += *value;
            }
        }
    }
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
        .child(detail.key("details"))
        .child(
            row()
                .key("subject")
                .w_full()
                .center_y()
                .gap(5.)
                .child(
                    label(
                        title,
                        14.5,
                        if c.meta.unread || active { 610. } else { 520. },
                    )
                    .key("title")
                    .color(if active || state >= Status::Unread {
                        Color::WHITE
                    } else {
                        Color::WHITE.alpha(0.92)
                    })
                    .min_w(0.)
                    .grow(1.)
                    .shrink()
                    .truncate(),
                )
                .children(details::pending(pending, super::super::width(s) < 250.)),
        )
        .on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx));
    if !c.workspace.branch.is_empty() {
        open = open.child(details::branch(&c.workspace.branch));
    }
    if c.meta.thread.is_some() {
        open =
            open.on_double_press(move |s: &mut State, tx: &mut Tx| rename::begin_rename(s, id, tx));
    }
    line = line
        .on_secondary_press(move |s: &mut State, _, _| menu::chat(s, id))
        .child(open);
    Tip::Thread(id).bind(line)
}
