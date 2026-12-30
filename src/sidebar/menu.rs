use super::{Group, Request, Sort, catalog, export, rows, scroll, send, sync};
use crate::{Menu, shell::open_folder};
use crate::{
    State,
    type_filter::{self, TypeFilter},
    ui::*,
};
use rune::{
    Align, Color, El, FileDialogOptions, Icon, KeyEvent, ScrollSpec, Side, TextEdit, Tx, col, icon,
    row,
};
use rune_theme_opencode::icons as ic;
use serde_json::json;
use std::path::PathBuf;

const FILTER_KEY: &str = "sidebar-menu-filter";

#[derive(Default)]
pub(super) struct ProjectForm {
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

#[derive(Default)]
enum Page {
    #[default]
    Sort,
    Chat(usize),
    Group(Group),
    Projects(usize),
    Sections(usize),
    Workspace,
    ProjectForm,
    Edit(Edit),
    Confirm(Removal),
}

#[derive(Clone)]
enum Edit {
    Create(Option<usize>),
    Rename(Group),
}

#[derive(Clone)]
enum Removal {
    Chat(usize),
    Draft(usize),
    Group(Group),
}

fn show(s: &mut State, page: Page) {
    s.tip = None;
    s.nav.menu.filter.reset();
    s.nav.menu.page = page;
    s.menu = Some(Menu::Sidebar);
}

pub fn menu_filter_composing(s: &State) -> bool {
    if s.menu != Some(Menu::Sidebar) {
        return false;
    }
    match s.nav.menu.page {
        Page::Projects(_) | Page::Sections(_) | Page::Workspace => s.nav.menu.filter.is_composing(),
        Page::ProjectForm => s.nav.menu.project.name.is_composing(),
        Page::Edit(_) => s.nav.menu.name.is_composing(),
        _ => false,
    }
}

pub fn clear_menu_filter(s: &mut State, tx: &mut Tx) -> bool {
    if s.menu == Some(Menu::Sidebar)
        && matches!(
            s.nav.menu.page,
            Page::Projects(_) | Page::Sections(_) | Page::Workspace
        )
        && s.nav.menu.filter.clear()
    {
        tx.focus(FILTER_KEY, false);
        return true;
    }
    false
}

pub fn pick_workspace(s: &mut State, anchor: &str, tx: &mut Tx) {
    s.nav.menu.anchor = anchor.into();
    show(s, Page::Workspace);
    tx.focus(FILTER_KEY, false);
}

pub(super) fn chat(s: &mut State, id: usize) {
    s.nav.menu.anchor = format!("chat-{id}");
    show(s, Page::Chat(id));
}

pub fn context(s: &mut State, id: usize) {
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
                s.panel.tab = crate::config::Tab::Profile;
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
        Page::Workspace => workspaces(s),
        Page::ProjectForm => project_form(s),
        Page::Edit(edit) => editor(s, edit),
        Page::Confirm(target) => confirm(s, target),
    };
    let form_width = matches!(panel.page, Page::ProjectForm);
    let (side, align, width) = match panel.anchor.as_str() {
        "welcome-project" => (
            Side::Bottom,
            Align::Center,
            if form_width { 360. } else { 304. },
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
        Page::Workspace => {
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
    let max_h = if matches!(
        panel.page,
        Page::Projects(_) | Page::Sections(_) | Page::Workspace
    ) {
        404.
    } else {
        444.
    };
    pop.child(scroll(
        body.w_full()
            .shrink()
            .min_h(0.)
            .max_h(max_h)
            .scroll(ScrollSpec::default()),
    ))
}

fn sorting(s: &State) -> El {
    let mut list = col();
    for (sort, name) in [
        (Sort::Position, "手动排序"),
        (Sort::Recent, "最近活动"),
        (Sort::Name, "按名称排序"),
    ] {
        list = list.child(action(&ic::SELECTOR, name, s.nav.sort == sort).on_press(
            move |s: &mut State, tx: &mut Tx| {
                s.menu = None;
                s.nav.invalidate();
                s.nav.sort = sort;
                tx.scroll_to_y("history", 0.);
            },
        ));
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

fn conversation(s: &State, id: usize) -> El {
    let c = &s.chats[id];
    let mut list = col().key("chat-actions");
    if id != s.active {
        list = list.child(command(&ic::SPEECH_BUBBLE, "打开对话", move |s, tx| {
            s.select(id, tx)
        }));
    }
    if !c.project.as_os_str().is_empty() {
        list = directory(list, c.project.clone());
    }
    if c.thread.is_none() {
        if !c.busy() && s.has_draft(c) {
            list = list.child(remove("清除草稿", Removal::Draft(id)));
        }
        return list;
    };
    let pinned = catalog::pinned(s, id);
    let unread = c.unread;
    let archived = c.archived;
    let running = c.busy() || c.waiting() || c.status == "active";
    if running && !c.stopping {
        list = list.child(command(&ic::STOP, "停止生成", move |s, _| {
            sync::stop(s, id)
        }));
    }
    if !archived {
        list = list.child(command(
            &ic::STATUS,
            if pinned {
                "取消置顶"
            } else {
                "置顶对话"
            },
            move |s, _| catalog::toggle_pin(s, id),
        ));
    }
    list = list
        .child(command(&ic::PENCIL_LINE, "重命名", move |s, tx| {
            rows::begin_rename(s, id, tx)
        }))
        .child(command(
            &ic::SPEECH_BUBBLE,
            if unread {
                "标为已读"
            } else {
                "标为未读"
            },
            move |s, _| sync::mark(s, id, !unread),
        ))
        .child(
            command(&ic::FOLDER, "移动到项目…", move |s, tx| {
                show(s, Page::Projects(id));
                tx.focus(FILTER_KEY, false);
            })
            .key("move-to-project"),
        )
        .child(command(
            &ic::BULLET_LIST,
            "移动到分组…",
            move |s, tx| {
                show(s, Page::Sections(id));
                tx.focus(FILTER_KEY, false);
            },
        ))
        .child(command(&ic::COPY, "复制会话 ID", move |s, tx| {
            tx.copy(s.chats[id].thread.clone().unwrap());
            s.toast("已复制会话 ID");
        }))
        .child(command(&ic::DOWNLOAD, "导出 Markdown", move |s, tx| {
            export(s, id, tx)
        }));
    if !running {
        list = list
            .child(command(
                &ic::ARCHIVE,
                if archived {
                    "取消归档"
                } else {
                    "归档对话"
                },
                move |s, _| sync::archive(s, id, !archived),
            ))
            .child(remove("删除对话", Removal::Chat(id)));
    }
    list
}

fn back(id: usize) -> El {
    col().child(command(
        &ic::ARROW_LEFT,
        "返回对话操作",
        move |s, _| show(s, Page::Chat(id)),
    ))
}

fn filtered_projects(s: &State) -> Vec<usize> {
    let filter = &s.nav.menu.filter;
    s.nav
        .catalog
        .projects
        .iter()
        .enumerate()
        .filter(|(_, project)| {
            let roots: Vec<String> = project
                .roots
                .iter()
                .map(|r| r.path.to_string_lossy().into_owned())
                .collect();
            let mut fields: Vec<&str> = Vec::with_capacity(roots.len() + 1);
            fields.push(project.name.as_str());
            for root in &roots {
                fields.push(root.as_str());
            }
            filter.matches(&fields)
        })
        .map(|(i, _)| i)
        .collect()
}

fn filtered_sections(s: &State) -> Vec<usize> {
    let filter = &s.nav.menu.filter;
    s.nav
        .catalog
        .sections
        .iter()
        .enumerate()
        .filter(|(_, section)| section.id != catalog::PINNED && filter.matches(&[&section.name]))
        .map(|(i, _)| i)
        .collect()
}

fn clear_filter_click(s: &mut State, tx: &mut Tx) {
    s.nav.menu.filter.reset();
    tx.focus(FILTER_KEY, false);
}

struct WorkspaceOption {
    key: String,
    name: String,
    detail: Option<String>,
    path: PathBuf,
}

fn workspace_options(s: &State) -> Vec<WorkspaceOption> {
    let mut options = Vec::new();
    for project in &s.nav.catalog.projects {
        let multi = project.roots.len() > 1;
        let qualifier = s.nav.catalog.qualifiers.get(&project.id);
        for (idx, root) in project.roots.iter().enumerate() {
            if root.path.as_os_str().is_empty() {
                continue;
            }
            let detail = if multi {
                Some(
                    root.path
                        .file_name()
                        .unwrap_or(root.path.as_os_str())
                        .to_string_lossy()
                        .into_owned(),
                )
            } else {
                qualifier.cloned()
            };
            options.push(WorkspaceOption {
                key: format!("pick-workspace-{}-{idx}", project.id),
                name: project.name.clone(),
                detail,
                path: root.path.clone(),
            });
        }
    }
    options
}

fn filtered_workspaces(s: &State, options: &[WorkspaceOption]) -> Vec<usize> {
    let filter = &s.nav.menu.filter;
    options
        .iter()
        .enumerate()
        .filter(|(_, option)| {
            let path = option.path.to_string_lossy();
            let mut fields: Vec<&str> = Vec::with_capacity(3);
            fields.push(&option.name);
            if let Some(detail) = &option.detail {
                fields.push(detail);
            }
            fields.push(&path);
            filter.matches(&fields)
        })
        .map(|(i, _)| i)
        .collect()
}

fn filter_changed(s: &mut State, tx: &mut Tx) {
    s.nav.menu.filter.cursor = 0;
    let key = match s.nav.menu.page {
        Page::Projects(_) => "project-list",
        Page::Sections(_) => "section-list",
        Page::Workspace => "workspace-list",
        _ => return,
    };
    tx.scroll_to_y(key, 0.);
}

fn filter_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    match s.nav.menu.page {
        Page::Projects(id) => {
            let matches = filtered_projects(s);
            let mut picked = None;
            let mut moved = None;
            let handled = type_filter::handle_key(
                &mut s.nav.menu.filter,
                key,
                matches.len(),
                |idx| moved = Some(idx),
                |idx| picked = Some(idx),
            );
            if let Some(idx) = moved {
                let project = &s.nav.catalog.projects[matches[idx]];
                tx.scroll_key_to(format!("move-project-{}", project.id), 0.5);
            }
            if let Some(idx) = picked {
                let target = s.nav.catalog.projects[matches[idx]].id.clone();
                let current = s.chats[id].project_id.as_deref();
                s.menu = None;
                if current != Some(target.as_str()) {
                    sync::assign(s, id, &target);
                }
            }
            handled
        }
        Page::Sections(id) => {
            let matches = filtered_sections(s);
            let mut picked = None;
            let mut moved = None;
            let handled = type_filter::handle_key(
                &mut s.nav.menu.filter,
                key,
                matches.len(),
                |idx| moved = Some(idx),
                |idx| picked = Some(idx),
            );
            if let Some(idx) = moved {
                let section = &s.nav.catalog.sections[matches[idx]];
                tx.scroll_key_to(format!("move-section-{}", section.id), 0.5);
            }
            if let Some(idx) = picked {
                let target = s.nav.catalog.sections[matches[idx]].id.clone();
                let current = s.chats[id].section["id"].as_str();
                s.menu = None;
                if current != Some(target.as_str()) {
                    catalog::move_thread(s, id, Some(target), None);
                }
            }
            handled
        }
        Page::Workspace => {
            let options = workspace_options(s);
            let matches = filtered_workspaces(s, &options);
            let mut picked = None;
            let mut moved = None;
            let handled = type_filter::handle_key(
                &mut s.nav.menu.filter,
                key,
                matches.len(),
                |idx| moved = Some(idx),
                |idx| picked = Some(idx),
            );
            if let Some(idx) = moved {
                tx.scroll_key_to(options[matches[idx]].key.clone(), 0.5);
            }
            if let Some(idx) = picked {
                let path = options[matches[idx]].path.clone();
                s.menu = None;
                s.switch_workspace(path, false, tx);
            }
            handled
        }
        _ => false,
    }
}

fn workspaces(s: &State) -> El {
    let c = s.current();
    let active = s.nav.menu.filter.active();
    let options = workspace_options(s);
    let matches = filtered_workspaces(s, &options);
    let highlighted = s.nav.menu.filter.highlighted(matches.len());
    let mut list = col().key("workspace-list");
    if matches.is_empty() {
        if active {
            return list.child(type_filter::empty("没有匹配的项目"));
        }
        list = list.child(
            label("暂无已打开的项目", 12., 480.)
                .color(muted())
                .px(11.)
                .py(7.),
        );
    } else {
        for (pos, idx) in matches.into_iter().enumerate() {
            let option = &options[idx];
            let selected = !c.loose && catalog::same_path(&c.project, &option.path);
            let path = option.path.clone();
            let help = path.to_string_lossy().into_owned();
            let mut item = action(&ic::FOLDER, &option.name, selected)
                .key(option.key.clone())
                .help(help)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.menu = None;
                    s.switch_workspace(path.clone(), false, tx);
                });
            if let Some(detail) = &option.detail {
                item = item
                    .child(rune::el().grow(1.))
                    .child(label(detail, 11.5, 480.).color(muted()).shrink().truncate());
            }
            if highlighted == Some(pos) {
                item = item.fill(accent().alpha(0.16));
            }
            list = list.child(item);
        }
    }
    if !active {
        list = list
            .child(divider())
            .child(
                action(&ic::NEW_SESSION, "无项目（主目录）", c.loose)
                    .key("pick-workspace-loose")
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        s.menu = None;
                        let home =
                            std::env::home_dir().unwrap_or_else(|| s.current().project.clone());
                        s.switch_workspace(home, true, tx);
                    }),
            )
            .child(
                action(&ic::FOLDER_ADD_LEFT, "选择其他文件夹…", false)
                    .key("pick-workspace-browse")
                    .on_press(open_folder),
            )
            .child(
                action(&ic::GRID_PLUS, "新建多目录项目…", false)
                    .key("pick-workspace-new-multi")
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        let anchor = s.nav.menu.anchor.clone();
                        new_project(s, &anchor, tx);
                    }),
            );
    }
    list
}

fn projects(s: &State, id: usize) -> El {
    let current = s.chats[id].project_id.as_deref();
    let active = s.nav.menu.filter.active();
    let matches = filtered_projects(s);
    let highlighted = s.nav.menu.filter.highlighted(matches.len());
    let mut list = if active {
        col().key("project-list")
    } else {
        back(id).key("project-list")
    };
    if !active && current.is_some() {
        list = list.child(command(&ic::MINUS, "移出项目", move |s, _| {
            sync::assign(s, id, "")
        }));
    }
    if matches.is_empty() && active {
        return list.child(type_filter::empty("没有匹配的项目"));
    }
    for (pos, idx) in matches.into_iter().enumerate() {
        let project = &s.nav.catalog.projects[idx];
        let key = project.id.clone();
        let selected = current == Some(&key);
        let mut item = action(&ic::FOLDER, &project.name, selected)
            .key(format!("move-project-{}", project.id))
            .on_press(move |s: &mut State| {
                s.menu = None;
                if !selected {
                    sync::assign(s, id, &key);
                }
            });
        if highlighted == Some(pos) {
            item = item.fill(accent().alpha(0.16));
        }
        list = list.child(item);
    }
    if !active {
        list = list.child(action(&ic::FOLDER_ADD_LEFT, "打开项目…", false).on_press(open_folder));
    }
    list
}

fn sections(s: &State, id: usize) -> El {
    let current = s.chats[id].section["id"].as_str();
    let active = s.nav.menu.filter.active();
    let matches = filtered_sections(s);
    let highlighted = s.nav.menu.filter.highlighted(matches.len());
    let mut list = if active {
        col().key("section-list")
    } else {
        back(id).key("section-list").child(command(
            &ic::GRID_PLUS,
            "新建分组并移入",
            move |s, tx| edit(s, Edit::Create(Some(id)), "", tx),
        ))
    };
    if !active && let Some(section) = current {
        list = list.child(command(&ic::MINUS, "移出分组", move |s, _| {
            catalog::move_thread(s, id, None, None)
        }));
        let positions = &s.nav.catalog.positions;
        let mut members: Vec<_> = s
            .chats
            .iter()
            .filter(|c| !c.archived && !c.deleted && c.section["id"] == section)
            .filter_map(|c| c.thread.as_ref())
            .filter(|key| positions.contains_key(*key))
            .collect();
        members.sort_unstable_by_key(|key| positions[*key]);
        if let Some(index) = members
            .iter()
            .position(|key| Some(*key) == s.chats[id].thread.as_ref())
        {
            list = reorder(list, &members, index, move |s, before| {
                let section = s.chats[id].section["id"].as_str().map(str::to_owned);
                catalog::move_thread(s, id, section, before);
            });
        }
    }
    if matches.is_empty() && active {
        return list.child(type_filter::empty("没有匹配的分组"));
    }
    for (pos, idx) in matches.into_iter().enumerate() {
        let section = &s.nav.catalog.sections[idx];
        let key = section.id.clone();
        let selected = current == Some(&key);
        let mut item = action(&ic::BULLET_LIST, &section.name, selected)
            .key(format!("move-section-{}", section.id))
            .on_press(move |s: &mut State| {
                s.menu = None;
                if !selected {
                    catalog::move_thread(s, id, Some(key.clone()), None);
                }
            });
        if highlighted == Some(pos) {
            item = item.fill(accent().alpha(0.16));
        }
        list = list.child(item);
    }
    list
}

// Both move APIs insert before a stable ID. Moving down skips the next sibling.
fn reorder(
    mut list: El,
    ids: &[&String],
    index: usize,
    apply: impl Fn(&mut State, Option<String>) + Clone + 'static,
) -> El {
    if index > 0 {
        let before = ids[index - 1].clone();
        let up = apply.clone();
        list = list.child(command(&ic::ARROW_UP, "上移", move |s, _| {
            up(s, Some(before.clone()))
        }));
    }
    if index + 1 < ids.len() {
        let before = ids.get(index + 2).map(|id| (*id).clone());
        list = list.child(command(&ic::CHEVRON_DOWN, "下移", move |s, _| {
            apply(s, before.clone())
        }));
    }
    list
}

fn group_name<'a>(s: &'a State, key: &Group) -> Option<&'a str> {
    match key {
        Group::Project(id) => s.nav.catalog.project(id).map(|p| p.name.as_str()),
        Group::Section(id) => s
            .nav
            .catalog
            .section(id)
            .map(|section| section.name.as_str()),
    }
}

fn group_menu(s: &State, key: &Group) -> El {
    let Some(name) = group_name(s, key) else {
        return button("分组已移除").on_press(close);
    };
    let mut list = col().key("group-actions");
    let (rename, delete) = match key {
        Group::Project(id) => {
            let project = s.nav.catalog.project(id).unwrap();
            for root in &project.roots {
                let dir = root.path.clone();
                if project.roots.len() > 1 {
                    list = list.child(
                        label(dir.to_string_lossy(), 12., 500.)
                            .color(muted())
                            .padding(7.)
                            .wrap_anywhere(),
                    );
                }
                list = list.child(command(&ic::NEW_SESSION, "新建聊天", move |s, tx| {
                    catalog::new_chat(s, dir.clone(), tx)
                }));
                let dir = root.path.clone();
                list = list.child(command(
                    &ic::BRANCH,
                    "新建 Worktree 对话",
                    move |s, tx| {
                        s.open_workspace(dir.clone(), false);
                        tx.request_poll();
                    },
                ));
                list = directory(list, root.path.clone());
            }
            if s.nav.sort == Sort::Position {
                let ids: Vec<_> = s.nav.catalog.projects.iter().map(|p| &p.id).collect();
                let index = ids.iter().position(|key| *key == id).unwrap();
                let id = id.clone();
                list = reorder(list, &ids, index, move |s, before| {
                    send(
                        s,
                        Request::MoveProject,
                        json!({"projectId":id,"beforeProjectId":before}),
                    );
                });
            }
            let manage_id = id.clone();
            list = list.child(
                action(&ic::FOLDER_ADD_LEFT, "管理工作区目录…", false)
                    .key("manage-project-roots")
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        edit_project_roots(s, &manage_id, tx);
                    }),
            );
            ("重命名项目", "移除项目")
        }
        Group::Section(_) => ("重命名分组", "删除分组"),
    };
    let name = name.to_owned();
    let target = key.clone();
    list.child(command(&ic::PENCIL_LINE, rename, move |s, tx| {
        edit(s, Edit::Rename(target.clone()), &name, tx)
    }))
    .child(remove(delete, Removal::Group(key.clone())))
}

fn edit(s: &mut State, target: Edit, name: &str, tx: &mut Tx) {
    let field = &mut s.nav.menu.name;
    *field = TextEdit::new(name);
    field.set_selection(0, field.text.len());
    show(s, Page::Edit(target));
    tx.focus("group-name", false);
}

fn editor(s: &State, target: &Edit) -> El {
    let title = match target {
        Edit::Create(_) => "新建分组",
        Edit::Rename(Group::Project(_)) => "重命名项目",
        Edit::Rename(Group::Section(_)) => "重命名分组",
    };
    col()
        .gap(5.)
        .child(label(title, 14., 600.).padding(6.))
        .child(
            search(&s.nav.menu.name, "group-name", "输入名称")
                .on_edit(|s: &mut State| &mut s.nav.menu.name)
                .on_submit(|s: &mut State, _: &mut Tx| save(s)),
        )
        .child(
            row()
                .w_full()
                .gap(6.)
                .child(rune::el().grow(1.))
                .child(ghost("取消").on_press(close))
                .child(primary("保存").on_press(save)),
        )
}

fn add_project_root(_s: &mut State, tx: &mut Tx) {
    tx.open_folder(
        FileDialogOptions::new(),
        |s: &mut State, answer, _| match answer {
            Ok(Some(dir)) => append_project_root(s, dir),
            Err(error) => s.notices.report(error.to_string()),
            Ok(None) => (),
        },
    );
}

pub(super) fn append_project_root(s: &mut State, dir: PathBuf) {
    let form = &mut s.nav.menu.project;
    if form
        .roots
        .iter()
        .any(|existing| catalog::same_path(existing, &dir))
    {
        s.toast("该目录已在列表中");
        return;
    }
    if form.project_id.is_none() && form.name.text.trim().is_empty() {
        let name = dir
            .file_name()
            .unwrap_or(dir.as_os_str())
            .to_string_lossy()
            .into_owned();
        form.name = TextEdit::new(name);
    }
    form.roots.push(dir);
}

fn save_project_form(s: &mut State) {
    if s.nav.menu.project.name.is_composing() {
        return;
    }
    let name = s.nav.menu.project.name.text.trim().to_owned();
    let roots = s.nav.menu.project.roots.clone();
    let project_id = s.nav.menu.project.project_id.clone();
    if name.is_empty() {
        s.toast("请输入项目名称");
        return;
    }
    if roots.is_empty() {
        s.toast("请至少添加一个工作区目录");
        return;
    }
    s.menu = None;
    if let Some(id) = project_id {
        catalog::update_project(s, id, name, roots);
    } else {
        catalog::create_project(s, name, roots);
    }
}

fn project_form(s: &State) -> El {
    let form = &s.nav.menu.project;
    let editing = form.project_id.is_some();
    let title = if editing {
        "管理工作区目录"
    } else {
        "新建多目录项目"
    };
    let mut roots_col = col().w_full().gap(5.).key("project-roots-list");
    if form.roots.is_empty() {
        roots_col = roots_col.child(
            inset(
                label("尚未添加目录，点击下方按钮添加一个或多个工作区", 12., 480.)
                    .color(muted())
                    .wrap_anywhere(),
            )
            .key("project-roots-empty")
            .w_full()
            .px(10.)
            .py(9.),
        );
    } else {
        for (i, dir) in form.roots.iter().enumerate() {
            let folder = dir
                .file_name()
                .unwrap_or(dir.as_os_str())
                .to_string_lossy()
                .into_owned();
            let full = dir.to_string_lossy().into_owned();
            roots_col = roots_col.child(
                inset(
                    row()
                        .w_full()
                        .center_y()
                        .gap(8.)
                        .child(icon(&ic::FOLDER, 14.).color(accent()))
                        .child(
                            col()
                                .grow(1.)
                                .shrink()
                                .min_w(0.)
                                .gap(1.)
                                .child(label(folder, 12.5, 550.).truncate())
                                .child(
                                    label(full.clone(), 11.5, 450.)
                                        .color(muted())
                                        .truncate()
                                        .help(full),
                                ),
                        )
                        .child(
                            icon_button(&ic::CLOSE_SMALL, "移除目录")
                                .key(format!("remove-project-root-{i}"))
                                .size(24., 24.)
                                .on_press(move |s: &mut State| {
                                    if i < s.nav.menu.project.roots.len() {
                                        s.nav.menu.project.roots.remove(i);
                                    }
                                }),
                        ),
                )
                .key(format!("project-root-{i}"))
                .w_full()
                .px(9.)
                .py(7.),
            );
        }
    }
    let can_save = !form.name.text.trim().is_empty() && !form.roots.is_empty();
    let mut footer = row().w_full().center_y().gap(6.).key("project-form-footer");
    if form.roots.is_empty() {
        footer = footer.child(
            label("至少保留 1 个目录", 11.5, 480.)
                .key("project-form-hint")
                .color(Color::srgba(0xffd896ff)),
        );
    }
    footer = footer
        .child(rune::el().key("project-form-spacer").grow(1.))
        .child(ghost("取消").key("cancel-project-form").on_press(close))
        .child(
            primary(if editing { "保存" } else { "创建项目" })
                .key("save-project-form")
                .disabled(!can_save)
                .on_press(save_project_form),
        );
    col()
        .w_full()
        .gap(9.)
        .padding(4.)
        .child(
            row()
                .key("project-form-header")
                .w_full()
                .center_y()
                .gap(8.)
                .child(label(title, 14., 620.))
                .child(
                    badge(format!("{} 个目录", form.roots.len()), Tone::Neutral)
                        .h(20.)
                        .px(7.),
                ),
        )
        .child(
            search(&form.name, "project-form-name", "项目名称")
                .on_edit(|s: &mut State| &mut s.nav.menu.project.name)
                .on_submit(|s: &mut State, _: &mut Tx| save_project_form(s)),
        )
        .child(roots_col)
        .child(
            secondary("添加工作区目录…")
                .key("add-project-root")
                .w_full()
                .on_press(add_project_root),
        )
        .child(footer)
}

fn close(s: &mut State) {
    s.menu = None;
}

fn save(s: &mut State) {
    if s.nav.menu.name.is_composing() {
        return;
    }
    let name = s.nav.menu.name.text.trim();
    if name.is_empty() {
        s.toast("请输入名称");
        return;
    }
    let Page::Edit(target) = &s.nav.menu.page else {
        return;
    };
    let (request, params) = match target {
        Edit::Create(id) => (Request::CreateSection(*id), json!({"name":name})),
        Edit::Rename(Group::Project(id)) => {
            (Request::UpdateProject, json!({"projectId":id,"name":name}))
        }
        Edit::Rename(Group::Section(id)) => {
            (Request::UpdateSection, json!({"sectionId":id,"name":name}))
        }
    };
    s.menu = None;
    send(s, request, params);
}

fn remove(title: &str, target: Removal) -> El {
    command(&ic::TRASH, title, move |s, _| {
        show(s, Page::Confirm(target.clone()))
    })
}

fn confirm(s: &State, target: &Removal) -> El {
    let message = match target {
        Removal::Chat(id) => format!(
            "永久删除对话“{}”及其草稿？此操作无法撤销。",
            s.chats[*id].title()
        ),
        Removal::Draft(_) => "清除这份草稿和附件？".into(),
        Removal::Group(key) => {
            let Some(name) = group_name(s, key) else {
                return button("分组已移除").on_press(close);
            };
            match key {
                Group::Project(_) => format!("移除项目“{name}”？保留本地文件和会话。"),
                Group::Section(_) => format!("删除分组“{name}”？组内会话将保留。"),
            }
        }
    };
    let target = target.clone();
    col()
        .child(label(message, 14., 530.).wrap_anywhere().padding(10.))
        .child(
            row()
                .w_full()
                .gap(6.)
                .px(6.)
                .pb(4.)
                .child(rune::el().grow(1.))
                .child(ghost("取消").on_press(close))
                .child(
                    danger("确认删除")
                        .key("nav-confirm")
                        .on_press(move |s: &mut State| {
                            s.menu = None;
                            match &target {
                                Removal::Chat(id) => sync::lifecycle(s, *id, Request::Delete(*id)),
                                Removal::Draft(id) => {
                                    if s.chats[*id].thread.is_none() && !s.chats[*id].busy() {
                                        s.remove_drafts(*id);
                                    }
                                }
                                Removal::Group(Group::Project(id)) => {
                                    send(s, Request::DeleteProject, json!({"projectId":id}))
                                }
                                Removal::Group(Group::Section(id)) => {
                                    send(s, Request::DeleteSection, json!({"sectionId":id}))
                                }
                            }
                        }),
                ),
        )
}
