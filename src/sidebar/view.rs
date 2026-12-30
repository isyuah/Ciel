use super::{
    Navigation, collapse_all_groups, collapsible_groups, expand_all_groups, listing, menu, rows,
    sync,
};
use crate::{Menu, shell::open_folder};
use crate::{State, ui::*};
use rune::{Color, Cursor, El, Phase, SurfaceFit, TextEdit, Tx, col, el, icon, row, tok::motion};
use rune_kit::{ScrollBar, ScrollBarStyle};
use rune_theme_opencode::icons as ic;

pub(super) fn scroll(viewport: El) -> El {
    viewport.scroll_bar_styled(ScrollBarStyle::menu_scroll(
        Color::WHITE.alpha(0.24),
        Color::WHITE.alpha(0.46),
    ))
}

pub fn width(s: &State) -> f32 {
    s.prefs.sidebar_width.clamp(210., 420.)
}

pub fn frame(s: &State) -> El {
    let pane = col()
        .key("sidebar")
        .w(if s.sidebar || s.settings {
            width(s)
        } else {
            0.
        })
        .h_full()
        .clip_x()
        .radius(18.)
        .continuous_corners();
    sidebar_surface(
        s,
        if s.nav.resizing {
            pane
        } else {
            pane.frame_motion(motion::SNAPPY)
        },
    )
}
pub(super) fn draft_tag() -> El {
    el().key("draft")
        .h(19.)
        .px(6.)
        .center()
        .radius(7.)
        .fill(accent().alpha(0.13))
        .child(label("草稿", 11., 560.).color(accent()))
}

fn resize_handle() -> El {
    el().key("sidebar-resize")
        .pin(None, Some(12.), Some(0.), Some(12.))
        .w(6.)
        .cursor(Cursor::ResizeColumn)
        .radius(3.)
        .hover_fill(Color::WHITE.alpha(0.18))
        .on_drag(|s: &mut State, drag, _| {
            if drag.phase == Phase::Down {
                drag.data = width(s);
                s.nav.resizing = true;
            }
            s.prefs.sidebar_width = if drag.escaped || drag.cancelled {
                drag.data
            } else {
                (drag.data + drag.dx).clamp(210., 420.)
            };
            if drag.phase == Phase::Up {
                s.nav.resizing = false;
                if s.prefs.sidebar_width != drag.data {
                    s.save_prefs();
                }
            }
        })
}

fn global(s: &mut State) {
    s.global_search(s.nav.query.text.trim().to_owned());
}

fn clear_filter(s: &mut State, tx: &mut Tx) {
    s.nav.invalidate();
    s.nav.filter_collapsed.clear();
    s.nav.query = TextEdit::new("");
    tx.scroll_to_y("history", 0.);
    tx.focus("search-threads", false);
}

fn filter(nav: &Navigation) -> El {
    let mut filter = row().w_full().center_y().mt(5.).child(
        search(&nav.query, "search-threads", "搜索对话 · Enter 全文检索")
            .pr(if nav.query.text.is_empty() { 32. } else { 58. })
            .on_submit(|s: &mut State, _: &mut Tx| {
                if !s.nav.query.is_composing() {
                    global(s)
                }
            })
            .on_edit(|s: &mut State| &mut s.nav.query)
            .on_input_change(|s: &mut State, tx| {
                s.nav.invalidate();
                s.nav.filter_collapsed.clear();
                tx.scroll_to_y("history", 0.);
            })
            .on_input_key(|s: &mut State, key, tx| {
                if key.key == rune::Key::Escape && !s.nav.query.is_composing() {
                    clear_filter(s, tx);
                    return true;
                }
                false
            }),
    );
    if !nav.query.text.is_empty() {
        filter = filter.child(
            icon_button(&ic::CLOSE_SMALL, "清空搜索")
                .key("clear-threads")
                .size(26., 26.)
                .pin(None, Some(5.), Some(30.), None)
                .on_press(clear_filter),
        );
    }

    filter.child(
        icon_button(&ic::MAGNIFYING_GLASS, "全文搜索")
            .key("global-search")
            .size(25., 26.)
            .pin(None, Some(5.), Some(4.), None)
            .on_press(global),
    )
}

fn header(s: &State) -> El {
    let mut activity = icon_button(&ic::SLIDERS, "仅显示活动、未读、待处理及出错的对话")
        .key("activity")
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.nav.invalidate();
            if s.nav.activity {
                s.nav.activity = false;
                s.nav.activity_keep = None;
            } else {
                s.nav.activity = true;
                s.nav.activity_keep = listing::is_active(s.current()).then_some(s.sessions.active);
            }
            s.nav.archived = false;
            tx.scroll_to_y("history", 0.);
        });
    if s.nav.activity {
        activity = activity.fill(Color::WHITE.alpha(0.22));
    }
    row()
        .h(39.)
        .center_y()
        .pl(7.)
        .child(brand(s, 29.))
        .child(label(" Ciel", 21., 680.).grow(1.))
        .child(activity)
        .child(
            icon_button(&ic::MAGNIFYING_GLASS, "命令面板  Ctrl+K")
                .key("search")
                .on_press(State::toggle_palette),
        )
}

fn project_actions() -> El {
    row()
        .center_y()
        .gap(3.)
        .child(
            action(&ic::FOLDER_ADD_LEFT, "打开项目", false)
                .grow(1.)
                .on_press(open_folder),
        )
        .child(
            icon_button(&ic::PLUS_SMALL, "新建多目录项目")
                .key("new-multi-project")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    menu::new_project(s, "new-multi-project", tx)
                }),
        )
}

fn group_actions(s: &State) -> El {
    let nav = &s.nav;
    let mut groups = collapsible_groups(s).peekable();
    let has_groups = groups.peek().is_some();
    let all_closed = has_groups && groups.all(|group| nav.closed.contains(&group));
    let can_fold_all =
        has_groups && !nav.archived && !nav.activity && nav.query.text.trim().is_empty();
    row()
        .center_y()
        .gap(3.)
        .child(
            action(&ic::ARCHIVE, "已归档", nav.archived)
                .key("archives")
                .grow(1.)
                .on_press(sync::toggle_archives),
        )
        .child(
            icon_button(
                if all_closed {
                    &ic::EXPAND
                } else {
                    &ic::COLLAPSE
                },
                if all_closed {
                    "全部展开"
                } else {
                    "全部折叠"
                },
            )
            .key("nav-toggle-folds")
            .disabled(!can_fold_all)
            .on_press(if all_closed {
                expand_all_groups
            } else {
                collapse_all_groups
            }),
        )
        .child(
            icon_button(&ic::GRID_PLUS, "新建分组")
                .key("new-section")
                .on_press(menu::new_section),
        )
        .child(
            icon_button(&ic::SELECTOR, "项目与分组排序")
                .key("nav-sort")
                .on_press(menu::sort),
        )
}

fn user_menu(s: &State) -> El {
    let mut avatar = el()
        .size(27., 27.)
        .radius(14.)
        .clip_rounded(14.)
        .fill(Color::WHITE.alpha(0.17))
        .center();
    if s.prefs.avatar.is_empty() {
        avatar = avatar.child(label(
            s.prefs
                .name()
                .chars()
                .next()
                .unwrap()
                .to_uppercase()
                .to_string(),
            14.,
            650.,
        ));
    } else {
        avatar = avatar.pixels_fit(
            s.cache
                .as_ref()
                .unwrap()
                .file_scaled(&s.prefs.avatar, 64., 1.)
                .pixels(),
            SurfaceFit::Fill,
        );
    }
    row()
        .key("user")
        .h(39.)
        .center_y()
        .gap(9.)
        .px(8.)
        .radius(11.)
        .hover_fill(Color::WHITE.alpha(0.13))
        .motion(motion::SNAPPY)
        .child(avatar)
        .child(
            label(s.prefs.name(), 14., 570.)
                .grow(1.)
                .shrink()
                .truncate(),
        )
        .child(icon(&ic::OUTLINE_DOTS, 16.).color(muted()))
        .on_press(|s: &mut State| s.menu = Some(Menu::User))
}

pub fn view(s: &State) -> El {
    if !s.sidebar {
        return frame(s);
    }
    let mut new_chat = action(&ic::NEW_SESSION, "新聊天", false);
    if listing::listing(s).loose_draft {
        new_chat = new_chat.child(el().grow(1.)).child(draft_tag());
    }
    let nav = &s.nav;
    let mut content = col()
        .w(width(s))
        .h_full()
        .padding(9.)
        .gap(3.)
        .child(header(s))
        .child(new_chat.key("new-chat").on_press(State::new_chat))
        .child(
            action(&ic::EXTENSIONS, "插件", false)
                .key("plugins")
                .on_press(State::open_plugins),
        )
        .child(project_actions())
        .child(filter(nav))
        .child(group_actions(s));
    if nav.activity {
        content = content.child(
            action(&ic::SLIDERS, "返回全部对话", true)
                .key("activity-exit")
                .child(el().grow(1.))
                .child(badge("活动", Tone::Accent).h(19.).px(6.))
                .on_press(|s: &mut State| s.nav.clear_activity()),
        );
    }
    content = content.child(rows::view(s));
    if let Some((id, _)) = nav.undo {
        content = content.child(
            row()
                .center_y()
                .px(6.)
                .child(label("已归档", 13., 500.).grow(1.))
                .child(
                    button("撤销")
                        .key("undo-archive")
                        .on_press(move |s: &mut State| sync::archive(s, id, false)),
                ),
        );
    }
    frame(s)
        .child(
            content
                .child(el().h(1.).w_full().fill(Color::WHITE.alpha(0.11)))
                .child(user_menu(s)),
        )
        .child(resize_handle())
}
