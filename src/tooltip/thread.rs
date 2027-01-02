use super::*;
use crate::{chat::Chat, git, items::Kind};
use chrono::{DateTime, Local};
use rune::col;

pub fn thread_panel(s: &State, id: ChatId, panel: El) -> El {
    let chat = &s.sessions[id];
    let (status, tone) = status(s, chat);
    let title = chat.title();
    let first = chat.prompt_preview();
    let show_first = !first.is_empty() && first != title;
    let mut panel = panel.child(
        row()
            .key("thread-heading")
            .w_full()
            .gap(8.)
            .center_y()
            .child(icon(&ic::NEW_SESSION, 15.).color(accent()))
            .child(
                label(title, 14., 620.)
                    .grow(1.)
                    .min_w(0.)
                    .shrink()
                    .wrap_anywhere()
                    .selectable(true),
            )
            .child(badge(status, tone)),
    );
    if show_first {
        panel = panel.child(snippet("首问", &first).key("first-prompt"));
    }
    if let Some((role, body)) = recent(chat, excerpt(chat.first_prompt())) {
        panel = panel.child(snippet(role, body).key("recent-message"));
    }

    let (caption, time) = match s.visited_at(id) {
        Some(time) => ("最近访问", time),
        None => ("最近更新", chat.meta.updated),
    };
    let date = DateTime::from_timestamp(time, 0).filter(|_| time > 0);
    let path = chat.workspace.project.to_string_lossy();
    let branch = &chat.workspace.branch;
    let files = changed_files(s, id);
    if date.is_none()
        && path.is_empty()
        && branch.is_empty()
        && files.is_empty()
        && !chat.turn_state.has_diff
    {
        return panel;
    }
    let mut details = col().w_full().gap(5.);
    if let Some(dt) = date {
        let local = dt
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M")
            .to_string();
        details = details.child(kv_text(caption, local).key("time"));
    }
    if !path.is_empty() {
        details = details.child(detail(&ic::FOLDER, path.trim_start_matches(r"\\?\")).key("path"));
    }
    if !branch.is_empty() {
        details = details.child(detail(&ic::BRANCH, branch).key("branch"));
    }
    if !files.is_empty() {
        details = details.child(detail(&ic::EDIT, &files).key("changes"));
    } else if chat.turn_state.has_diff {
        details = details.child(detail(&ic::EDIT, "有文件改动").key("changes"));
    }
    panel
        .child(rule().key("thread-divider"))
        .child(details.key("thread-details"))
}

fn status(s: &State, chat: &Chat) -> (&'static str, Tone) {
    if chat.meta.status == "waitingOnUserInput"
        || chat
            .turn_state
            .approvals
            .iter()
            .any(|request| request.is_question())
    {
        ("等待输入", Tone::Warning)
    } else if chat.waiting() {
        ("等待审批", Tone::Warning)
    } else if chat.turn_state.failed || chat.meta.status == "systemError" {
        ("出错", Tone::Danger)
    } else if chat.turn_state.compacting {
        ("压缩中", Tone::Accent)
    } else if chat.busy() || chat.meta.status == "active" {
        ("进行中", Tone::Accent)
    } else if chat.meta.archived {
        ("已归档", Tone::Neutral)
    } else if s.has_draft(chat) {
        ("草稿", Tone::Accent)
    } else if chat.meta.subagent && chat.meta.status == "idle" {
        ("已完成", Tone::Success)
    } else {
        ("空闲", Tone::Neutral)
    }
}

// A pasted prompt can span megabytes. Bound duplicate checks as well as layout.
fn excerpt(text: &str) -> &str {
    text[..text.floor_char_boundary(1024)].trim()
}

fn recent<'a>(chat: &'a Chat, first: &str) -> Option<(&'static str, &'a str)> {
    let history = &chat.history;
    if let Some((index, item)) = history
        .items
        .iter()
        .enumerate()
        .rev()
        .find(|(_, item)| item.kind != Kind::Notice)
        && history.is_final(index, chat.turn_state.id.as_deref())
    {
        let reply = excerpt(&item.body);
        if !reply.is_empty() {
            return Some(("最近回复", reply));
        }
    }
    let question = excerpt(&history.items[*history.prompts.last()?].body);
    (!question.is_empty() && question != first).then_some(("最近提问", question))
}

fn changed_files(s: &State, id: ChatId) -> String {
    let mut names = Vec::new();
    for path in git::cached_change_paths(s, id).take(64) {
        let name = path.rsplit(['/', '\\']).next().unwrap();
        if name.is_empty() || names.contains(&name) {
            continue;
        }
        if names.len() == 3 {
            return format!("{}…", names.join("、"));
        }
        names.push(name);
    }
    names.join("、")
}

fn snippet(role: &str, body: &str) -> El {
    col()
        .w_full()
        .gap(3.)
        .child(label(role, 12., 560.).color(accent()))
        .child(description(body, 140).max_lines(3))
}

fn detail(symbol: &'static Icon, caption: &str) -> El {
    row()
        .w_full()
        .center_y()
        .gap(7.)
        .child(icon(symbol, 13.).color(muted()))
        .child(
            label(caption, 12., 500.)
                .color(muted())
                .min_w(0.)
                .shrink()
                .wrap_anywhere()
                .max_lines(2)
                .selectable(true),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preview_distinguishes_a_partial_page_and_drops_evicted_details_without_loading() {
        let (mut s, requests) = crate::test_support::connected();
        s.register(&json!({"id":"thread"}));
        let id = s.sessions.threads["thread"];
        let chat = &mut s.sessions[id];
        chat.history.loaded = true;
        for item in [
            json!({"id":"q","type":"userMessage","content":[{"type":"text","text":"后续提问"}]}),
            json!({"id":"f","type":"fileChange","status":"completed","changes":[
                {"path":"src/old.rs","kind":{"move_path":"src/new.rs"},"diff":""}
            ]}),
            json!({"id":"a","type":"agentMessage","phase":"final_answer","text":"处理完毕"}),
        ] {
            chat.history.event(
                "item/completed",
                &json!({"turnId":"last","item":item}),
                false,
            );
        }
        assert_eq!(chat.title(), "后续提问");
        assert_eq!(recent(chat, chat.first_prompt()).unwrap().1, "处理完毕");

        chat.history.cursor = Some("older".into());
        assert_eq!(chat.title(), "未命名对话");
        chat.meta.preview = "首条原文".into();
        assert_eq!(chat.first_prompt(), "首条原文");
        assert_eq!(recent(chat, chat.first_prompt()).unwrap().1, "处理完毕");
        assert_eq!(changed_files(&s, id), "new.rs");
        let _ = thread_panel(&s, id, col());

        s.discard_history(id);
        git::trim_history(&mut s, id);
        let chat = &s.sessions[id];
        assert_eq!(chat.first_prompt(), "首条原文");
        assert!(recent(chat, chat.first_prompt()).is_none());
        assert!(changed_files(&s, id).is_empty());
        let _ = thread_panel(&s, id, col());
        assert!(requests.try_recv().is_err());
    }
}
