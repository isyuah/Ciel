use super::*;
use crate::ChatId;

pub(super) fn conversation(s: &State, id: ChatId) -> El {
    let c = &s.sessions[id];
    let mut list = col().key("chat-actions");
    if s.prefs.tasks.enabled && !c.meta.archived && !c.meta.subagent {
        list = tasks::conversation(s, id, list);
    }
    if id != s.sessions.active {
        list = list.child(command(&ic::SPEECH_BUBBLE, "打开对话", move |s, tx| {
            s.select(id, tx)
        }));
    }
    if !c.workspace.project.as_os_str().is_empty() {
        list = directory(list, c.workspace.project.clone());
    }
    if c.meta.thread.is_none() {
        if !c.busy() && s.has_draft(c) {
            list = list.child(remove("清除草稿", Removal::Draft(id)));
        }
        return list;
    };
    let pinned = catalog::pinned(s, id);
    let unread = c.meta.unread;
    let archived = c.meta.archived;
    let running = c.busy() || c.waiting() || c.meta.status == "active";
    if running && !c.outbox.state.stopping() {
        list = list.child(command(&ic::STOP, "停止生成", move |s, _| {
            sync::stop(s, id)
        }));
    }
    if !archived && !s.prefs.tasks.enabled {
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
            if s.nav.menu.anchor == "chat-title" {
                s.start_rename(tx);
            } else {
                rename::begin_rename(s, id, tx);
            }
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
        .children((!s.prefs.tasks.enabled).then(|| {
            command(&ic::BULLET_LIST, "移动到分组…", move |s, tx| {
                show(s, Page::Sections(id));
                tx.focus(FILTER_KEY, false);
            })
            .key("move-to-section")
        }))
        .child(command(&ic::COPY, "复制会话 ID", move |s, tx| {
            tx.copy(s.sessions[id].meta.thread.clone().unwrap());
            s.toast("已复制会话 ID");
        }))
        .child(command(&ic::COPY, "复制为 Markdown", move |s, _| {
            super::super::export::copy(s, id, Default::default())
        }))
        .child(command(&ic::DOWNLOAD, "导出对话…", move |s, tx| {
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
