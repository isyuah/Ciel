use super::{Disposition, Status, list::Task};
use crate::sidebar::{catalog, rows::relative};
use crate::{ChatId, State, ui::*};
use rune::{Color, El, Icon, el, icon, row};
use rune_theme_opencode::icons as ic;
use std::hash::{DefaultHasher, Hash, Hasher};

pub(in crate::sidebar) static PIN: Icon = Icon {
    name: "ciel-task-pin",
    view: 16.,
    body: r#"<path d="M9 1.5 14.5 7l-2 .5-3 3-.5 3-6.5-6.5 3-.5 3-3Z" fill="currentColor"/><path d="m6 10-4.5 4.5" stroke="currentColor" stroke-linecap="round" stroke-width="1.4"/>"#,
};

pub(in crate::sidebar) static CLOCK: Icon = Icon {
    name: "ciel-task-clock",
    view: 16.,
    body: r#"<circle cx="8" cy="8" r="6.4" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M8 4.4V8l2.7 1.6" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" stroke-linecap="round"/>"#,
};

pub(super) static UNCHECKED: Icon = Icon {
    name: "ciel-task-unchecked",
    view: 16.,
    body: r#"<circle cx="8" cy="8" r="6.4" fill="none" stroke="currentColor"/>"#,
};

fn secondary_ink() -> Color {
    Color::WHITE.alpha(if is_solid() { 0.6 } else { 0.78 })
}

pub(super) fn pending(count: crate::drafts::Pending, compact: bool) -> Option<El> {
    if count.empty() {
        return None;
    }
    let mut tags = row().key("pending").center_y().gap(4.);
    if count.drafts != 0 {
        let help = format!("{} 份草稿", count.drafts);
        let tag = if compact {
            icon(&ic::PENCIL_LINE, 14.).color(Tone::Accent.ink())
        } else {
            let text = if count.drafts == 1 {
                "草稿".to_owned()
            } else {
                help.clone()
            };
            badge(text, Tone::Accent).px(5.).h(18.)
        };
        tags = tags.child(tag.key("drafts").help(help));
    }
    if count.queued != 0 {
        let help = format!("{} 条消息待发送", count.queued);
        let tag = if compact {
            signal(
                &count.queued.to_string(),
                icon(&ic::BULLET_LIST, 14.),
                Tone::Warning,
            )
        } else {
            badge(format!("待发送 {}", count.queued), Tone::Warning)
                .px(5.)
                .h(18.)
        };
        tags = tags.child(tag.key("queued").help(help));
    }
    Some(tags)
}

fn monogram(name: &str) -> El {
    let mut parts = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty());
    let Some(word) = parts.next() else {
        return icon(&ic::FOLDER, 18.).color(muted());
    };
    let mut letters = word.chars();
    let first = letters.next().unwrap();
    let mut initials = first.to_ascii_uppercase().to_string();
    if first.is_ascii() {
        let second = parts
            .next()
            .and_then(|part| part.chars().next())
            .or_else(|| letters.clone().find(char::is_ascii_uppercase))
            .or_else(|| letters.next());
        if let Some(c) = second.filter(char::is_ascii) {
            initials.push(c.to_ascii_uppercase());
        }
    }
    let colors = [
        0x81dacaff, 0xf3b695ff, 0xb9a7f9ff, 0x94c4ffff, 0xe7cd84ff, 0xf4a7c7ff, 0xb0de91ff,
    ];
    let mut hash = DefaultHasher::new();
    name.hash(&mut hash);
    let ink = Color::srgba(colors[hash.finish() as usize % colors.len()]);
    el().size(19., 19.)
        .center()
        .radius(5.)
        .fill(ink.alpha(0.18))
        .child(label(initials, if first.is_ascii() { 9.5 } else { 11.5 }, 660.).color(ink))
}

pub(super) fn project(s: &State, id: ChatId, pinned: bool) -> El {
    let chat = &s.sessions[id];
    let mut name = catalog::project_name(s, id);
    if name.is_empty() {
        name = chat
            .workspace
            .project
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
    }
    let mark = if chat.meta.subagent {
        icon(&ic::FORK, 17.).color(muted())
    } else if name.is_empty() {
        icon(&ic::FOLDER, 17.).color(muted())
    } else {
        monogram(&name)
    };
    if name.is_empty() {
        name = "无项目".into();
    }
    row()
        .w_full()
        .h(23.)
        .center_y()
        .gap(5.)
        .child(mark.key("mark"))
        .children(pinned.then(|| icon(&PIN, 12.).key("pinned").color(muted()).help("已置顶")))
        .child(
            label(&name, 12.5, 510.)
                .key("project")
                .color(muted())
                .min_w(0.)
                .grow(1.)
                .shrink()
                .truncate_middle()
                .help_when_truncated(name),
        )
}

pub(super) fn branch(name: &str) -> El {
    row()
        .key("branch")
        .w_full()
        .h(17.)
        .center_y()
        .gap(4.)
        .child(icon(&ic::BRANCH, 13.).color(secondary_ink()))
        .child(
            label(name, 12., 460.)
                .color(secondary_ink())
                .min_w(0.)
                .shrink()
                .truncate_middle()
                .help_when_truncated(name),
        )
}

fn signal(name: &str, symbol: El, tone: Tone) -> El {
    row()
        .center_y()
        .gap(3.)
        .child(symbol.color(tone.ink()))
        .child(label(name, 11.5, 530.).color(tone.ink()))
}

pub(super) fn status(task: Option<&Task>, status: Status, now: i64, updated: i64) -> El {
    if let Some(task) = task {
        if let Disposition::Later(due) = task.item.disposition {
            return signal(&super::due_label(due), icon(&CLOCK, 14.), Tone::Accent);
        }
        if task.item.reminded && status < Status::Error {
            return signal("已到期", icon(&CLOCK, 14.), Tone::Warning);
        }
    }
    match status {
        Status::Idle => label(relative(updated, now), 11.5, 460.).color(secondary_ink()),
        Status::Unread => signal("待查看", icon(&ic::CIRCLE_CHECK, 14.), Tone::Success),
        _ => {
            let (name, tone) = status.style();
            signal(name, status.icon(14.), tone)
        }
    }
}
