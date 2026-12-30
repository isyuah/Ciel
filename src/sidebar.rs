use crate::ChatId;
use crate::{Menu, shell::open_folder};
mod catalog;
mod export;
mod listing;
mod menu;
mod rename;
mod rows;

mod sync;
#[cfg(test)]
mod tests;

pub use catalog::{
    open, pinned, project_id, project_name, resolve_project, reveal_project, same_path,
    server_pins, toggle_pin,
};
pub use export::export;
pub use menu::{clear_menu_filter, context, menu, menu_filter_composing, pick_workspace};
pub use sync::{
    Request, disconnect, failed, mark_read, notify, ready, receipt, receipts, response, selected,
};

use crate::{State, ui::*};
use rune::{Color, Cursor, El, Phase, SurfaceFit, TextEdit, Tx, col, el, icon, row, tok::motion};
use rune_kit::{ScrollBar, ScrollBarStyle};
use rune_theme_opencode::icons as ic;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub struct Navigation {
    pub query: TextEdit,
    rows: std::cell::OnceCell<listing::Listing>,
    rows_version: u64,
    activity: bool,
    activity_keep: Option<ChatId>,
    archived: bool,
    sort: Sort,
    closed: HashSet<Group>,
    expanded: HashSet<ChatId>,
    filter_collapsed: HashSet<ChatId>,
    folds: HashMap<Group, Fold>,
    catalog: catalog::Catalog,
    sessions: sync::Sessions,
    exports: HashMap<ChatId, export::Export>,
    menu: menu::Panel,
    rename: Option<ChatId>,
    name: TextEdit,
    undo: Option<(ChatId, Option<f64>)>,
    open_dir: Option<PathBuf>,
    resizing: bool,
    minute: i64,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Group {
    Project(String),
    Section(String),
}
impl Group {
    fn storage_key(&self) -> String {
        match self {
            Self::Project(id) => format!("project:{id}"),
            Self::Section(id) => format!("section:{id}"),
        }
    }
    fn from_storage_key(raw: &str) -> Option<Self> {
        if let Some(id) = raw.strip_prefix("project:").filter(|s| !s.is_empty()) {
            Some(Self::Project(id.to_owned()))
        } else if let Some(id) = raw.strip_prefix("section:").filter(|s| !s.is_empty()) {
            Some(Self::Section(id.to_owned()))
        } else {
            None
        }
    }
}

pub fn restore_closed(s: &mut State) {
    s.nav.closed = s
        .prefs
        .closed_groups
        .iter()
        .filter_map(|raw| Group::from_storage_key(raw))
        .collect();
    s.nav.folds.clear();
    s.nav.invalidate();
}

fn persist_closed(s: &mut State) {
    let next: HashSet<String> = s.nav.closed.iter().map(Group::storage_key).collect();
    if s.prefs.closed_groups != next {
        s.prefs.closed_groups = next;
        s.save_prefs();
    }
}

fn collapsible_groups(s: &State) -> Vec<Group> {
    let mut groups =
        Vec::with_capacity(s.nav.catalog.projects.len() + s.nav.catalog.sections.len());
    for section in &s.nav.catalog.sections {
        if section.id != catalog::PINNED {
            groups.push(Group::Section(section.id.clone()));
        }
    }
    for project in &s.nav.catalog.projects {
        groups.push(Group::Project(project.id.clone()));
    }
    groups
}

pub fn has_collapsible_groups(s: &State) -> bool {
    !collapsible_groups(s).is_empty()
}

fn toggle_group(s: &mut State, path: &Group, tx: &mut Tx) {
    s.nav.toggle(path, tx);
    persist_closed(s);
}

fn set_all_groups(s: &mut State, collapse: bool, tx: &mut Tx) {
    let groups = collapsible_groups(s);
    if groups.is_empty() {
        return;
    }
    let clock = tx.clock();
    let mut changed = false;
    for group in groups {
        let updated = if collapse {
            s.nav.closed.insert(group.clone())
        } else {
            s.nav.closed.remove(&group)
        };
        if updated {
            let to = if collapse { 0. } else { 1. };
            let from = s.nav.folds.get(&group).map_or(1. - to, |f| f.progress);
            s.nav.folds.insert(
                group,
                Fold {
                    start: clock,
                    from,
                    to,
                    progress: from,
                },
            );
            changed = true;
        }
    }
    if changed {
        s.nav.invalidate();
        tx.request_poll();
        persist_closed(s);
    }
}

pub fn collapse_all_groups(s: &mut State, tx: &mut Tx) {
    s.tip = None;
    set_all_groups(s, true, tx);
}

pub fn expand_all_groups(s: &mut State, tx: &mut Tx) {
    s.tip = None;
    set_all_groups(s, false, tx);
}

fn toggle_all_groups(s: &mut State, tx: &mut Tx) {
    s.tip = None;
    let groups = collapsible_groups(s);
    let all_closed = !groups.is_empty() && groups.iter().all(|g| s.nav.closed.contains(g));
    set_all_groups(s, !all_closed, tx);
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Sort {
    #[default]
    Position,
    Recent,
    Name,
}

fn send(s: &mut State, req: Request, params: Value) {
    s.request(crate::rpc::Request::Sidebar(req), params);
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let clock = tx.clock();
    let mut changed = s.nav.tick(clock, tx);
    if s.sidebar && !s.settings && !s.sessions.threads.is_empty() {
        let seconds = now();
        let minute = seconds / 60;
        changed |= minute != s.nav.minute;
        s.nav.minute = minute;
        tx.wake_at(clock + (60 - seconds % 60) as f64);
    }
    if let Some((_, end)) = &mut s.nav.undo {
        let deadline = *end.get_or_insert(clock + 6.);
        if clock >= deadline {
            s.nav.undo = None;
            changed = true;
        } else {
            tx.wake_at(deadline);
        }
    }
    if let Some(dir) = s.nav.open_dir.take() {
        catalog::new_chat(s, dir, tx);
        changed = true;
    }
    sync::poll(s, tx) || changed
}

const ROW: f32 = 36.;
struct Fold {
    start: f64,
    from: f32,
    to: f32,
    progress: f32,
}
impl Navigation {
    pub fn invalidate(&mut self) {
        if self.rows.take().is_some() {
            self.rows_version += 1;
        }
    }
    pub fn activity_changed(&mut self) {
        if self.activity {
            self.invalidate();
        }
    }
    pub fn keep_active(&mut self, id: ChatId) {
        if self.activity && self.activity_keep != Some(id) {
            self.activity_keep = Some(id);
            self.invalidate();
        }
    }
    pub(super) fn clear_activity(&mut self) {
        self.activity = false;
        self.activity_keep = None;
        self.invalidate();
    }
    fn toggle(&mut self, path: &Group, tx: &mut Tx) {
        self.invalidate();
        let opening = self.closed.remove(path);
        if !opening {
            self.closed.insert(path.clone());
        }
        let to = if opening { 1. } else { 0. };
        let from = self.folds.get(path).map_or(1. - to, |f| f.progress);
        self.folds.insert(
            path.clone(),
            Fold {
                start: tx.clock(),
                from,
                to,
                progress: from,
            },
        );
        tx.request_poll();
    }
    fn tick(&mut self, now: f64, tx: &mut Tx) -> bool {
        if self.folds.is_empty() {
            return false;
        }
        self.invalidate();
        self.folds.retain(|_, fold| {
            let t = ((now - fold.start) as f32 / 0.24).clamp(0., 1.);
            fold.progress = fold.from + (fold.to - fold.from) * t * t * (3. - 2. * t);
            t < 1.
        });
        if !self.folds.is_empty() {
            tx.request_poll();
        }
        true
    }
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
fn draft_tag() -> El {
    el().h(19.)
        .px(6.)
        .center()
        .radius(7.)
        .fill(accent().alpha(0.13))
        .child(label("草稿", 11., 560.).color(accent()))
}

fn scroll(viewport: El) -> El {
    viewport.scroll_bar_styled(ScrollBarStyle::menu_scroll(
        Color::WHITE.alpha(0.24),
        Color::WHITE.alpha(0.46),
    ))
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

pub fn draft_edited(s: &mut State) {
    if s.current().meta.thread.is_none()
        && let Some(list) = s.nav.rows.get()
        && list.drafts.contains(&s.sessions.active) != s.has_draft(s.current())
    {
        s.nav.invalidate();
    }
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
    if nav.activity {
        activity = activity.fill(Color::WHITE.alpha(0.22));
    }
    let groups = collapsible_groups(s);
    let all_closed = !groups.is_empty() && groups.iter().all(|g| nav.closed.contains(g));
    let can_fold_all =
        !groups.is_empty() && !nav.archived && !nav.activity && nav.query.text.trim().is_empty();
    let mut content = col()
        .w(width(s))
        .h_full()
        .padding(9.)
        .gap(3.)
        .child(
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
                ),
        )
        .child(new_chat.key("new-chat").on_press(State::new_chat))
        .child(
            action(&ic::EXTENSIONS, "插件", false)
                .key("plugins")
                .on_press(State::open_plugins),
        )
        .child(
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
                ),
        )
        .child(filter(nav))
        .child(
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
                    .on_press(toggle_all_groups),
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
                ),
        );
    if nav.activity {
        content = content.child(
            action(&ic::SLIDERS, "返回全部对话", true)
                .key("activity-exit")
                .child(el().grow(1.))
                .child(badge("活动", Tone::Accent).h(19.).px(6.))
                .on_press(|s: &mut State| s.nav.clear_activity()),
        );
    }
    let list = rows::view(s);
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
    content = content.child(list);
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
                .child(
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
                        .on_press(|s: &mut State| s.menu = Some(Menu::User)),
                ),
        )
        .child(resize_handle())
}
