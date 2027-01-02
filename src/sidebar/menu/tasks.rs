use super::{close, command, show};
use crate::sidebar::tasks::{self, Disposition, Lane};
use crate::{ChatId, State, ui::*};
use rune::{El, TextEdit, Tx, col, el, row};
use rune_theme_opencode::icons as ic;

pub(super) enum Page {
    Projects,
    Project(u64),
    Link(u64),
    Delete(u64),
    Task(String),
    Move(ChatId),
    Name(Owner),
    Later(Vec<String>),
    Custom(Vec<String>),
    ConfirmQueue { keys: Vec<String>, queued: usize },
}

#[derive(Clone, Copy)]
pub(super) enum Owner {
    Empty,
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
    let anchor = format!("task-{key}");
    open_at(s, key, anchor);
}

pub(in crate::sidebar) fn open_at(s: &mut State, key: String, anchor: String) {
    s.nav.menu.anchor = anchor;
    page(s, Page::Task(key));
}

pub(in crate::sidebar) fn later(s: &mut State, anchor: String, keys: Vec<String>) {
    s.nav.menu.anchor = anchor;
    page(s, Page::Later(keys));
}

pub(in crate::sidebar) fn settle(s: &mut State, anchor: &str, keys: &[String], tx: &mut Tx) {
    s.nav.menu.anchor = anchor.to_owned();
    tasks::apply(s, keys, Disposition::Settled(super::super::now()), tx);
}

pub(in crate::sidebar) fn confirm_queue(s: &mut State, keys: &[String], queued: usize) {
    page(
        s,
        Page::ConfirmQueue {
            keys: keys.to_vec(),
            queued,
        },
    );
}

fn queue_prompt(s: &State, keys: &[String], queued: usize) -> El {
    let tasks = tasks::layout(s);
    let mut names = keys
        .iter()
        .filter_map(|key| tasks.tasks.get(key))
        .filter(|task| task.lane != Lane::Settled && task.pending.queued > 0)
        .map(|task| {
            task.group
                .map(|id| s.prefs.tasks.groups[&id].clone())
                .unwrap_or_else(|| s.sessions[task.target.unwrap()].title())
        });
    let mut body = col()
        .key("confirm-queue")
        .gap(8.)
        .padding(5.)
        .child(label(format!("还有 {queued} 条消息待发送"), 14., 600.).key("title"));
    for (index, name) in names.by_ref().take(3).enumerate() {
        body = body.child(
            label(name, 13., 500.)
                .key(format!("name-{index}"))
                .color(muted())
                .truncate(),
        );
    }
    let more = names.count();
    if more > 0 {
        body = body.child(
            label(format!("另有 {more} 个事项"), 13., 500.)
                .key("more")
                .color(muted()),
        );
    }
    let keys = keys.to_vec();
    body.child(
        label(
            "完成后，消息会保留在原会话中，等待你手动继续发送。",
            13.,
            470.,
        )
        .key("hint")
        .wrap_anywhere(),
    )
    .child(
        row()
            .key("actions")
            .w_full()
            .center_y()
            .gap(6.)
            .child(el().grow(1.))
            .child(ghost("返回处理").key("task-queue-cancel").on_press(close))
            .child(
                primary("保留队列并完成")
                    .key("task-queue-confirm")
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        close(s);
                        tasks::apply_checked(
                            s,
                            &keys,
                            Disposition::Settled(super::super::now()),
                            Some(queued),
                            tx,
                        );
                    }),
            ),
    )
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
        )
        .child(
            action(&ic::GRID_PLUS, "新建多目录项目…", false)
                .key("task-new-multi-project")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    let anchor = s.nav.menu.anchor.clone();
                    super::new_project(s, &anchor, tx);
                }),
        );
    if !s.nav.catalog.projects.is_empty() {
        list = list.child(divider());
    }
    for project in &s.nav.catalog.projects {
        let id = project.id.clone();
        let manage_id = project.id.clone();
        let mut line = row()
            .key(format!("task-project-{id}"))
            .center_y()
            .gap(2.)
            .child(
                action(&ic::FOLDER, &project.name, current == Some(&id))
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        close(s);
                        select_project(s, Some(id.clone()), tx);
                    }),
            )
            .child(
                icon_button(&ic::SETTINGS_GEAR, "管理工作区目录")
                    .key(format!("task-manage-project-{manage_id}"))
                    .size(26., 28.)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        super::edit_project_roots(s, &manage_id, tx);
                    }),
            );
        if let Some(root) = project.roots.first() {
            let path = root.path.clone();
            let project_id = project.id.clone();
            line = line.child(
                icon_button(&ic::PLUS_SMALL, "在项目中新建会话")
                    .key("add")
                    .size(26., 28.)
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

pub(in crate::sidebar) fn new_task(s: &mut State, tx: &mut Tx) {
    s.nav.menu.anchor = "task-create".into();
    edit(s, Owner::Empty, tx);
}

pub(in crate::sidebar) fn owner(s: &mut State, group: u64) {
    s.nav.menu.anchor = "task-owner".into();
    page(s, Page::Project(group));
}

fn project_picker(s: &State, group: u64) -> El {
    let current = s.prefs.tasks.task_project(group);
    let choice = |id: Option<String>, name: &str| {
        action(&ic::FOLDER, name, current == id.as_deref())
            .key(format!("owner-{id:?}"))
            .on_press(move |s: &mut State| {
                close(s);
                s.prefs.tasks.set_project(group, id.clone());
                tasks::changed(s);
            })
    };
    col().child(choice(None, "无项目")).children(
        s.nav
            .catalog
            .projects
            .iter()
            .map(|p| choice(Some(p.id.clone()), &p.name)),
    )
}

pub(in crate::sidebar) fn link(s: &mut State, group: u64, tx: &mut Tx) {
    s.nav.menu.anchor = "task-link-existing".into();
    input(s, Page::Link(group), "", tx);
}

fn link_picker(s: &State, group: u64) -> El {
    let query = s.nav.menu.name.text.trim().to_lowercase();
    let entries = tasks::layout(s);
    let mut candidates: Vec<_> = entries
        .tasks
        .values()
        .filter(|task| task.group.is_none())
        .flat_map(|task| task.members.iter().copied())
        .filter(|&id| {
            let chat = &s.sessions[id];
            !chat.meta.subagent
                && (query.is_empty()
                    || super::super::listing::matches(
                        chat,
                        &query,
                        &super::super::project_name(s, id),
                    )
                    || s.local_title(id).to_lowercase().contains(&query))
        })
        .collect();
    candidates.sort_unstable_by_key(|&id| std::cmp::Reverse(s.sessions[id].meta.updated));
    let mut list = col().gap(4.).child(
        search(&s.nav.menu.name, "task-input", "搜索独立会话或项目")
            .on_edit(|s: &mut State| &mut s.nav.menu.name),
    );
    if candidates.is_empty() {
        list = list.child(
            label("暂无匹配的独立会话", 13., 460.)
                .color(muted())
                .padding(6.),
        );
    }
    for id in candidates {
        let title = if s.sessions[id].meta.thread.is_some() {
            s.sessions[id].title()
        } else {
            s.local_title(id)
        };
        list = list.child(
            command(&ic::NEW_SESSION, &title, move |s, _| {
                tasks::assign(s, id, Some(group))
            })
            .key(format!("link-{id}"))
            .help(super::super::project_name(s, id)),
        );
    }
    list
}

fn confirm_delete(s: &State, group: u64) -> El {
    col()
        .key("task-confirm-delete")
        .gap(10.)
        .padding(6.)
        .child(
            label(
                format!("删除「{}」？", s.prefs.tasks.groups[&group]),
                14.,
                600.,
            )
            .wrap_anywhere(),
        )
        .child(
            label(
                "描述、待办、备注和提醒将被删除，关联会话会保留。",
                13.,
                460.,
            )
            .color(muted())
            .wrap_anywhere(),
        )
        .child(
            row()
                .gap(6.)
                .justify_end()
                .child(ghost("取消").on_press(close))
                .child(danger("删除事项").key("task-delete-confirm").on_press(
                    move |s: &mut State| {
                        close(s);
                        tasks::delete_group(s, group);
                    },
                )),
        )
}

pub(in crate::sidebar) fn combine(s: &mut State, tx: &mut Tx) {
    s.nav.menu.anchor = "task-combine".into();
    edit(s, Owner::Selection, tx);
}

fn edit(s: &mut State, owner: Owner, tx: &mut Tx) {
    let title = match owner {
        Owner::Empty | Owner::Selection => String::new(),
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
                Owner::Empty => tasks::create_empty(s, value, tx),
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
            command(&tasks::CLOCK, title, move |s, tx| {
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
                &tasks::CLOCK,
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
            command(&ic::CIRCLE_CHECK, "标记为完成", move |s, tx| {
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
            &PIN,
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
        list = list
            .child(divider())
            .child(
                command(
                    &ic::NEW_SESSION,
                    "在事项中新建会话",
                    move |s, tx| tasks::new_member(s, group, tx),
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
                command(&ic::TRASH, "删除事项…", move |s, _| {
                    page(s, Page::Delete(group))
                })
                .key("task-delete"),
            );
    }
    list
}

pub(super) fn conversation(s: &State, id: ChatId, mut list: El) -> El {
    let scope = s.sessions[id].scope();
    let group = s.prefs.tasks.group(&scope);
    if group.is_none() && (s.sessions[id].meta.thread.is_some() || s.has_draft(&s.sessions[id])) {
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
        Page::Project(id) => project_picker(s, *id),
        Page::Link(id) => link_picker(s, *id),
        Page::Delete(id) => confirm_delete(s, *id),
        Page::ConfirmQueue { keys, queued } => queue_prompt(s, keys, *queued),
        Page::Task(key) => actions(s, key, col().key("task-actions")),
        Page::Move(id) => move_menu(s, *id),
        Page::Name(owner) => form(
            s,
            match owner {
                Owner::Empty | Owner::Chat(_) | Owner::Selection => "新建事项",
                Owner::Group(_) => "重命名事项",
            },
            "事项名称",
        ),
        Page::Later(keys) => snooze_menu(keys),
        Page::Custom(_) => form(s, "本地时间  YYYY-MM-DD HH:MM", "年-月-日 时:分"),
    }
}
