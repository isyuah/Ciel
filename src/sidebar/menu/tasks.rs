use super::{close, command, show};
use crate::sidebar::tasks::{self, Disposition, Lane};
use crate::{ChatId, State, ui::*};
use rune::{El, TextEdit, Tx, col, el, row};
use rune_theme_opencode::icons as ic;

pub(super) enum Page {
    Projects,
    Task(String),
    Move(ChatId),
    Name(Owner),
    Later(Vec<String>),
    Custom(Vec<String>),
}

#[derive(Clone, Copy)]
pub(super) enum Owner {
    Selection,
    Chat(ChatId),
    Group(u64),
}

fn page(s: &mut State, page: Page) {
    show(s, super::Page::Tasks(page));
}

pub(in crate::sidebar) fn projects(s: &mut State) {
    s.nav.menu.anchor = "task-projects".into();
    page(s, Page::Projects);
}

pub(in crate::sidebar) fn open(s: &mut State, key: String) {
    s.nav.menu.anchor = format!("task-{key}");
    page(s, Page::Task(key));
}

pub(in crate::sidebar) fn later(s: &mut State, anchor: String, keys: Vec<String>) {
    s.nav.menu.anchor = anchor;
    page(s, Page::Later(keys));
}

fn select_project(s: &mut State, id: Option<String>, tx: &mut Tx) {
    s.nav.tasks.project = id;
    tasks::finish_selection(s);
    s.nav.tasks.invalidate();
    tx.scroll_to_y("history", 0.);
}

fn project_menu(s: &State) -> El {
    let current = s.nav.tasks.project.as_ref();
    let mut list = col()
        .key("task-project-list")
        .child(
            action(&ic::BULLET_LIST, "全部项目", current.is_none())
                .key("task-all-projects")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    close(s);
                    select_project(s, None, tx);
                }),
        )
        .child(
            command(&ic::FOLDER_ADD_LEFT, "打开项目…", crate::shell::open_folder)
                .key("task-open-folder"),
        );
    for project in &s.nav.catalog.projects {
        let id = project.id.clone();
        let mut line = row()
            .key(format!("task-project-{id}"))
            .center_y()
            .gap(3.)
            .child(
                action(&ic::FOLDER, &project.name, current == Some(&id))
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        close(s);
                        select_project(s, Some(id.clone()), tx);
                    }),
            );
        if let Some(root) = project.roots.first() {
            let path = root.path.clone();
            let project_id = project.id.clone();
            line = line.child(
                icon_button(&ic::PLUS_SMALL, "在项目中新建会话")
                    .key("add")
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        close(s);
                        select_project(s, Some(project_id.clone()), tx);
                        super::catalog::new_chat(s, path.clone(), tx);
                    }),
            );
        }
        list = list.child(line);
    }
    list
}

pub(in crate::sidebar) fn combine(s: &mut State, tx: &mut Tx) {
    s.nav.menu.anchor = "task-combine".into();
    edit(s, Owner::Selection, tx);
}

fn edit(s: &mut State, owner: Owner, tx: &mut Tx) {
    let title = match owner {
        Owner::Selection => String::new(),
        Owner::Chat(id) => s.sessions[id].title(),
        Owner::Group(group) => s.prefs.tasks.groups[&group].clone(),
    };
    input(s, Page::Name(owner), &title, tx);
}

fn input(s: &mut State, target: Page, title: &str, tx: &mut Tx) {
    s.nav.menu.name = TextEdit::new(title);
    s.nav.menu.name.set_selection(0, title.len());
    page(s, target);
    tx.focus("task-input", false);
}

fn save(s: &mut State, tx: &mut Tx) {
    if s.nav.menu.name.is_composing() {
        return;
    }
    let value = s.nav.menu.name.text.trim().to_owned();
    match &s.nav.menu.page {
        super::Page::Tasks(Page::Name(owner)) => {
            if value.is_empty() {
                s.toast("请输入事项名称");
                return;
            }
            match *owner {
                Owner::Selection => tasks::combine(s, value),
                Owner::Chat(id) => tasks::create(s, id, value),
                Owner::Group(id) => {
                    if !s.prefs.tasks.groups.contains_key(&id) {
                        close(s);
                        return;
                    }
                    s.prefs.tasks.rename(id, value);
                    tasks::changed(s);
                }
            }
        }
        super::Page::Tasks(Page::Custom(keys)) => {
            let time = match tasks::custom_time(&value, super::super::now()) {
                Ok(time) => time,
                Err(message) => {
                    s.toast(message);
                    return;
                }
            };
            let keys = keys.clone();
            tasks::apply(s, &keys, Disposition::Later(Some(time)), tx);
        }
        _ => return,
    }
    close(s);
}

fn form(s: &State, title: &str, placeholder: &str) -> El {
    col()
        .key("task-form")
        .gap(8.)
        .padding(5.)
        .child(label(title, 14., 600.))
        .child(
            search(&s.nav.menu.name, "task-input", placeholder)
                .on_edit(|s: &mut State| &mut s.nav.menu.name)
                .on_submit(save),
        )
        .child(
            row()
                .gap(6.)
                .child(el().grow(1.))
                .child(ghost("取消").on_press(close))
                .child(primary("保存").key("task-save").on_press(save)),
        )
}

fn move_menu(s: &State, id: ChatId) -> El {
    let current = s.prefs.tasks.group(&s.sessions[id].scope());
    let mut list = col().key("task-destinations").child(
        command(&ic::GRID_PLUS, "新建事项…", move |s, tx| {
            edit(s, Owner::Chat(id), tx)
        })
        .key("task-new-group"),
    );
    if current.is_some() {
        list = list.child(
            command(&ic::MINUS, "移出事项", move |s, _| {
                tasks::assign(s, id, None)
            })
            .key("task-detach"),
        );
    }
    for (&group, name) in &s.prefs.tasks.groups {
        list = list.child(
            action(&ic::CHECKLIST, name, Some(group) == current)
                .key(format!("task-join-{group}"))
                .on_press(move |s: &mut State| {
                    close(s);
                    tasks::assign(s, id, Some(group));
                }),
        );
    }
    list
}

fn snooze_menu(keys: &[String]) -> El {
    let now = chrono::Local::now();
    let mut list = col()
        .key("task-times")
        .child(label("稍后提醒", 14., 600.).padding(8.));
    for (index, (title, time)) in tasks::presets(now).into_iter().enumerate() {
        let targets = keys.to_vec();
        list = list.child(
            command(&ic::NOTIFICATIONS, title, move |s, tx| {
                if time <= super::super::now() {
                    s.toast("提醒时间已过，请重新选择");
                    return;
                }
                tasks::apply(s, &targets, Disposition::Later(Some(time)), tx);
            })
            .key(format!("task-preset-{index}"))
            .child(el().grow(1.))
            .child(label(tasks::due_label(Some(time)), 11., 480.).color(muted())),
        );
    }
    let custom = keys.to_vec();
    let targets = keys.to_vec();
    list.child(divider())
        .child(
            command(
                &ic::PENCIL_LINE,
                "自定义日期和时间…",
                move |s, tx| {
                    let value = (chrono::Local::now() + chrono::TimeDelta::hours(1))
                        .format("%Y-%m-%d %H:%M")
                        .to_string();
                    input(s, Page::Custom(custom.clone()), &value, tx);
                },
            )
            .key("task-custom"),
        )
        .child(
            command(&ic::OUTLINE_EYE_SLASH, "无限期推迟", move |s, tx| {
                tasks::apply(s, &targets, Disposition::Later(None), tx)
            })
            .key("task-indefinite"),
        )
}

fn actions(s: &State, key: &str, mut list: El) -> El {
    let entries = tasks::layout(s);
    let Some(task) = entries.tasks.get(key) else {
        return list;
    };
    let target = key.to_owned();
    let later = task.lane == Lane::Later;
    if matches!(task.lane, Lane::Settled | Lane::Later) {
        list = list.child(
            command(
                &ic::OUTLINE_UNDO,
                if later {
                    "立即唤醒"
                } else {
                    "重新打开"
                },
                move |s, tx| tasks::apply(s, std::slice::from_ref(&target), Disposition::Open, tx),
            )
            .key("task-reopen"),
        );
    }
    if task.allows(Disposition::Later(None)) {
        let target = key.to_owned();
        list = list.child(
            command(
                &ic::NOTIFICATIONS,
                if later {
                    "修改提醒…"
                } else {
                    "稍后提醒…"
                },
                move |s, _| page(s, Page::Later(vec![target.clone()])),
            )
            .key("task-snooze"),
        );
    }
    if task.lane != Lane::Settled && task.allows(Disposition::Settled(0)) {
        let target = key.to_owned();
        list = list.child(
            command(&ic::CIRCLE_CHECK, "办结事项", move |s, tx| {
                tasks::apply(
                    s,
                    std::slice::from_ref(&target),
                    Disposition::Settled(super::super::now()),
                    tx,
                )
            })
            .key("task-settle"),
        );
    }
    let target = key.to_owned();
    list = list.child(
        command(
            &ic::STATUS,
            if task.item.pinned {
                "取消置顶"
            } else {
                "置顶事项"
            },
            move |s, _| tasks::toggle_pin(s, target.clone()),
        )
        .key("task-pin"),
    );
    if let Some(group) = task.group {
        let source = task
            .members
            .iter()
            .copied()
            .find(|&id| id == s.sessions.active)
            .unwrap_or(task.members[0]);
        list = list
            .child(divider())
            .child(
                command(
                    &ic::NEW_SESSION,
                    "在事项中新建会话",
                    move |s, tx| tasks::new_member(s, group, source, tx),
                )
                .key("task-add-chat"),
            )
            .child(
                command(&ic::PENCIL_LINE, "重命名事项", move |s, tx| {
                    edit(s, Owner::Group(group), tx)
                })
                .key("task-rename"),
            )
            .child(
                command(&ic::MINUS, "解散事项并保留会话", move |s, _| {
                    tasks::dissolve(s, group)
                })
                .key("task-dissolve"),
            );
    }
    list
}

pub(super) fn conversation(s: &State, id: ChatId, mut list: El) -> El {
    let scope = s.sessions[id].scope();
    let group = s.prefs.tasks.group(&scope);
    if group.is_none() && s.sessions[id].meta.thread.is_some() {
        list = actions(s, &scope, list);
    }
    list.child(
        command(
            &ic::CHECKLIST,
            if group.is_none() {
                "加入事项…"
            } else {
                "移动或移出事项…"
            },
            move |s, _| page(s, Page::Move(id)),
        )
        .key("task-move"),
    )
    .child(divider())
}

pub(super) fn view(s: &State, page: &Page) -> El {
    match page {
        Page::Projects => project_menu(s),
        Page::Task(key) => actions(s, key, col().key("task-actions")),
        Page::Move(id) => move_menu(s, *id),
        Page::Name(owner) => form(
            s,
            match owner {
                Owner::Chat(_) | Owner::Selection => "新建事项",
                Owner::Group(_) => "重命名事项",
            },
            "事项名称",
        ),
        Page::Later(keys) => snooze_menu(keys),
        Page::Custom(_) => form(s, "本地时间  YYYY-MM-DD HH:MM", "年-月-日 时:分"),
    }
}
