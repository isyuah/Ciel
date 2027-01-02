use super::*;

// Both move APIs insert before a stable ID. Moving down skips the next sibling.
pub(super) fn reorder(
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

pub(super) fn group_name<'a>(s: &'a State, key: &Group) -> Option<&'a str> {
    match key {
        Group::Project(id) => s.nav.catalog.project(id).map(|p| p.name.as_str()),
        Group::Section(id) => s
            .nav
            .catalog
            .section(id)
            .map(|section| section.name.as_str()),
    }
}

pub(super) fn group_menu(s: &State, key: &Group) -> El {
    let Some(name) = group_name(s, key) else {
        return row()
            .w_full()
            .center_y()
            .gap(8.)
            .padding(8.)
            .child(badge("分组已移除", Tone::Neutral))
            .child(rune::el().grow(1.))
            .child(ghost("关闭").on_press(close));
    };
    let mut list = col().key("group-actions");
    let (rename, delete) = match key {
        Group::Project(id) => {
            let project = s.nav.catalog.project(id).unwrap();
            let scope = crate::sidebar::browser::Scope::Group(key.clone());
            list = list.child(command(
                &ic::SPEECH_BUBBLE,
                "查看全部会话",
                move |s, tx| {
                    crate::sidebar::browser::open(s, scope.clone(), tx);
                },
            ));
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
                    catalog::move_project(s, &id, before);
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

pub(super) fn edit(s: &mut State, target: Edit, name: &str, tx: &mut Tx) {
    let field = &mut s.nav.menu.name;
    *field = TextEdit::new(name);
    field.set_selection(0, field.text.len());
    show(s, Page::Edit(target));
    tx.focus("group-name", false);
}

pub(super) fn editor(s: &State, target: &Edit) -> El {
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
