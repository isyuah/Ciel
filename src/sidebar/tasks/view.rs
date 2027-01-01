use super::{
    Disposition, Lane, layout,
    list::{Layout, Row},
    rows,
};
use crate::sidebar::{
    catalog,
    menu::tasks as actions,
    view::{filter, scroll},
};
use crate::{State, ui::*};
use rune::{Color, El, ScrollSpec, Tx, col, el, icon, row};
use rune_theme_opencode::icons as ic;

pub(in crate::sidebar) fn content(s: &State, pane: El) -> El {
    let header = if s.nav.tasks.choosing {
        selection(s)
    } else {
        header(s)
    };
    let rows = layout(s);
    let mut pane = pane
        .child(header)
        .child(filter(&s.nav, "搜索事项或会话").key("sidebar-filter"))
        .child(viewport(s, 0, rows.split, "history").grow(1.));
    if rows.split < rows.rows.len() {
        pane = pane.child(divider().key("task-split")).child(
            viewport(s, rows.split, rows.rows.len(), "task-shelves").h(rows.shelf_height.min(260.)),
        );
    }
    pane
}

fn viewport(s: &State, start: usize, end: usize, name: &'static str) -> El {
    let rows = layout(s);
    let keys = rows.clone();
    let heights = rows.clone();
    let now = super::super::now();
    let list = col()
        .key(format!("{name}-tasks"))
        .w_full()
        .virtual_rows(
            end - start,
            58.,
            move |_: &State, i| keys.rows[start + i].key().into(),
            move |s: &State, i| entry(s, &rows, start + i, now),
        )
        .virtual_rows_version(s.nav.tasks.version)
        .virtual_row_heights(move |_: &State, i| heights.rows[start + i].height())
        .virtual_row_heights_version(s.nav.tasks.version);
    scroll(
        col()
            .key(name)
            .shrink()
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .clip_fade(0., 6., 0., 6.)
            .child(list),
    )
}

fn header(s: &State) -> El {
    let project = s
        .nav
        .tasks
        .project
        .as_deref()
        .and_then(|id| s.nav.catalog.project(id));
    let title = project.map_or("我的事项", |p| &p.name);
    row()
        .key("task-toolbar")
        .h(38.)
        .center_y()
        .gap(2.)
        .child(
            action(
                if project.is_some() {
                    &ic::FOLDER
                } else {
                    &ic::CHECKLIST
                },
                title,
                false,
            )
            .key("task-projects")
            .grow(1.)
            .shrink()
            .min_w(0.)
            .px(6.)
            .gap(6.)
            .child(icon(&ic::CHEVRON_DOWN, 12.).color(muted()))
            .help("筛选或打开项目")
            .on_press(actions::projects),
        )
        .child(
            icon_button(&ic::BULLET_LIST, "批量处理")
                .key("task-batch")
                .on_press(|s: &mut State| s.nav.tasks.choosing = true),
        )
        .child(
            icon_button(&ic::NEW_SESSION, "新建会话")
                .key("new-chat")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    if let Some(root) = s
                        .nav
                        .tasks
                        .project
                        .as_deref()
                        .and_then(|id| s.nav.catalog.project(id))
                        .and_then(|p| p.roots.first())
                    {
                        catalog::new_chat(s, root.path.clone(), tx);
                    } else {
                        s.new_chat(tx);
                    }
                }),
        )
}

fn selection(s: &State) -> El {
    let count = s.nav.tasks.selection.len();
    row()
        .key("task-selection")
        .h(38.)
        .center_y()
        .gap(2.)
        .pl(6.)
        .child(
            label(format!("已选 {count}"), 13., 560.)
                .grow(1.)
                .shrink()
                .truncate(),
        )
        .child(
            icon_button(&ic::GRID_PLUS, "合并为事项")
                .size(28., 28.)
                .key("task-combine")
                .disabled(count < 2)
                .on_press(actions::combine),
        )
        .child(
            icon_button(&ic::NOTIFICATIONS, "批量稍后提醒")
                .key("task-batch-later")
                .disabled(count == 0)
                .on_press(|s: &mut State| {
                    let keys = s.nav.tasks.selection.iter().cloned().collect();
                    actions::later(s, "task-batch-later".into(), keys);
                }),
        )
        .child(
            icon_button(&ic::CIRCLE_CHECK, "批量办结")
                .key("task-batch-settle")
                .disabled(count == 0)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    let keys: Vec<_> = s.nav.tasks.selection.iter().cloned().collect();
                    super::apply(s, &keys, Disposition::Settled(super::super::now()), tx);
                }),
        )
        .child(
            icon_button(&ic::CLOSE_SMALL, "退出批量处理")
                .key("task-batch-cancel")
                .on_press(super::finish_selection),
        )
}

fn heading(s: &State, lane: Lane, count: usize) -> El {
    let (symbol, ink) = match lane {
        Lane::Pinned => (&ic::STATUS, muted()),
        Lane::Inbox => (&ic::TASK, accent()),
        Lane::Working => (&ic::REFRESH, Tone::Accent.ink()),
        Lane::Later => (&ic::NOTIFICATIONS, muted()),
        Lane::Settled => (&ic::CIRCLE_CHECK, muted()),
    };
    let mut line = row()
        .w_full()
        .h(33.)
        .px(7.)
        .center_y()
        .gap(7.)
        .radius(9.)
        .child(icon(symbol, 15.).color(ink))
        .child(
            label(lane.label(), 12.5, 590.).color(if lane == Lane::Inbox {
                Color::WHITE
            } else {
                muted()
            }),
        )
        .child(el().grow(1.))
        .child(label(count.to_string(), 12., 500.).color(muted()));
    if lane.foldable() && s.nav.query.text.trim().is_empty() {
        let expanded = s.prefs.tasks.expanded.contains(&lane);
        line = line
            .role("button")
            .label(lane.label())
            .focusable(true)
            .hover_fill(Color::WHITE.alpha(0.09))
            .child(
                icon(
                    if expanded {
                        &ic::CHEVRON_DOWN
                    } else {
                        &ic::CHEVRON_RIGHT
                    },
                    13.,
                )
                .color(muted()),
            )
            .on_press(move |s: &mut State| {
                if !s.prefs.tasks.expanded.remove(&lane) {
                    s.prefs.tasks.expanded.insert(lane);
                }
                super::changed(s);
            });
    }
    line
}

fn entry(s: &State, layout: &Layout, index: usize, now: i64) -> El {
    match &layout.rows[index] {
        Row::Heading(lane, count) => heading(s, *lane, *count),
        Row::Group(key) => rows::group(s, key, &layout.tasks[key], index),
        Row::Chat(id, key) => rows::chat(s, layout, *id, key, index, now),
        Row::More => ghost(if s.sessions.loading {
            "加载中…"
        } else {
            "加载更多会话"
        })
        .disabled(s.sessions.loading || !s.rpc.ready)
        .on_press(State::threads),
        Row::Empty => col().h(54.).w_full().center().child(
            label(
                if layout.filtered {
                    "没有匹配的事项"
                } else {
                    "暂无待处理事项"
                },
                13.,
                490.,
            )
            .color(muted()),
        ),
    }
}
