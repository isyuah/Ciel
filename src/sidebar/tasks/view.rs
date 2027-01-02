use super::{
    Lane, layout,
    list::{Layout, Row},
    rows,
};
use crate::sidebar::{
    activity,
    menu::tasks as actions,
    paging,
    view::{filter_input, mode_toggle, palette_button, scroll},
};
use crate::{State, ui::*};
use rune::{Color, El, ScrollSpec, Tx, col, el, icon, row};
use rune_theme_opencode::icons as ic;

pub(in crate::sidebar) fn content(s: &State, pane: El) -> El {
    let rows = layout(s);
    let mut history = col()
        .key("history")
        .grow(1.)
        .shrink()
        .min_h(0.)
        .scroll(ScrollSpec::default())
        .on_scroll_offset_state(paging::scrolled)
        .clip_fade(0., 6., 0., 6.)
        .child(list(s, 0, rows.split, "history-tasks"));
    if rows.split < rows.rows.len() {
        // Only spare space pushes the collapsed sections to the bottom.
        history = history
            .child(el().key("task-space").grow(1.))
            .child(divider().key("task-split"))
            .child(list(s, rows.split, rows.rows.len(), "task-sections"));
    }
    if s.sessions.more_threads() {
        history = history.child(paging::more_threads(s).key("task-more").h(35.).w_full());
    }
    let show_intro = s.prefs.tasks.first_enabled_at.is_some()
        && !s.prefs.tasks.intro_dismissed
        && !s.nav.tasks.choosing
        && !rows.filtered
        && !s.prefs.tasks.expanded.contains(&Lane::Settled)
        && rows.tasks.values().any(|task| task.lane == Lane::Settled);
    let mut pane = pane
        .child(if s.nav.tasks.choosing {
            selection(s)
        } else {
            header(s)
        })
        .child(filter(s))
        .child(toolbar(s))
        .children(show_intro.then(intro_banner))
        .child(scroll(history));
    if let Some(completion) = &s.nav.tasks.completion {
        pane = pane.child(
            row()
                .key("task-completed")
                .center_y()
                .px(9.)
                .gap(6.)
                .child(icon(&ic::CIRCLE_CHECK, 15.).color(Tone::Success.ink()))
                .child(label(format!("已完成 {} 项", completion.items.len()), 13., 500.).grow(1.))
                .child(
                    ghost("撤销")
                        .key("undo-completion")
                        .on_press(super::undo_completion),
                ),
        );
    }
    pane
}

fn list(s: &State, start: usize, end: usize, name: &'static str) -> El {
    let rows = layout(s);
    let keys = rows.clone();
    let heights = rows.clone();
    let now = super::super::now();
    col()
        .key(name)
        .w_full()
        .virtual_rows(
            end - start,
            80.,
            move |_: &State, i| keys.rows[start + i].key().into(),
            move |s: &State, i| entry(s, &rows, start + i, now),
        )
        .virtual_rows_version(s.nav.tasks.version)
        .virtual_row_heights(move |_: &State, i| heights.rows[start + i].height())
        .virtual_row_heights_version(s.nav.tasks.version)
}

fn header(s: &State) -> El {
    let project = s
        .nav
        .tasks
        .project
        .as_deref()
        .and_then(|id| s.nav.catalog.project(id));
    let title = match project {
        Some(project) => action(&ic::FOLDER, &project.name, true)
            .key("task-filtered-project")
            .help("切换项目筛选")
            .px(6.)
            .gap(5.)
            .on_press(actions::projects),
        None => row()
            .key("task-brand")
            .center_y()
            .gap(6.)
            .pl(5.)
            .child(brand(s, 27.))
            .child(label("Ciel", 20., 670.).shrink().truncate()),
    };
    row()
        .key("task-header")
        .h(39.)
        .center_y()
        .gap(2.)
        .child(title.grow(1.).shrink().min_w(0.))
        .child(mode_toggle(s))
        .child(
            icon_button(&ic::NEW_SESSION, "新聊天")
                .key("new-chat")
                .size(28., 28.)
                .help(shortcut_help("新聊天", "Ctrl+N"))
                .on_press(State::new_here),
        )
        .child(crate::sidebar::menu::new_chat_options())
}

fn filter(s: &State) -> El {
    filter_input(
        s,
        search(&s.nav.query, "search-threads", "搜索事项或会话"),
        64.,
    )
    .key("sidebar-filter")
    .mt(5.)
    .child(palette_button().pin(None, Some(5.), Some(5.), None))
}

fn toolbar(s: &State) -> El {
    row()
        .key("task-toolbar")
        .w_full()
        .center_y()
        .gap(2.)
        .mt(4.)
        .child(
            icon_button(&ic::CHECKLIST, "新建事项")
                .key("task-create")
                .size(28., 28.)
                .on_press(actions::new_task),
        )
        .child(
            icon_button(&ic::SLIDERS, "筛选或管理项目")
                .key("task-projects")
                .size(28., 28.)
                .on_press(actions::projects),
        )
        .child(
            icon_button(&ic::BULLET_LIST, "批量处理")
                .key("task-batch")
                .size(28., 28.)
                .on_press(|s: &mut State| s.nav.tasks.choosing = true),
        )
        .child(el().key("task-toolbar-space").grow(1.))
        .child(activity::button(s))
}

fn intro_banner() -> El {
    section_card()
        .key("task-intro-banner")
        .padding(10.)
        .gap(8.)
        .child(
            row()
                .w_full()
                .gap(7.)
                .child(
                    icon(&ic::SPEECH_BUBBLE, 14.)
                        .color(Tone::Accent.ink())
                        .mt(2.),
                )
                .child(
                    label("历史空闲会话已整理到下方「已完成」分组", 12.5, 490.)
                        .color(Color::WHITE.alpha(0.88))
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .wrap_anywhere(),
                ),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(el().grow(1.))
                .child(
                    ghost("知道了")
                        .key("task-intro-dismiss")
                        .h(26.)
                        .px(8.)
                        .on_press(|s: &mut State| {
                            s.prefs.tasks.intro_dismissed = true;
                            super::changed(s);
                        }),
                )
                .child(
                    secondary("展开查看")
                        .key("task-intro-expand")
                        .h(26.)
                        .px(10.)
                        .on_press(|s: &mut State| {
                            s.prefs.tasks.expanded.insert(Lane::Settled);
                            s.prefs.tasks.intro_dismissed = true;
                            super::changed(s);
                        }),
                ),
        )
}

fn selection(s: &State) -> El {
    let count = s.nav.tasks.selection.len();
    let bar = row().key("task-selection").h(34.).center_y().gap(2.).pl(6.);
    let cancel = icon_button(&ic::CLOSE_SMALL, "退出批量处理")
        .key("task-batch-cancel")
        .on_press(super::finish_selection);
    if count == 0 {
        return bar
            .child(
                ghost("选中空闲会话")
                    .key("task-select-idle")
                    .help("选中当前列表里已加载的空闲待处理会话，可取消勾选后再批量完成。")
                    .on_press(|s: &mut State| {
                        s.nav.tasks.selection = layout(s).idle_threads().cloned().collect();
                        if s.nav.tasks.selection.is_empty() {
                            s.toast("当前列表里没有可选的空闲会话");
                        }
                    }),
            )
            .child(el().key("space").grow(1.))
            .child(cancel);
    }
    bar.child(
        label(format!("已选 {count}"), 13., 560.)
            .key("task-selected-count")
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
        icon_button(&super::CLOCK, "批量稍后提醒")
            .key("task-batch-later")
            .on_press(|s: &mut State| {
                let keys = s.nav.tasks.selection.iter().cloned().collect();
                actions::later(s, "task-batch-later".into(), keys);
            }),
    )
    .child(
        icon_button(&ic::CIRCLE_CHECK, "批量完成")
            .key("task-batch-settle")
            .on_press(|s: &mut State, tx: &mut Tx| {
                let keys: Vec<_> = s.nav.tasks.selection.iter().cloned().collect();
                actions::settle(s, "task-batch-settle", &keys, tx);
            }),
    )
    .child(cancel)
}

fn heading(s: &State, lane: Lane, count: usize, pending: crate::drafts::Pending) -> El {
    let mut line = row()
        .w_full()
        .h(34.)
        .px(10.)
        .center_y()
        .gap(8.)
        .radius(9.)
        .child(label(lane.label(), 13.5, 550.).color(muted()))
        .child(el().grow(1.))
        .children(super::details::pending(
            pending,
            super::super::width(s) < 250. || pending.queued > 99 || pending.drafts > 9,
        ))
        .child(label(count.to_string(), 12.5, 490.).color(Color::WHITE.alpha(0.62)));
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
    let line = match &layout.rows[index] {
        Row::Heading(lane, count, pending) => heading(s, *lane, *count, *pending),
        Row::Group(key, pending) => rows::group(s, key, &layout.tasks[key], index, *pending),
        Row::Chat(chat) => rows::chat(s, layout, chat, index, now),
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
    };
    if s.nav.tasks.cursor.index() == Some(index) {
        line.radius(10.)
            .fill(accent().alpha(0.16))
            .border(1., accent().alpha(0.6))
    } else {
        line
    }
}
