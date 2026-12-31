use super::{
    Group, ROW, catalog,
    listing::*,
    menu, now,
    rename::rename,
    sync,
    view::{draft_tag, scroll},
};
use crate::ChatId;
use crate::{State, chat::Chat, tooltip::Tip, ui::*};
use rune::{Color, El, ScrollSpec, Tx, col, el, icon, row, tok::motion};
use rune_theme_opencode::icons as ic;

pub(super) fn relative(updated: i64, now: i64) -> String {
    if updated <= 0 {
        return String::new();
    }
    let elapsed = now.saturating_sub(updated);
    if elapsed < 60 {
        return "刚刚".into();
    }
    if elapsed < 3600 {
        return format!("{}m", elapsed / 60);
    }
    let day = updated / 86400;
    match now / 86400 - day {
        0 => format!("{}h", elapsed / 3600),
        1 => "昨天".into(),
        _ => {
            let epoch = rune_kit::DateValue::new(1970, 1, 1).unwrap();
            epoch
                .add_days(day as i32)
                .map(|date| format!("{}/{}", date.month(), date.day()))
                .unwrap_or_default()
        }
    }
}
fn group(s: &State, key: &Group, name: &str, count: usize, draft: Option<ChatId>) -> El {
    let closed =
        s.nav.closed.contains(key) && s.nav.query.text.trim().is_empty() && !s.nav.activity;
    let target = key.clone();
    let mut label_area = row()
        .key(match key {
            Group::Project(id) => format!("folder-{id}"),
            Group::Section(id) => format!("section-{id}"),
        })
        .h_full()
        .center_y()
        .gap(6.)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .child(
            icon(
                if closed {
                    &ic::CHEVRON_RIGHT
                } else {
                    &ic::CHEVRON_DOWN
                },
                12.,
            )
            .color(muted()),
        )
        .child(
            icon(
                if matches!(key, Group::Project(_)) {
                    &ic::FOLDER
                } else {
                    &ic::BULLET_LIST
                },
                16.,
            )
            .color(muted()),
        )
        .child(label(name, 13.5, 580.).shrink().truncate())
        .children(match key {
            Group::Project(id) => s.nav.catalog.qualifiers.get(id).map(|suffix| {
                label(suffix, 11., 460.)
                    .key("qualifier")
                    .shrink()
                    .truncate()
                    .color(muted().alpha(0.72))
            }),
            Group::Section(_) => None,
        })
        .child(label(count.to_string(), 11., 500.).color(muted().alpha(0.72)))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.tip = None;
            super::toggle_group(s, &target, tx);
        });
    let target = key.clone();
    let more = key.clone();
    let mut line = row()
        .w_full()
        .h(35.)
        .mt(5.)
        .center_y()
        .pl(4.)
        .gap(2.)
        .radius(9.)
        .hover_fill(Color::WHITE.alpha(0.10))
        .hover_group()
        .on_secondary_press(move |s: &mut State, _, _| menu::group(s, target.clone()));
    let dir = match key {
        Group::Project(id) => s
            .nav
            .catalog
            .project(id)
            .and_then(|p| p.roots.first())
            .map(|root| root.path.clone()),
        Group::Section(_) => None,
    };
    if let Some(dir) = &dir {
        label_area =
            Tip::Project(dir.clone()).bind(label_area.key(format!("nav-{}", dir.display())));
    }
    line = line.child(label_area);
    if let Some(id) = draft {
        line = line.child(draft_tag().on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx)));
    }
    if matches!(key, Group::Section(id) if id == catalog::PINNED) {
        return line;
    }
    line = line.child(
        icon_button(&ic::OUTLINE_DOTS, "分组操作")
            .key("group-menu")
            .size(25., 26.)
            .group_opacity(0., 1.)
            .on_press(move |s: &mut State| menu::group(s, more.clone())),
    );
    if let Some(dir) = dir {
        line = line.child(
            icon_button(&ic::PLUS_SMALL, "在项目中新建聊天")
                .key("add-chat")
                .size(25., 26.)
                .on_press(move |s: &mut State, tx: &mut Tx| catalog::new_chat(s, dir.clone(), tx)),
        );
    }
    line
}

fn status(c: &Chat) -> Option<El> {
    let (title, symbol, ink) = if c
        .turn_state
        .approvals
        .front()
        .is_some_and(|a| a.is_question())
        || c.meta.status == "waitingOnUserInput"
    {
        ("等待输入", &ic::HELP, Color::srgba(0x95d6ffff))
    } else if c.waiting() {
        ("等待审批", &ic::SHIELD, Color::srgba(0xffcc83ff))
    } else if c.turn_state.failed || c.meta.status == "systemError" {
        ("出错", &ic::WARNING, Color::srgba(0xff989fff))
    } else if c.busy() || c.history.loading || c.meta.status == "active" {
        ("进行中", &ic::REFRESH, accent())
    } else if c.meta.subagent && c.meta.status == "idle" {
        ("已完成", &ic::CHECK, Color::srgba(0x86dfc2ff))
    } else if !matches!(
        c.workspace.branch.as_str(),
        "" | "main" | "master" | "HEAD" | "trunk"
    ) || c.turn_state.has_diff
    {
        (
            if !c.turn_state.has_diff {
                c.workspace.branch.as_str()
            } else {
                "存在工作区变更"
            },
            &ic::BRANCH,
            Color::srgba(0xc5a6ffff),
        )
    } else {
        return None;
    };
    let badge = icon(symbol, 14.).color(ink).help(title.to_owned());
    Some(if title == "进行中" {
        badge.looping(rune::LoopSpec::rotation(1.25))
    } else {
        badge
    })
}
fn chat(
    s: &State,
    id: ChatId,
    depth: usize,
    base: usize,
    has_children: bool,
    height: f32,
    now_secs: i64,
) -> El {
    let child = depth > base;
    let indent = |n: usize| 8. + base as f32 * 14. + (n - base) as f32 * 20.;
    let limit = base + ((super::width(s) - 164.) / 20.) as usize;
    let visible_depth = depth.min(limit);
    let c = &s.sessions[id];
    if s.nav.rename == Some(id) {
        return el().w_full().h(height).child(rename(s, id));
    }
    let selected = id == s.sessions.active && !s.stress;
    let title = if c.meta.thread.is_none() {
        c.input.draft.summary()
    } else if c.meta.subagent && !c.meta.nickname.is_empty() {
        if c.meta.agent_role.is_empty() {
            c.meta.nickname.clone()
        } else {
            format!("{} · {}", c.meta.nickname, c.meta.agent_role)
        }
    } else {
        c.title()
    };
    let mut slot = el().w_full().h(height).clip_rounded(0.);
    let ink = Color::WHITE.alpha(0.17);
    for level in base..visible_depth {
        let x = indent(level) + 9.;
        slot = slot.child(el().absolute(x, 0.).size(1., height).fill(ink));
        if level + 1 == visible_depth {
            slot = slot.child(el().absolute(x, 17.).size(8., 1.).fill(ink));
        }
    }
    let mut line = row()
        .w_full()
        .h(33.)
        .center_y()
        .pl(indent(visible_depth))
        .pr(4.)
        .gap(4.)
        .radius(9.)
        .absolute(0., 1.);
    if selected {
        line = line.fill(Color::WHITE.alpha(0.15));
    }
    if s.nav.deleting(id) {
        return slot.child(
            line.pr(9.)
                .child(
                    label(title, 13., 500.)
                        .color(muted())
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .truncate(),
                )
                .child(pending_label("删除中")),
        );
    }
    line = line
        .hover_fill(Color::WHITE.alpha(0.12))
        .hover_group()
        .motion(motion::SNAPPY)
        .press_scale(0.98)
        .on_secondary_press(move |s: &mut State, _, _| menu::chat(s, id));
    if has_children {
        line = line.child(
            icon_button(
                if expanded(s, id) {
                    &ic::CHEVRON_DOWN
                } else {
                    &ic::CHEVRON_RIGHT
                },
                "子智能体",
            )
            .key(format!("subagents-{id}"))
            .size(18., 24.)
            .on_press(move |s: &mut State| {
                s.nav.invalidate();
                let set = if s.nav.activity || !s.nav.query.text.trim().is_empty() {
                    &mut s.nav.filter_collapsed
                } else {
                    &mut s.nav.expanded
                };
                if !set.remove(&id) {
                    set.insert(id);
                }
            }),
        );
    }
    if c.meta.unread {
        line = line.child(
            el().key("unread")
                .size(6., 6.)
                .radius(3.)
                .fill(Color::srgba(0x96d6ffff))
                .help("未读"),
        );
    }
    line = line.child(
        row()
            .h_full()
            .center_y()
            .grow(1.)
            .shrink()
            .min_w(0.)
            .child(
                label(
                    title,
                    if child { 12.5 } else { 13. },
                    if c.meta.unread {
                        680.
                    } else if selected {
                        590.
                    } else {
                        470.
                    },
                )
                .color(if child && !selected && !c.meta.unread {
                    Color::WHITE.alpha(0.76)
                } else {
                    Color::WHITE
                })
                .shrink()
                .truncate(),
            )
            .key(format!("chat-{id}"))
            .on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx)),
    );
    if c.meta.thread.is_some() && s.has_draft(c) {
        line = line.child(draft_tag().on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx)));
    }
    if crate::git::is_worktree(s, id) {
        line = line.child(
            label("WT", 11., 600.)
                .key("worktree")
                .help("独立 Git 工作区"),
        );
    }
    if let Some(indicator) = status(c) {
        line = line.child(indicator.key("status"));
    }
    let time = relative(c.meta.updated, now_secs);
    line = line.child(
        el().key("recency")
            .size(34., 28.)
            .center()
            .child(
                label(time, 11., 460.)
                    .color(muted().alpha(0.80))
                    .group_opacity(1., 0.),
            )
            .child(
                icon_button(&ic::OUTLINE_DOTS, "对话操作")
                    .key(format!("chat-menu-{id}"))
                    .size(28., 26.)
                    .absolute(3., 1.)
                    .group_opacity(0., 1.)
                    .on_press(move |s: &mut State| menu::chat(s, id)),
            ),
    );
    Tip::Thread(id).bind(slot.child(line))
}
fn entry(s: &State, item: &Entry, now_secs: i64) -> El {
    match item {
        Entry::Heading(name) => row()
            .px(9.)
            .h(item.height())
            .center_y()
            .child(label(*name, 12., 540.).color(muted())),
        Entry::Group(key, name, count, draft) => group(s, key, name, *count, *draft),
        Entry::Chat(id, depth, base, children, height) => {
            chat(s, *id, *depth, *base, *children, *height, now_secs)
        }
        Entry::More if s.nav.archived => button(if s.nav.sessions.loading {
            "加载中…"
        } else if s.nav.sessions.retry {
            "重试加载归档"
        } else {
            "加载更多归档"
        })
        .on_press(|s: &mut State| sync::archives(s, false)),
        Entry::More => button(if s.sessions.loading {
            "加载中…"
        } else {
            "加载更多对话"
        })
        .on_press(State::threads),
    }
}
pub(super) fn view(s: &State) -> El {
    let rows = entries(s).clone();
    let keys = rows.clone();
    let heights = rows.clone();
    let now_secs = now();
    scroll(
        col()
            .key("history")
            .grow(1.)
            .shrink()
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .clip_fade(0., 8., 0., 8.)
            .child(
                col()
                    .w_full()
                    .key("nav-rows")
                    .virtual_rows(
                        rows.len(),
                        ROW,
                        move |_: &State, i| keys[i].key().into(),
                        move |s: &State, i| entry(s, &rows[i], now_secs),
                    )
                    .virtual_rows_version(s.nav.rows_version)
                    .virtual_row_heights(move |_: &State, i| heights[i].height())
                    .virtual_row_heights_version(s.nav.rows_version),
            ),
    )
}
