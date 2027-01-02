use super::*;
use crate::sidebar::{
    ChatId, activity,
    menu::tasks as actions,
    tasks::{Disposition, Lane, Status, details, list::Task},
};
use crate::ui::*;
use rune::{Color, El, ScrollSpec, TextStyle, col, el, icon, row};
use rune_theme_opencode::icons as ic;

pub(crate) fn task_link(s: &State) -> Option<El> {
    if !s.prefs.tasks.enabled || s.stress {
        return None;
    }
    let root = activity::root(s, s.sessions.active, &mut Default::default());
    let group = s.prefs.tasks.group(&s.sessions[root].scope())?;
    let name = &s.prefs.tasks.groups[&group];
    Some(
        action(&ic::CHECKLIST, name, false)
            .key("chat-task")
            .max_w(170.)
            .min_w(0.)
            .shrink()
            .px(6.)
            .gap(6.)
            .help(format!("打开事项 {name}"))
            .on_press(move |s: &mut State, tx: &mut Tx| open_task(s, group, tx)),
    )
}

pub(crate) fn task_page(s: &State) -> Option<El> {
    let group = s.active_task()?;
    let entries = layout(s);
    let task = entries.tasks.get(&group_key(group))?;
    let page = s.nav.tasks.page.as_ref().unwrap();
    let brief = &s.prefs.tasks.briefs[&group];
    let name = &s.prefs.tasks.groups[&group];
    let title = if let Some(edit) = &page.title {
        row()
            .key("task-title-editor")
            .min_w(0.)
            .grow(1.)
            .shrink()
            .center_y()
            .gap(6.)
            .child(
                search(edit, "task-title-input", "事项名称")
                    .h(32.)
                    .py(6.)
                    .min_w(0.)
                    .grow(1.)
                    .shrink()
                    .on_edit(|s: &mut State| s.task_editor().title.as_mut().unwrap())
                    .on_submit(save_title)
                    .on_input_key(|s: &mut State, key, tx| {
                        if !s
                            .task_editor()
                            .title
                            .as_ref()
                            .is_some_and(TextEdit::is_composing)
                            && key.key == rune::Key::Escape
                        {
                            cancel_title_edit(s, tx);
                            true
                        } else {
                            false
                        }
                    }),
            )
            .child(
                ghost("取消")
                    .key("task-title-cancel")
                    .h(28.)
                    .on_press(cancel_title_edit),
            )
            .child(
                primary("保存")
                    .key("task-title-save")
                    .h(28.)
                    .disabled(edit.text.trim().is_empty())
                    .on_press(save_title),
            )
    } else {
        row()
            .key("task-title")
            .min_w(0.)
            .grow(1.)
            .shrink()
            .center_y()
            .child(
                row()
                    .key("task-title-edit")
                    .h(32.)
                    .px(6.)
                    .gap(6.)
                    .center_y()
                    .min_w(0.)
                    .shrink()
                    .radius(8.)
                    .hover_group()
                    .hover_fill(Color::WHITE.alpha(0.08))
                    .motion(rune::tok::motion::SNAPPY)
                    .role("button")
                    .focusable(true)
                    .label(format!("编辑事项标题：{name}"))
                    .help("点击编辑事项标题")
                    .child(label(name, 16., 620.).min_w(0.).shrink().truncate())
                    .child(
                        icon(&ic::PENCIL_LINE, 14.)
                            .color(muted())
                            .group_opacity(0.45, 1.),
                    )
                    .on_press(begin_title_edit),
            )
    };
    let header = row()
        .key("task-header-bar")
        .h(48.)
        .w_full()
        .center_y()
        .px(10.)
        .gap(8.)
        .child(
            icon_button(&ic::ARROW_LEFT, "返回会话")
                .key("task-back")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.close_task();
                    tx.focus("prompt", false);
                }),
        )
        .child(title)
        .child(
            badge(
                task.lane.label(),
                match task.lane {
                    Lane::Working | Lane::Pinned => Tone::Accent,
                    Lane::Settled => Tone::Success,
                    _ => Tone::Neutral,
                },
            )
            .key("task-lane-badge"),
        )
        .child(
            icon_button(&ic::OUTLINE_DOTS, "事项操作")
                .key("task-page-menu")
                .on_press(move |s: &mut State| {
                    actions::open_at(s, group_key(group), "task-page-menu".into())
                }),
        );
    let description = prose(
        &page.description,
        "task-description",
        "记录目标、约束和验收条件",
    )
    .on_edit(|s: &mut State| &mut s.task_editor().description);
    let notes = prose(&page.notes, "task-notes", "记录决定和后续想法")
        .on_edit(|s: &mut State| &mut s.task_editor().notes);
    let project_name = task.project(s).unwrap_or("无项目");
    let mut body = col()
        .key(format!("task-page-{group}"))
        .w_full()
        .max_w(820.)
        .padding(16.)
        .gap(14.)
        .child(
            row()
                .key("task-owner")
                .h(34.)
                .px(10.)
                .gap(8.)
                .center_y()
                .radius(10.)
                .fill(Color::WHITE.alpha(0.04))
                .border(1., Color::WHITE.alpha(0.08))
                .hover_fill(Color::WHITE.alpha(0.09))
                .press_scale(0.99)
                .motion(rune::tok::motion::SNAPPY)
                .role("button")
                .focusable(true)
                .label(format!("所属项目：{project_name}"))
                .help("更改所属项目")
                .child(icon(&ic::FOLDER, 15.).color(muted()))
                .child(label("所属项目", 12.5, 480.).color(muted()))
                .child(
                    label(project_name, 13., 540.)
                        .color(Color::WHITE)
                        .min_w(0.)
                        .shrink()
                        .truncate(),
                )
                .child(icon(&ic::CHEVRON_DOWN, 13.).color(muted()))
                .on_press(move |s: &mut State| actions::owner(s, group)),
        )
        .child(
            section_card()
                .key("goal")
                .child(label("事项描述", 14., 600.))
                .child(text_area(description)),
        )
        .child(checklist(page, brief))
        .child(members(s, group, task))
        .child(
            section_card()
                .key("notes")
                .child(label("备注", 14., 600.))
                .child(text_area(notes)),
        );
    for (name, time) in [
        ("创建时间", brief.created),
        ("最近活动", Some(brief.updated.max(task.updated))),
    ] {
        if let Some(time) = time
            .filter(|t| *t > 0)
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        {
            let local = time.with_timezone(&chrono::Local);
            body = body.child(kv_text(name, local.format("%Y-%m-%d %H:%M").to_string()).key(name));
        }
    }
    Some(
        surface(s)
            .key("task-detail")
            .child(header)
            .child(divider())
            .child(
                col()
                    .key("task-body")
                    .w_full()
                    .grow(1.)
                    .shrink()
                    .min_h(0.)
                    .items_center()
                    .scroll(ScrollSpec::default())
                    .child(body),
            )
            .child(footer(group, task)),
    )
}

fn prose(edit: &TextEdit, key: &'static str, hint: &'static str) -> El {
    editor(edit, TextStyle::new(14., 470.).lh(22.))
        .key(key)
        .label(hint)
        .w_full()
        .color(Color::WHITE)
        .placeholder(hint, muted())
        .wrap_anywhere()
        .on_input_change(text_changed)
}

fn text_area(edit: El) -> El {
    inset(
        col()
            .w_full()
            .padding(10.)
            .child(rune::auto_grow(edit, 2, 8)),
    )
}

fn checklist(page: &Page, brief: &Brief) -> El {
    let done = brief.todos.iter().filter(|todo| todo.done).count();
    let mut list = section_card().key("checklist").gap(6.).child(
        row()
            .key("title")
            .w_full()
            .center_y()
            .gap(8.)
            .child(label("待办清单", 14., 600.))
            .children((!brief.todos.is_empty()).then(|| {
                badge(format!("{done} / {}", brief.todos.len()), Tone::Neutral).key("progress")
            })),
    );
    for (i, todo) in brief.todos.iter().enumerate() {
        let (symbol, hint) = if todo.done {
            (&ic::CIRCLE_CHECK_BOLD, "标为未完成")
        } else {
            (&details::UNCHECKED, "完成待办")
        };
        let check = icon_button(symbol, hint)
            .key(format!("todo-check-{i}"))
            .on_press(move |s: &mut State| update_todos(s, |todos| todos[i].done = !todos[i].done));
        let line = if let Some((idx, edit)) = &page.editing
            && *idx == i
        {
            row()
                .key(format!("todo-{i}"))
                .w_full()
                .center_y()
                .gap(6.)
                .child(check)
                .child(
                    search(edit, "task-todo-edit", "编辑待办")
                        .h(32.)
                        .py(6.)
                        .min_w(0.)
                        .grow(1.)
                        .shrink()
                        .on_edit(|s: &mut State| &mut s.task_editor().editing.as_mut().unwrap().1)
                        .on_submit(save_todo_edit)
                        .on_input_key(|s: &mut State, key, tx| {
                            if !s
                                .task_editor()
                                .editing
                                .as_ref()
                                .is_some_and(|(_, e)| e.is_composing())
                                && key.key == rune::Key::Escape
                            {
                                cancel_todo_edit(s, tx);
                                true
                            } else {
                                false
                            }
                        }),
                )
                .child(
                    ghost("取消")
                        .key("todo-edit-cancel")
                        .h(28.)
                        .on_press(cancel_todo_edit),
                )
                .child(
                    secondary("保存")
                        .key("todo-edit-save")
                        .h(28.)
                        .disabled(edit.text.trim().is_empty())
                        .on_press(save_todo_edit),
                )
        } else {
            row()
                .key(format!("todo-{i}"))
                .w_full()
                .center_y()
                .gap(4.)
                .child(check)
                .child(
                    label(&todo.text, 14., 480.)
                        .key("todo-text")
                        .min_w(0.)
                        .grow(1.)
                        .shrink()
                        .wrap_anywhere()
                        .color(if todo.done {
                            Color::WHITE.alpha(0.55)
                        } else {
                            Color::WHITE
                        }),
                )
                .child(
                    icon_button(&ic::PENCIL_LINE, "编辑待办")
                        .key(format!("todo-edit-{i}"))
                        .on_press(move |s: &mut State, tx: &mut Tx| edit_todo(s, i, tx)),
                )
                .child(
                    icon_button(&ic::CLOSE_SMALL, "删除待办")
                        .key(format!("todo-remove-{i}"))
                        .on_press(move |s: &mut State| remove_todo(s, i)),
                )
        };
        list = list.child(line);
    }
    list.child(
        row()
            .key("todo-form")
            .w_full()
            .center_y()
            .gap(6.)
            .child(
                search(&page.todo, "task-todo", "添加待办")
                    .min_w(0.)
                    .grow(1.)
                    .shrink()
                    .on_edit(|s: &mut State| &mut s.task_editor().todo)
                    .on_submit(save_todo),
            )
            .child(
                secondary("添加")
                    .key("todo-save")
                    .disabled(page.todo.text.trim().is_empty())
                    .on_press(save_todo),
            ),
    )
}

fn members(s: &State, group: u64, task: &Task) -> El {
    let mut list = section_card().key("task-members").gap(4.).child(
        row()
            .key("title")
            .w_full()
            .center_y()
            .gap(8.)
            .child(label("关联会话", 14., 600.))
            .child(badge(task.members.len().to_string(), Tone::Neutral))
            .child(el().grow(1.))
            .child(
                ghost("关联已有会话")
                    .key("task-link-existing")
                    .on_press(move |s: &mut State, tx: &mut Tx| actions::link(s, group, tx)),
            )
            .child(
                secondary("新建会话")
                    .key("task-new-chat")
                    .on_press(move |s: &mut State, tx: &mut Tx| new_member(s, group, tx)),
            ),
    );
    if task.members.is_empty() {
        list = list.child(label("暂无关联会话", 13., 450.).color(muted()).py(6.));
    }
    let entries = layout(s);
    for &id in &task.members {
        list = list.child(member(s, id, false));
        if let Some(agents) = entries.agents.get(&id) {
            for &agent in agents {
                list = list.child(member(s, agent, true));
            }
        }
    }
    list.child(
        ghost("带入事项背景新建会话")
            .key("task-new-context")
            .help("将事项名称、描述和未完成的待办填入新会话草稿")
            .on_press(move |s: &mut State, tx: &mut Tx| new_with_context(s, group, tx)),
    )
}

fn member(s: &State, id: ChatId, agent: bool) -> El {
    let chat = &s.sessions[id];
    let title = if chat.meta.thread.is_none() {
        s.local_title(id)
    } else {
        chat.title()
    };
    let status = Status::of(chat);
    let mut text = col()
        .min_w(0.)
        .grow(1.)
        .shrink()
        .gap(3.)
        .child(label(&title, 14., 530.).truncate());
    if let Some(reply) = chat
        .history
        .items
        .iter()
        .rev()
        .find(|item| item.kind == crate::items::Kind::Reply)
    {
        let preview = &reply.body[..reply.body.floor_char_boundary(320)];
        text = text.child(
            label(preview, 12.5, 460.)
                .key("reply")
                .color(muted())
                .truncate(),
        );
    }
    let main = row()
        .key(format!("task-member-{id}"))
        .min_w(0.)
        .grow(1.)
        .shrink()
        .center_y()
        .gap(10.)
        .pl(if agent { 28. } else { 8. })
        .pr(8.)
        .py(9.)
        .role("button")
        .focusable(true)
        .label(title)
        .child(icon(if agent { &ic::FORK } else { &ic::SPEECH_BUBBLE }, 16.).color(muted()))
        .child(text)
        .children(details::pending(s.pending_content(chat), true))
        .child(details::status(None, status, now(), chat.meta.updated).key("status"))
        .on_press(move |s: &mut State, tx: &mut Tx| s.select(id, tx));
    crate::tooltip::Tip::Thread(id).bind(
        row()
            .key(format!("task-member-row-{id}"))
            .w_full()
            .center_y()
            .gap(4.)
            .pr(if agent { 0. } else { 4. })
            .radius(9.)
            .hover_group()
            .hover_fill(Color::WHITE.alpha(0.08))
            .child(main)
            .children((!agent).then(|| {
                icon_button(&ic::MINUS, "移出事项")
                    .key(format!("task-unlink-{id}"))
                    .size(26., 26.)
                    .group_opacity(0.45, 1.)
                    .on_press(move |s: &mut State| super::super::assign(s, id, None))
            })),
    )
}

fn footer(group: u64, task: &Task) -> El {
    let mut bar = row()
        .key("task-footer")
        .w_full()
        .center_y()
        .gap(8.)
        .padding(12.)
        .child(el().grow(1.));
    if task.allows(Disposition::Later(None)) {
        bar = bar.child(
            secondary(if task.lane == Lane::Later {
                "修改提醒"
            } else {
                "稍后提醒"
            })
            .key("task-page-later")
            .on_press(move |s: &mut State| {
                actions::later(s, "task-page-later".into(), vec![group_key(group)]);
            }),
        );
    }
    if matches!(task.lane, Lane::Settled | Lane::Later) {
        bar.child(primary("回到待处理").key("task-page-reopen").on_press(
            move |s: &mut State, tx: &mut Tx| {
                super::super::apply(s, &[group_key(group)], Disposition::Open, tx)
            },
        ))
    } else {
        bar.child(
            primary("标记完成")
                .key("task-page-finish")
                .disabled(!task.allows(Disposition::Settled(0)))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    actions::settle(s, "task-page-finish", &[group_key(group)], tx)
                }),
        )
    }
}
