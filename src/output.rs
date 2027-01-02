use crate::ChatId;
use crate::{
    State,
    blocks::{Copies, Part},
    items::{Change, Command, Detail, Item},
    ui,
};
use rune::{Color, El, TextStyle, col, row, text};
use rune_kit::diff::{
    self, DiffLabel, DiffLook, DiffRowKind, DiffState, DiffView, FileDiff, FileStatus, FoldRow,
};
use rune_kit::{AnsiLog, AnsiLogView, LogView, Markdown, MarkdownStyle, diff::DiffMode};
use rune_theme_opencode::kit;

mod patch;
mod result;
mod sources;
mod terminal;
#[cfg(test)]
mod tests;

pub use patch::fragment;
use patch::patch;
use result::result;
use sources::sources;
use terminal::terminal;
pub fn duration(ms: u64) -> String {
    match ms {
        0..1000 => format!("{ms} ms"),
        1000..60000 => format!("{:.1} 秒", ms as f64 / 1000.),
        _ => format!("{} 分 {} 秒", ms / 60000, ms % 60000 / 1000),
    }
}

pub fn status(item: &Item) -> &str {
    if matches!(item.detail, Detail::Patch) {
        return match item.status.as_str() {
            "inProgress" => "应用中",
            "completed" => "已应用",
            "failed" => "失败",
            "declined" => "已拒绝",
            _ if item.live() => "应用中",
            other => other,
        };
    }
    if item.failed() && item.exit_code.is_some_and(|n| n != 0) {
        return "失败";
    }
    match item.status.as_str() {
        "inProgress" | "running" => "进行中",
        "completed" => "已完成",
        "failed" | "errored" => "失败",
        "declined" => "已拒绝",
        "interrupted" => "已中断",
        "blocked" => "已阻止",
        "stopped" => "已停止",
        "started" => "已启动",
        "interacted" => "已交互",
        "" if item.live() => "进行中",
        "" if item.exit_code == Some(0) => "成功",
        other => other,
    }
}

pub fn badge(item: &Item) -> El {
    let mut strip = row().center_y().gap(6.);
    let st = status(item);
    if !st.is_empty() {
        let tone = if item.failed() {
            ui::Tone::Danger
        } else if item.live() {
            ui::Tone::Accent
        } else if matches!(item.status.as_str(), "declined" | "interrupted" | "blocked") {
            ui::Tone::Warning
        } else {
            ui::Tone::Neutral
        };
        strip = strip.child(ui::badge(st, tone).h(19.).px(6.));
    }
    if let Some(code) = item.exit_code
        && code != 0
    {
        strip = strip.child(
            ui::badge(format!("退出码 {code}"), ui::Tone::Danger)
                .h(19.)
                .px(6.),
        );
    }
    if let Some(ms) = item.duration_ms {
        strip = strip.child(ui::label(duration(ms), 11.5, 480.).color(ui::muted()));
    }
    strip
}
fn empty(item: &Item) -> El {
    let value = if item.live() {
        "进行中…"
    } else if item.failed() {
        "操作未完成"
    } else {
        "无输出"
    };
    ui::label(value, 13., 460.).color(ui::muted())
}

pub fn view(s: &State, chat: ChatId, index: usize) -> El {
    let item = &s.sessions[chat].history.items[index];
    let copies = s.copies.message(format!("{chat}/{}", item.key));
    let mut stack = col().w_full().gap(8.);
    for f in 0..item.changes.len() {
        stack = stack.child(patch(s, chat, index, f, &copies));
    }
    if item.changes.is_empty() || !item.body.trim().is_empty() {
        stack = stack.child(result(s, chat, index, &copies));
    }
    stack
}
