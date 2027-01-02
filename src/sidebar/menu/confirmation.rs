use super::*;

pub(super) fn save(s: &mut State) {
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

pub(super) fn remove(title: &str, target: Removal) -> El {
    command(&ic::TRASH, title, move |s, _| {
        show(s, Page::Confirm(target.clone()))
    })
}

pub(super) fn confirm(s: &State, target: &Removal) -> El {
    let message = match target {
        Removal::Chat(id) => format!(
            "永久删除对话“{}”及其草稿？此操作无法撤销。",
            s.sessions[*id].title()
        ),
        Removal::Draft(_) => "清除这份草稿和附件？".into(),
        Removal::Group(key) => {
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
                                Removal::Chat(id) => {
                                    sync::lifecycle(s, *id, sync::Lifecycle::Delete)
                                }
                                Removal::Draft(id) => {
                                    if s.sessions[*id].meta.thread.is_none()
                                        && !s.sessions[*id].busy()
                                    {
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
