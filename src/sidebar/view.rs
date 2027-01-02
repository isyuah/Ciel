use super::{
    activity, browser, collapse_all_groups, expand_all_groups, group_fold_state, menu, rows, sync,
    tasks,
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
        .w(if s.sidebar_visible() || s.settings {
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
    badge("草稿", Tone::Accent).key("draft").h(19.).px(6.)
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

pub(crate) fn filter_changed(s: &mut State, tx: &mut Tx) {
    s.nav.tasks.cursor.clear();
    s.nav.classic.cursor = None;
    if let Some(selection) = &mut s.nav.classic.selection {
        selection.clear();
    }
    s.nav.invalidate();
    s.nav.filter_collapsed.clear();
    tx.scroll_to_y("history", 0.);
}

fn clear_filter(s: &mut State, tx: &mut Tx) {
    s.nav.query = TextEdit::new("");
    filter_changed(s, tx);
    tx.focus("search-threads", false);
}

pub(super) fn filter_input(s: &State, field: El, trailing: f32) -> El {
    let nav = &s.nav;
    let task_mode = s.prefs.tasks.enabled && !nav.archived;
    let mut filter = row().w_full().center_y().child(
        field
            .pr(trailing + if nav.query.text.is_empty() { 0. } else { 24. })
            .help(if task_mode {
                "Tab / Shift+Tab 切换状态组，↑↓ 选择，Enter 打开选中项，Shift+Enter 全文搜索"
            } else {
                "↑↓ 选择会话，Enter 打开选中项，Shift+Enter 全文搜索"
            })
            .on_submit(|s: &mut State, _: &mut Tx| {
                if !s.nav.query.is_composing() {
                    global(s)
                }
            })
            .on_edit(|s: &mut State| &mut s.nav.query)
            .on_input_change(filter_changed)
            .on_focus_change(|s: &mut State, focused, _| {
                if !focused {
                    s.nav.tasks.cursor.clear();
                    s.nav.classic.cursor = None;
                }
            })
            .on_input_key(move |s: &mut State, key, tx| {
                if s.nav.query.is_composing() {
                    return false;
                }
                if key.key == rune::Key::Escape {
                    clear_filter(s, tx);
                    return true;
                }
                if task_mode {
                    !s.nav.query.text.trim().is_empty() && tasks::navigate(s, key, tx)
                } else {
                    super::classic::navigate(s, key, tx)
                }
            }),
    );
    if !nav.query.text.is_empty() {
        filter = filter.child(
            icon_button(&ic::CLOSE_SMALL, "清空搜索")
                .key("clear-threads")
                .size(26., 26.)
                .pin(None, Some(5.), Some(trailing - 4.), None)
                .on_press(clear_filter),
        );
    }
    filter
}

pub(super) fn palette_button() -> El {
    let open_palette = shortcut_text("Ctrl+K");
    let open_commands = shortcut_text("Ctrl+Shift+P");
    row()
        .key("search")
        .h(26.)
        .px(4.)
        .center()
        .radius(7.)
        .role("button")
        .focusable(true)
        .label("综合搜索")
        .hover_fill(Color::WHITE.alpha(0.08))
        .press_scale(0.96)
        .motion(motion::SNAPPY)
        .help(format!(
            "综合搜索（{open_palette}），查找命令（{open_commands}）"
        ))
        .child(keycap("Ctrl+K"))
        .on_press(|s: &mut State, tx: &mut Tx| s.toggle_palette(false, tx))
}

pub(super) fn mode_toggle(s: &State) -> El {
    let task_mode = s.prefs.tasks.enabled;
    icon_button(
        if task_mode {
            &ic::SPEECH_BUBBLE
        } else {
            &ic::CHECKLIST
        },
        if task_mode {
            "切换为经典视图"
        } else {
            "切换为任务视图"
        },
    )
    .key("sidebar-mode-toggle")
    .size(28., 28.)
    .on_press(|s: &mut State, tx: &mut Tx| {
        tasks::set_task_mode(s, usize::from(!s.prefs.tasks.enabled), tx);
    })
}

fn filter(s: &State) -> El {
    filter_input(
        s,
        search(&s.nav.query, "search-threads", "搜索会话或项目"),
        64.,
    )
    .mt(5.)
    .child(palette_button().pin(None, Some(5.), Some(5.), None))
}

fn header(s: &State) -> El {
    let new_chat = action(&ic::NEW_SESSION, "新聊天", false).px(7.).gap(6.);
    row()
        .key("sidebar-header")
        .h(39.)
        .center_y()
        .gap(2.)
        .pl(5.)
        .child(
            row()
                .key("sidebar-brand")
                .center_y()
                .gap(6.)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .child(brand(s, 27.))
                .child(label("Ciel", 20., 670.).shrink().truncate()),
        )
        .child(mode_toggle(s))
        .child(
            new_chat
                .key("new-chat")
                .help(shortcut_help("新聊天", "Ctrl+N"))
                .on_press(State::new_here),
        )
        .child(menu::new_chat_options())
}

fn switch(s: &mut State, index: usize, tx: &mut Tx) {
    if s.prefs.project_view == (index == 1) && !s.nav.archived {
        return;
    }
    s.nav.classic = Default::default();
    s.prefs.project_view = index == 1;
    s.nav.held_visits.clear();
    s.nav.archived = false;
    s.nav.browser = None;
    s.nav.filter_collapsed.clear();
    s.nav.invalidate();
    s.tip = None;
    let offset = if s.prefs.project_view {
        s.nav.directory_scroll
    } else {
        s.nav.recent_scroll
    };
    tx.scroll_to_instant("history", 0., offset);
    s.save_prefs();
}

fn tabs(s: &State) -> El {
    let mut bar = row().key("sidebar-tabs").w_full().gap(7.).center_y().mt(4.);
    if s.nav.archived {
        bar = bar.child(
            action(&ic::ARROW_LEFT, "已归档", true)
                .key("close-archives")
                .grow(1.)
                .help("返回会话列表")
                .on_press(sync::toggle_archives),
        );
    } else {
        let control = segments(
            "sidebar-views",
            &["最近", "项目"],
            usize::from(s.prefs.project_view),
            width(s) - 122.,
        )
        .as_tabs()
        .segment_key(0, "nav-recent")
        .segment_key(1, "nav-projects")
        .on_pick(switch);
        bar = bar.child(segmented(control));
    }
    bar.child(
        icon_button(&ic::BULLET_LIST, "批量操作")
            .key("classic-batch")
            .size(26., 26.)
            .on_press(|s: &mut State| {
                let selection = &mut s.nav.classic.selection;
                *selection = if selection.is_some() {
                    None
                } else {
                    Some(Default::default())
                };
            }),
    )
    .child(activity::button(s))
}

fn project_actions(s: &State) -> El {
    let (has_groups, all_closed) = group_fold_state(s);
    let fold = icon_button(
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
    .size(26., 28.)
    .disabled(!has_groups || !s.nav.query.text.trim().is_empty())
    .on_press(if all_closed {
        expand_all_groups
    } else {
        collapse_all_groups
    });
    row()
        .key("project-actions")
        .center_y()
        .gap(2.)
        .child(
            action(&ic::FOLDER_ADD_LEFT, "打开项目", false)
                .key("open-project")
                .px(4.)
                .gap(4.)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .on_press(open_folder),
        )
        .children((!s.prefs.project_flyout).then_some(fold))
        .child(
            icon_button(&ic::GRID_PLUS, "新建分组")
                .key("new-section")
                .size(26., 28.)
                .on_press(menu::new_section),
        )
        .child(
            icon_button(&ic::SELECTOR, "项目与分组排序")
                .key("nav-sort")
                .size(26., 28.)
                .on_press(menu::sort),
        )
        .child(
            icon_button(&ic::PLUS_SMALL, "新建多目录项目")
                .key("new-multi-project")
                .size(26., 28.)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    menu::new_project(s, "new-multi-project", tx)
                }),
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
        .on_press(|s: &mut State| s.menu = Some(Menu::User))
        .grow(1.)
        .shrink()
        .min_w(0.)
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .child(label(s.prefs.name(), 14., 570.).w_full().truncate())
                .children(crate::account::sidebar_quota(s)),
        )
        .child(icon(&ic::OUTLINE_DOTS, 16.).color(muted()))
}

pub fn view(s: &State) -> El {
    if !s.sidebar_visible() {
        return frame(s);
    }
    let nav = &s.nav;
    let mut content = col().w(width(s)).h_full().padding(9.).gap(4.);
    let task_mode = s.prefs.tasks.enabled && !nav.archived;
    if task_mode {
        content = super::tasks::content(s, content);
    } else if let Some(project) = nav.docked() {
        content = content.child(browser::header(s, project));
    } else {
        content = content
            .child(header(s))
            .child(filter(s).key("sidebar-filter"))
            .child(tabs(s));
        if nav.classic.selection.is_some() {
            content = content.child(super::classic::actions(s));
        }
        if s.prefs.project_view && !nav.archived {
            content = content.child(project_actions(s));
        }
    }
    if !task_mode {
        content = content.child(rows::view(s));
    }
    if let Some((id, _)) = nav.undo {
        content = content.child(
            row()
                .key("archive-undo")
                .center_y()
                .px(6.)
                .child(label("已归档", 13., 500.).grow(1.))
                .child(
                    ghost("撤销")
                        .key("undo-archive")
                        .on_press(move |s: &mut State| sync::archive(s, id, false)),
                ),
        );
    }
    frame(s)
        .child(
            content.child(divider().key("sidebar-divider")).child(
                row()
                    .key("sidebar-footer")
                    .w_full()
                    .gap(3.)
                    .center_y()
                    .child(user_menu(s))
                    .child(
                        icon_button(&ic::EXTENSIONS, "插件")
                            .key("plugins")
                            .on_press(State::open_plugins),
                    )
                    .child(
                        icon_button(&ic::ARCHIVE, "已归档")
                            .key("archives")
                            .on_press(sync::toggle_archives),
                    ),
            ),
        )
        .child(resize_handle())
}
