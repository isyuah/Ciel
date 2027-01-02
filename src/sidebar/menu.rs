use super::{Group, Request, Sort, catalog, export, rename, send, sync, view::scroll};
use crate::ChatId;
use crate::{Menu, shell::open_folder};
use crate::{
    State,
    type_filter::{self, TypeFilter},
    ui::*,
};
use rune::{
    Align, El, FileDialogOptions, Icon, KeyEvent, ScrollSpec, Side, TextEdit, Tx, col, icon, row,
};
use rune_theme_opencode::icons as ic;
use serde_json::json;
use std::path::PathBuf;

const FILTER_KEY: &str = "sidebar-menu-filter";

#[derive(Default)]
pub(super) struct ProjectForm {
    draft: Option<ChatId>,
    pub(super) project_id: Option<String>,
    pub(super) name: TextEdit,
    pub(super) roots: Vec<PathBuf>,
}

#[derive(Default)]
pub(super) struct Panel {
    anchor: String,
    page: Page,
    name: TextEdit,
    pub(super) project: ProjectForm,
    filter: TypeFilter,
}

impl Panel {
    pub(super) fn targets_chat(&self, id: ChatId) -> bool {
        matches!(self.page,
            Page::Chat(chat) | Page::Projects(chat) | Page::Sections(chat)
            | Page::Tasks(tasks::Page::Move(chat) | tasks::Page::Name(tasks::Owner::Chat(chat)))
            | Page::Edit(Edit::Create(Some(chat))) | Page::Confirm(Removal::Chat(chat))
            if chat == id
        )
    }
}

#[derive(Default)]
enum Page {
    #[default]
    Sort,
    Chat(ChatId),
    Group(Group),
    Projects(ChatId),
    Sections(ChatId),
    Workspace,
    NewChat,
    ProjectForm,
    Tasks(tasks::Page),
    Edit(Edit),
    Confirm(Removal),
}

#[derive(Clone)]
enum Edit {
    Create(Option<ChatId>),
    Rename(Group),
}

#[derive(Clone)]
enum Removal {
    Chat(ChatId),
    Draft(ChatId),
    Group(Group),
}

fn show(s: &mut State, page: Page) {
    s.tip = None;
    s.nav.menu.filter.reset();
    s.nav.menu.page = page;
    s.menu = Some(Menu::Sidebar);
}

pub fn menu_filter_composing(s: &State) -> bool {
    if let Some(browser) = &s.nav.browser
        && browser.query.is_composing()
    {
        return true;
    }
    if s.menu != Some(Menu::Sidebar) {
        return false;
    }
    match s.nav.menu.page {
        Page::Projects(_) | Page::Sections(_) | Page::Workspace | Page::NewChat => {
            s.nav.menu.filter.is_composing()
        }
        Page::ProjectForm => s.nav.menu.project.name.is_composing(),
        Page::Edit(_) | Page::Tasks(_) => s.nav.menu.name.is_composing(),
        _ => false,
    }
}

pub fn clear_menu_filter(s: &mut State, tx: &mut Tx) -> bool {
    if s.menu.is_none() && !s.settings && super::tasks::cancel_inline_edit(s, tx) {
        return true;
    }
    if s.menu.is_none() && !s.settings && s.nav.tasks.choosing {
        super::tasks::finish_selection(s);
        return true;
    }
    if s.menu.is_none() && s.nav.docked().is_some() && tx.focused() == Some("project-search") {
        super::browser::back(s, tx);
        tx.focus("prompt", false);
        return true;
    }
    if s.menu == Some(Menu::Sidebar)
        && matches!(
            s.nav.menu.page,
            Page::Projects(_) | Page::Sections(_) | Page::Workspace | Page::NewChat
        )
        && s.nav.menu.filter.clear()
    {
        tx.focus(FILTER_KEY, false);
        return true;
    }
    false
}

pub(super) fn new_chat_options() -> El {
    icon_button(&ic::CHEVRON_DOWN, "选择新聊天的项目或工作树")
        .size(21., 30.)
        .key("new-chat-options")
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.nav.menu.anchor = "new-chat-options".into();
            show(s, Page::NewChat);
            tx.focus(FILTER_KEY, false);
        })
}

pub(crate) fn choosing_workspace(s: &State) -> bool {
    s.menu == Some(Menu::Sidebar) && matches!(s.nav.menu.page, Page::Workspace)
}

pub fn pick_workspace(s: &mut State, anchor: &str, tx: &mut Tx) {
    if let Some(reason) = s.directory_blocker(s.sessions.active) {
        return s.toast(reason);
    }
    if !s.current().workspace.loose || s.current().meta.thread.is_some() {
        s.git.refresh = true;
        tx.request_poll();
    }
    s.nav.menu.anchor = anchor.into();
    show(s, Page::Workspace);
    tx.focus(FILTER_KEY, false);
}

pub(super) fn chat(s: &mut State, id: ChatId) {
    s.nav.menu.anchor = format!("chat-{id}");
    show(s, Page::Chat(id));
}

pub fn context(s: &mut State, id: ChatId) {
    s.nav.menu.anchor = "chat-title".into();
    show(s, Page::Chat(id));
}

pub(super) fn group(s: &mut State, group: Group) {
    if matches!(&group, Group::Section(id) if id == catalog::PINNED) {
        return;
    }
    s.nav.menu.anchor = format!("nav-{group:?}");
    show(s, Page::Group(group));
}

pub(super) fn sort(s: &mut State) {
    s.nav.menu.anchor = "nav-sort".into();
    show(s, Page::Sort);
}

pub(super) fn new_section(s: &mut State, tx: &mut Tx) {
    s.nav.menu.anchor = "new-section".into();
    edit(s, Edit::Create(None), "", tx);
}

pub(super) fn new_project(s: &mut State, anchor: &str, tx: &mut Tx) {
    s.nav.menu.anchor = anchor.into();
    s.nav.menu.project = ProjectForm::default();
    show(s, Page::ProjectForm);
    tx.focus("project-form-name", false);
}

fn edit_project_roots(s: &mut State, id: &str, tx: &mut Tx) {
    let Some(project) = s.nav.catalog.project(id) else {
        return;
    };
    let mut name = TextEdit::new(&project.name);
    name.set_selection(0, name.text.len());
    s.nav.menu.project = ProjectForm {
        draft: None,
        project_id: Some(project.id.clone()),
        name,
        roots: project.roots.iter().map(|r| r.path.clone()).collect(),
    };
    show(s, Page::ProjectForm);
    tx.focus("project-form-name", false);
}

fn command(symbol: &'static Icon, title: &str, run: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    action(symbol, title, false).on_press(move |s: &mut State, tx: &mut Tx| {
        s.menu = None;
        run(s, tx);
    })
}

mod assignment;
mod confirmation;
mod conversation;
mod groups;
mod project_form;
pub(super) mod tasks;
mod workspace;

use assignment::*;
use confirmation::*;
use conversation::conversation;
use groups::{edit, editor, group_menu, group_name, reorder};
#[cfg(test)]
pub(super) use project_form::append_project_root;
use project_form::project_form;
use workspace::*;
fn user(s: &State) -> El {
    popup("user", Side::Top, Align::Start, 292.)
        .child(crate::account::menu_header(s))
        .child(divider())
        .child(
            action(&ic::STATUS, "账户与用量", false)
                .key("account")
                .on_press(State::open_account),
        )
        .child(
            action(&ic::SETTINGS_GEAR, "设置", false)
                .key("preferences")
                .on_press(State::toggle_settings),
        )
        .child(
            action(&ic::EDIT_SMALL_2, "编辑个人资料", false).on_press(|s: &mut State| {
                s.panel.tab = crate::config::Tab::Account;
                s.toggle_settings();
            }),
        )
}

pub fn menu(s: &State, m: Menu) -> El {
    if m == Menu::User {
        return user(s);
    }
    let panel = &s.nav.menu;
    let body = match &panel.page {
        Page::Sort => sorting(s),
        Page::Chat(id) => conversation(s, *id),
        Page::Group(key) => group_menu(s, key),
        Page::Projects(id) => projects(s, *id),
        Page::Sections(id) => sections(s, *id),
        Page::Workspace | Page::NewChat => workspaces(s),
        Page::ProjectForm => project_form(s),
        Page::Tasks(page) => tasks::view(s, page),
        Page::Edit(edit) => editor(s, edit),
        Page::Confirm(target) => confirm(s, target),
    };
    let form_width = matches!(panel.page, Page::ProjectForm);
    let (side, align, width) = match panel.anchor.as_str() {
        "new-chat-options" => (Side::Bottom, Align::Start, 304.),
        "task-owner" | "task-link-existing" => (Side::Bottom, Align::Start, 316.),
        "welcome-project" => (
            Side::Bottom,
            Align::Center,
            if form_width { 360. } else { 304. },
        ),
        "task-page-menu" | "task-page-later" | "task-page-finish" => (
            if panel.anchor == "task-page-menu" {
                Side::Bottom
            } else {
                Side::Top
            },
            Align::End,
            254.,
        ),
        "chat-title" | "chat-project" => (
            Side::Bottom,
            Align::Start,
            if form_width {
                360.
            } else if matches!(panel.page, Page::Workspace) {
                304.
            } else {
                254.
            },
        ),
        _ => (
            Side::Right,
            Align::Start,
            if form_width { 360. } else { 254. },
        ),
    };
    let width = if matches!(panel.page, Page::Workspace) {
        410.
    } else {
        width
    };
    let mut pop = popup(&panel.anchor, side, align, width);
    match &panel.page {
        Page::Projects(_) => {
            let total = s.nav.catalog.projects.len();
            let matched = filtered_projects(s).len();
            pop = pop.child(type_filter::bar(
                &panel.filter,
                FILTER_KEY,
                "筛选项目",
                matched,
                total,
                |s| &mut s.nav.menu.filter.query,
                filter_changed,
                filter_key,
                clear_filter_click,
            ));
        }
        Page::Workspace | Page::NewChat => {
            let all = workspace_options(s);
            let matched = filtered_workspaces(s, &all).len();
            pop = pop.child(type_filter::bar(
                &panel.filter,
                FILTER_KEY,
                "筛选项目或路径",
                matched,
                all.len(),
                |s| &mut s.nav.menu.filter.query,
                filter_changed,
                filter_key,
                clear_filter_click,
            ));
        }
        Page::Sections(_) => {
            let total = s
                .nav
                .catalog
                .sections
                .iter()
                .filter(|sec| sec.id != catalog::PINNED)
                .count();
            let matched = filtered_sections(s).len();
            pop = pop.child(type_filter::bar(
                &panel.filter,
                FILTER_KEY,
                "筛选分组",
                matched,
                total,
                |s| &mut s.nav.menu.filter.query,
                filter_changed,
                filter_key,
                clear_filter_click,
            ));
        }
        _ => {}
    }
    let body = body.w_full().shrink().min_h(0.);
    let body = match panel.page {
        Page::Chat(_) => body,
        Page::Projects(_) | Page::Sections(_) | Page::Workspace | Page::NewChat => body.max_h(404.),
        _ => body.max_h(444.),
    };
    pop.child(scroll(body.scroll(ScrollSpec::default())))
}

fn sorting(s: &State) -> El {
    let mut list = col();
    for (sort, name, key) in [
        (Sort::Position, "手动排序", "sort-position"),
        (Sort::Recent, "最近活动", "sort-recent"),
        (Sort::Name, "按名称排序", "sort-name"),
    ] {
        list = list.child(
            action(&ic::SELECTOR, name, s.nav.sort == sort)
                .key(key)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.menu = None;
                    super::set_sort(s, sort);
                    tx.scroll_to_y("history", 0.);
                }),
        );
    }
    list
}

fn directory(list: El, path: PathBuf) -> El {
    let copy = path.to_string_lossy().into_owned();
    list.child(command(
        &ic::FOLDER,
        "打开所在文件夹",
        move |s, tx| {
            if let Err(error) = tx.open_path(&path) {
                s.notices.report(error.to_string());
            }
        },
    ))
    .child(command(&ic::COPY, "复制路径", move |s, tx| {
        tx.copy(copy.clone());
        s.toast("已复制路径");
    }))
}

fn back(id: ChatId) -> El {
    col().child(command(
        &ic::ARROW_LEFT,
        "返回对话操作",
        move |s, _| show(s, Page::Chat(id)),
    ))
}

fn clear_filter_click(s: &mut State, tx: &mut Tx) {
    s.nav.menu.filter.reset();
    tx.focus(FILTER_KEY, false);
}

fn filter_changed(s: &mut State, tx: &mut Tx) {
    s.nav.menu.filter.cursor = 0;
    let key = match s.nav.menu.page {
        Page::Projects(_) => "project-list",
        Page::Sections(_) => "section-list",
        Page::Workspace | Page::NewChat => "workspace-list",
        _ => return,
    };
    tx.scroll_to_y(key, 0.);
}

fn filter_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    match s.nav.menu.page {
        Page::Projects(id) => {
            let matches = filtered_projects(s);
            match s.nav.menu.filter.handle_key(key, matches.len()) {
                type_filter::FilterAction::Move(idx) => {
                    let project = &s.nav.catalog.projects[matches[idx]];
                    tx.scroll_key_to(format!("move-project-{}", project.id), 0.5);
                }
                type_filter::FilterAction::Pick(idx) => {
                    let target = s.nav.catalog.projects[matches[idx]].id.clone();
                    let current = s.sessions[id].workspace.project_id.as_deref();
                    s.menu = None;
                    if current != Some(target.as_str()) {
                        sync::assign(s, id, &target);
                    }
                }
                type_filter::FilterAction::Unhandled => return false,
            }
            true
        }
        Page::Sections(id) => {
            let matches = filtered_sections(s);
            match s.nav.menu.filter.handle_key(key, matches.len()) {
                type_filter::FilterAction::Move(idx) => {
                    let section = &s.nav.catalog.sections[matches[idx]];
                    tx.scroll_key_to(format!("move-section-{}", section.id), 0.5);
                }
                type_filter::FilterAction::Pick(idx) => {
                    let target = s.nav.catalog.sections[matches[idx]].id.clone();
                    let current = s.sessions[id].workspace.section["id"].as_str();
                    s.menu = None;
                    if current != Some(target.as_str()) {
                        catalog::move_thread(s, id, Some(target), None);
                    }
                }
                type_filter::FilterAction::Unhandled => return false,
            }
            true
        }
        Page::Workspace | Page::NewChat => {
            let options = workspace_options(s);
            let matches = filtered_workspaces(s, &options);
            match s.nav.menu.filter.handle_key(key, matches.len()) {
                type_filter::FilterAction::Move(idx) => {
                    tx.scroll_key_to(options[matches[idx]].key.clone(), 0.5);
                }
                type_filter::FilterAction::Pick(idx) => {
                    let path = options[matches[idx]].path.clone();
                    s.menu = None;
                    choose_workspace(s, path, tx);
                }
                type_filter::FilterAction::Unhandled => return false,
            }
            true
        }
        _ => false,
    }
}

fn close(s: &mut State) {
    s.menu = None;
}
