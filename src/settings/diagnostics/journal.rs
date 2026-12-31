use super::{DISPLAY_LOG_LINES, bar, export, note, title};
use crate::{
    State,
    logging::{self, Entry},
    ui::{self, Tone},
};
use rune::{El, FileDialogOptions, ScrollSpec, Tx, col, el, row};
use std::sync::Arc;

const LEVELS: [&str; 5] = ["", "ERROR", "WARN", "INFO", "DEBUG"];

fn details(entry: &Entry) -> String {
    entry
        .fields
        .iter()
        .map(|(key, value)| match value.as_str() {
            Some(text) => format!("{key}={text}"),
            None => format!("{key}={value}"),
        })
        .collect::<Vec<_>>()
        .join("  ")
}

fn matches(entry: &Entry, level: usize, query: &str) -> bool {
    (level == 0 || entry.level == LEVELS[level])
        && (query.is_empty()
            || entry.module.contains(query)
            || entry.message.to_lowercase().contains(query)
            || details(entry).to_lowercase().contains(query))
}

fn json_lines(rows: &[Arc<Entry>]) -> String {
    let mut text = String::new();
    for entry in rows {
        text.push_str(&entry.json());
        text.push('\n');
    }
    text
}

fn open_folder(s: &mut State, tx: &mut Tx) {
    match logging::directory() {
        Ok(path) => {
            if let Err(error) = tx.open_path(path) {
                s.notices.report(error.to_string());
            }
        }
        Err(error) => s.notices.report(error.to_string()),
    }
}

fn controls(s: &State) -> El {
    let levels = ui::segments(
        "journal-level",
        &["全部", "错误", "警告", "信息", "调试"],
        s.panel.log_level,
        246.,
    )
    .segment_key(1, "journal-errors")
    .on_pick(|s: &mut State, i, _| s.panel.log_level = i);
    bar().child(ui::segmented(levels)).child(
        ui::search(
            &s.panel.log_search,
            "journal-search",
            "搜索模块、消息或字段",
        )
        .grow(1.)
        .shrink()
        .min_w(0.)
        .on_edit(|s: &mut State| &mut s.panel.log_search),
    )
}

fn line(entry: &Entry) -> El {
    let tone = match entry.level.as_str() {
        "ERROR" => Tone::Danger,
        "WARN" => Tone::Warning,
        "INFO" => Tone::Accent,
        _ => Tone::Neutral,
    };
    let time = chrono::DateTime::parse_from_rfc3339(&entry.timestamp)
        .map(|time| {
            time.with_timezone(&chrono::Local)
                .format("%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|_| entry.timestamp.clone());
    let header = row()
        .center_y()
        .w_full()
        .gap(6.)
        .child(ui::badge(&entry.level, tone))
        .child(ui::label(time, 11., 460.).color(ui::muted()))
        .child(
            ui::label(&entry.module, 12., 550.)
                .shrink()
                .truncate()
                .color(ui::muted()),
        );
    let mut body = col().w_full().gap(3.).child(header).child(
        ui::label(&entry.message, 12.5, 500.)
            .selectable(true)
            .wrap_anywhere(),
    );
    if !entry.fields.is_empty() {
        body = body.child(
            ui::label(details(entry), 11.5, 450.)
                .font(rune::TextStyle::new(11.5, 450.).mono())
                .selectable(true)
                .wrap_anywhere()
                .color(ui::muted()),
        );
    }
    body
}

pub(super) fn view(s: &State) -> El {
    let snapshot = logging::snapshot(s.waker.as_ref());
    let query = s.panel.log_search.text.trim().to_lowercase();
    let mut rows = snapshot.entries;
    rows.retain(|entry| matches(entry, s.panel.log_level, &query));
    let rows = Arc::new(rows);
    let total = rows.len();
    let start = total.saturating_sub(DISPLAY_LOG_LINES);
    let copy_rows = rows.clone();
    let actions = bar()
        .flex_wrap()
        .child(title("运行日志"))
        .child(ui::badge(format!("{total} 条"), Tone::Neutral))
        .child(el().grow(1.))
        .child(ui::ghost("打开目录").h(28.).on_press(open_folder))
        .child(
            ui::secondary("复制结果")
                .key("journal-copy")
                .h(28.)
                .disabled(total == 0)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    tx.copy(json_lines(&copy_rows));
                    s.toast("已复制筛选结果");
                }),
        );
    let mut panel = col().key("journal").w_full().gap(8.);
    let mut lines = col()
        .key("journal-rows")
        .w_full()
        .gap(10.)
        .max_h(260.)
        .scroll(ScrollSpec { stick_bottom: true })
        .selection_group(true);
    for entry in &rows[start..] {
        lines = lines.child(line(entry).key(format!("log-{}", entry.key)));
    }
    let actions = actions.child(
        ui::secondary("导出 JSONL")
            .h(28.)
            .disabled(total == 0)
            .on_press(move |_: &mut State, tx: &mut Tx| {
                export(
                    tx,
                    json_lines(&rows),
                    FileDialogOptions::new().filter("JSON Lines", &["jsonl"]),
                );
            }),
    );
    panel = panel.child(actions).child(controls(s));
    if let Some(error) = snapshot.error {
        panel = panel.child(
            ui::label(format!("最近一次日志读写错误，{error}"), 12., 500.)
                .key("log-error")
                .color(Tone::Danger.colors().2)
                .wrap_anywhere(),
        );
    }
    if snapshot.dropped > 0 {
        panel = panel.child(
            ui::badge(
                format!("写入队列已丢弃 {} 条", snapshot.dropped),
                Tone::Warning,
            )
            .key("log-dropped"),
        );
    }
    if total == 0 {
        return panel.child(note("暂无匹配的日志").key("log-empty"));
    }
    if start > 0 {
        panel = panel.child(
            note(format!(
                "显示最近 {DISPLAY_LOG_LINES} 条，复制和导出包含全部筛选结果。"
            ))
            .key("log-range"),
        );
    }
    panel.child(
        ui::inset(col())
            .key("log-inset")
            .w_full()
            .padding(8.)
            .child(lines),
    )
}
