use super::{
    Group, ROW,
    activity::Status,
    browser::{self, Scope},
    catalog, drag,
    listing::*,
    menu, now, paging,
    rename::{begin_rename, rename},
    sync,
    view::{draft_tag, scroll},
};
use crate::ChatId;
use crate::{State, chat::Chat, tooltip::Tip, ui::*};
use rune::{Color, El, ScrollSpec, Tx, col, el, icon, row, tok::motion};
use rune_theme_opencode::icons as ic;
use std::rc::Rc;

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
    let local_day = |seconds| {
        chrono::DateTime::from_timestamp(seconds, 0)
            .map(|dt| dt.with_timezone(&chrono::Local).date_naive())
    };
    let (Some(date), Some(today)) = (local_day(updated), local_day(now)) else {
        return String::new();
    };
    match today.signed_duration_since(date).num_days() {
        0 => format!("{}h", elapsed / 3600),
        1 => "昨天".into(),
        _ => date.format("%-m/%-d").to_string(),
    }
}
fn group(s: &State, key: &Group, name: &str, count: usize) -> El {
    let flyout = s.prefs.project_flyout;
    let closed = flyout || (s.nav.closed.contains(key) && s.nav.query.text.trim().is_empty());
    let target = key.clone();
    let mut label_area = row()
        .key(match key {
            Group::Project(id) => format!("folder-{id}"),
            Group::Section(id) => format!("section-{id}"),
        })
        .h_full()
        .role("button")
        .label(name.to_owned())
        .focusable(true)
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
            if flyout {
                browser::open(s, Scope::Group(target.clone()), tx);
            } else {
                super::toggle_group(s, &target, tx);
            }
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
    if s.nav
        .browser
        .as_ref()
        .is_some_and(|b| matches!(&b.scope, Scope::Group(active) if active == key))
    {
        line = line.fill(Color::WHITE.alpha(0.13));
    }
    let dir = match key {
        Group::Project(id) => s
            .nav
            .catalog
            .project(id)
            .and_then(|p| p.roots.first())
            .map(|root| root.path.clone()),
        Group::Section(_) => None,
    };
    if !flyout && let Some(dir) = &dir {
        label_area =
            Tip::Project(dir.clone()).bind(label_area.key(format!("nav-{}", dir.display())));
    }
    if let Group::Project(id) = key
        && s.nav.sort == super::Sort::Position
        && s.rpc.ready
        && !s.nav.filtering()
    {
        let item = drag::Item::Project(id.clone());
        label_area = item.source(label_area, name);
        line = item.target(s, line);
    }
    line = line.child(label_area);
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

fn status(c: &Chat, detailed: bool) -> Option<El> {
    let (title, symbol, ink) = if c
        .turn_state
        .approvals
        .front()
        .is_some_and(|a| a.is_question())
        || c.meta.status == "waitingOnUserInput"
    {
        ("等待输入", &ic::HELP, Tone::Warning.ink())
    } else if c.waiting() {
        ("等待审批", &ic::SHIELD, Tone::Warning.ink())
    } else if c.turn_state.failed || c.meta.status == "systemError" {
        ("出错", &ic::WARNING, Tone::Danger.ink())
    } else if c.busy() || c.history.loading || c.meta.status == "active" {
        let (title, _) = Status::Running.style();
        return Some(Status::Running.icon(14.).color(accent()).help(title));
    } else if c.meta.subagent && c.meta.status == "idle" {
        ("已完成", &ic::CHECK, Tone::Success.ink())
    } else if (!detailed && show_branch(c)) || c.turn_state.has_diff {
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
    Some(icon(symbol, 14.).color(ink).help(title.to_owned()))
}
fn show_branch(c: &Chat) -> bool {
    !matches!(
        c.workspace.branch.as_str(),
        "" | "main" | "master" | "HEAD" | "trunk"
    )
}

fn details(s: &State, id: ChatId, title: &str) -> El {
    let c = &s.sessions[id];
    let project = catalog::project_name(s, id);
    let mut info = row().key("chat-details").w_full().center_y().gap(6.);
    let branch = show_branch(c);
    let detail = if branch {
        c.workspace.branch.clone()
    } else {
        c.prompt_preview()
    };
    if !project.is_empty() {
        info = info.child(
            label(&project, 11., 530.)
                .key("project-tag")
                .max_w(95.)
                .truncate()
                .color(muted()),
        );
    }
    if (detail.is_empty() || detail == title) && !project.is_empty() {
        return info;
    }
    if branch {
        info = info.child(icon(&ic::BRANCH, 12.).key("branch").color(muted()));
    }
    let subtitle = if detail.is_empty() || detail == title {
        "未归属对话"
    } else {
        &detail
    };
    info.child(
        label(subtitle, 11., 460.)
            .key("detail")
            .w(0.)
            .grow(1.)
            .min_w(0.)
            .truncate()
            .color(muted().alpha(0.8)),
    )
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
    let detailed = super::detailed(s, child);
    let floating = s.nav.flyout_open();
    let recent = !s.prefs.project_view && !s.nav.archived;
    let by_visit = recent && s.prefs.recent_by_visit;
    let preview = s
        .nav
        .browser
        .as_ref()
        .is_some_and(|b| (floating || b.query.focused) && b.selected(s) == Some(id));
    let indent = |n: usize| 8. + base as f32 * 14. + (n - base) as f32 * 20.;
    let limit = base + ((super::width(s) - 164.) / 20.) as usize;
    let visible_depth = depth.min(limit);
    let c = &s.sessions[id];
    if s.nav.rename == Some(id) {
        return el().w_full().h(height).child(rename(s, id));
    }
    let selected = preview
        || s.nav.classic.cursor == Some(id)
        || s.nav
            .classic
            .selection
            .as_ref()
            .map_or(id == s.sessions.active && !s.stress && !floating, |ids| {
                ids.contains(&id)
            });
    let title = if c.meta.thread.is_none() {
        s.local_title(id)
    } else if c.meta.subagent && !c.meta.nickname.is_empty() {
        c.meta.nickname.clone()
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
        .h(if detailed {
            super::DETAILED_ROW - 3.
        } else {
            ROW - 3.
        })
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
    if let Some(selection) = &s.nav.classic.selection {
        line = line.child(
            crate::ui::toggle(
                selection.contains(&id),
                child || c.meta.thread.is_none() || c.busy() || c.waiting(),
            )
            .key(format!("choose-{id}"))
            .label("选择对话")
            .on_press(move |s: &mut State| {
                super::classic::toggle(s, id);
            }),
        );
    }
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
                let set = if s.nav.filtering() {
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
            icon(&ic::NOTIFICATIONS, 13.)
                .key("unread")
                .color(accent())
                .help("未读"),
        );
    }
    let subtitle = detailed.then(|| details(s, id, &title));
    let mut title_area = col()
        .h_full()
        .justify_center()
        .gap(3.)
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
        .children(subtitle)
        .key(format!("chat-{id}"))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if super::classic::toggle(s, id) {
                return;
            }
            if by_visit {
                let visit = s.visit_order(id);
                s.nav.held_visits.entry(id).or_insert(visit);
            }
            s.select(id, tx);
        });
    if !floating && c.meta.thread.is_some() && s.nav.classic.selection.is_none() {
        title_area =
            title_area.on_double_press(move |s: &mut State, tx: &mut Tx| begin_rename(s, id, tx));
    }
    if !child
        && !s.nav.archived
        && !s.nav.filtering()
        && s.rpc.ready
        && c.meta.thread.is_some()
        && s.nav.classic.selection.is_none()
        && let Some(item) = drag::Item::for_thread(s, id)
    {
        title_area = item.source(title_area, &c.title());
        line = item.target(s, line);
    }
    line = line.child(title_area);
    if child && !c.meta.agent_role.is_empty() {
        line = line.child(
            label(&c.meta.agent_role, 11., 460.)
                .key("agent-role")
                .max_w(60.)
                .truncate()
                .color(muted()),
        );
    }
    if s.has_draft(c) {
        line = line.child(draft_tag().on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx)));
    }
    if crate::git::is_worktree(s, id) {
        line = line.child(
            badge("WT", Tone::Neutral)
                .key("worktree")
                .h(19.)
                .px(5.)
                .help("独立 Git 工作区"),
        );
    }
    if let Some(indicator) = status(c, detailed) {
        line = line.child(indicator.key("status"));
    }
    let tag = if recent && !child && !detailed {
        catalog::project_name(s, id)
    } else {
        String::new()
    };
    if !tag.is_empty() {
        line = line.child(
            label(tag, 11., 500.)
                .key("project-tag")
                .max_w((super::width(s) * 0.24).min(86.))
                .truncate()
                .color(muted().alpha(0.8)),
        );
    }
    let time = if by_visit {
        s.visited_at(id).unwrap_or(c.meta.updated)
    } else {
        c.meta.updated
    };
    let show_time = detailed || !recent || floating || super::width(s) >= 300.;
    line = line.child(
        el().key("recency")
            .size(if show_time { 34. } else { 24. }, 28.)
            .center()
            .children(show_time.then(|| {
                label(relative(time, now_secs), 11., 460.)
                    .color(muted().alpha(0.80))
                    .group_opacity(1., 0.)
            }))
            .child(
                icon_button(&ic::OUTLINE_DOTS, "对话操作")
                    .key(format!("chat-menu-{id}"))
                    .size(24., 26.)
                    .absolute(if show_time { 5. } else { 0. }, 1.)
                    .group_opacity(0., 1.)
                    .on_press(move |s: &mut State| menu::chat(s, id)),
            ),
    );
    let slot = slot.child(line);
    if floating {
        slot
    } else {
        Tip::Thread(id).bind(slot)
    }
}
fn entry(s: &State, item: &Entry, index: usize, now_secs: i64) -> El {
    match item {
        Entry::Heading(name) => row()
            .px(9.)
            .h(item.height())
            .center_y()
            .child(label(*name, 12., 540.).color(muted())),
        Entry::Group(key, name, count) => group(s, key, name, *count),
        Entry::Chat(id, depth, base, children, height) => {
            let id = *id;
            let row = chat(s, id, *depth, *base, *children, *height, now_secs);
            if s.nav.flyout_open() {
                row.on_pointer_move_local(move |s: &mut State, _, tx| {
                    browser::hover(s, index, id, tx)
                })
            } else {
                row
            }
        }
        Entry::Browse(scope) => {
            let text = match scope {
                Scope::Group(_) => "查看全部会话",
                Scope::Pinned => "置顶",
                Scope::Loose => "未归属对话",
            };
            let target = scope.clone();
            ghost(text)
                .h(32.)
                .pl(if matches!(scope, Scope::Group(_)) {
                    22.
                } else {
                    9.
                })
                .child(el().grow(1.))
                .child(icon(&ic::CHEVRON_RIGHT, 14.).color(muted()))
                .on_press(move |s: &mut State, tx: &mut Tx| browser::open(s, target.clone(), tx))
        }
        // A loading footer may be the only row before the first page arrives.
        // Anchoring to it would scroll past the entire new page.
        Entry::ProjectPage => ghost(s.nav.browser.as_ref().unwrap().pages.label())
            .no_scroll_anchor()
            .disabled(!s.rpc.ready)
            .on_press(browser::pages::load),
        Entry::More if s.nav.archived => ghost(if s.nav.sessions.loading {
            "加载中…"
        } else if s.nav.sessions.retry {
            "重试加载归档"
        } else {
            "加载更多归档"
        })
        .no_scroll_anchor()
        .disabled(s.nav.sessions.loading || !s.rpc.ready)
        .on_press(|s: &mut State| sync::archives(s, false)),
        Entry::More => paging::more_threads(s),
    }
}
pub(super) fn view(s: &State) -> El {
    list(s, entries(s).clone(), false).on_hover_change(|s: &mut State, inside, _| {
        if !inside && !s.nav.held_visits.is_empty() {
            s.nav.held_visits.clear();
            s.nav.invalidate();
        }
    })
}

pub(super) fn list(s: &State, rows: Rc<Vec<Entry>>, floating: bool) -> El {
    let keys = rows.clone();
    let heights = rows.clone();
    let now_secs = now();
    scroll(
        col()
            .key(if floating {
                "browser-history"
            } else {
                "history"
            })
            .grow(1.)
            .shrink()
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .on_scroll_offset_state(move |s: &mut State, pos, tx| {
                if let Some(browser) = &s.nav.browser
                    && floating == s.nav.flyout_open()
                {
                    if browser.query.text.is_empty() {
                        s.nav
                            .project_scroll
                            .insert(browser.scope.clone(), pos.offset[1]);
                    }
                } else if !floating && !s.nav.archived {
                    if s.prefs.project_view {
                        s.nav.directory_scroll = pos.offset[1];
                    } else {
                        s.nav.recent_scroll = pos.offset[1];
                    }
                }
                if floating == s.nav.flyout_open() {
                    paging::scrolled(s, pos, tx);
                } else {
                    tx.live_only();
                }
            })
            .clip_fade(0., 8., 0., 8.)
            .child(
                col()
                    .w_full()
                    .key(if floating { "browser-rows" } else { "nav-rows" })
                    .virtual_rows(
                        rows.len(),
                        ROW,
                        move |_: &State, i| keys[i].key().into(),
                        move |s: &State, i| entry(s, &rows[i], i, now_secs),
                    )
                    .virtual_rows_version(s.nav.rows_version)
                    .virtual_row_heights(move |_: &State, i| heights[i].height())
                    .virtual_row_heights_version(s.nav.rows_version),
            ),
    )
}
