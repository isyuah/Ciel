use crate::{
    State,
    blocks::{Copies, Part},
    items::{Command, Detail, Item},
    ui,
};
use rune::{Color, El, TextStyle, col, row, text};
use rune_kit::diff::{
    self, DiffLabel, DiffLook, DiffRowKind, DiffState, DiffView, FileDiff, FileStatus, FoldRow,
};
use rune_kit::{AnsiLog, AnsiLogView, LogView, Markdown, MarkdownStyle, diff::DiffMode};
use rune_theme_opencode::kit;
use serde_json::Value;
use std::cell::OnceCell;

#[derive(Clone, Copy, Default)]
struct Theme {
    light: bool,
}
impl Theme {
    fn added(self) -> Color {
        Color::srgba(if self.light { 0xe6f5e9ff } else { 0x174132ff })
    }
    fn removed(self) -> Color {
        Color::srgba(if self.light { 0xfce8e5ff } else { 0x512b34ff })
    }
    fn paper(self) -> Color {
        Color::srgba(if self.light { 0xfbfbfcff } else { 0x17191fee })
    }
    fn look(self, size: f32) -> DiffLook {
        DiffLook::from_kit(kit(!self.light))
            .bg(self.paper())
            .added(
                self.added(),
                self.added(),
                Color::srgba(if self.light { 0xbfe8c8ff } else { 0x246948ff }),
            )
            .removed(
                self.removed(),
                self.removed(),
                Color::srgba(if self.light { 0xffc9c2ff } else { 0x803545ff }),
            )
            .code_font(TextStyle::new(size, 450.).mono().lh(size + 9.))
    }
}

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
    let mut caption = status(item).to_owned();
    if let Some(code) = item.exit_code
        && code != 0
    {
        caption.push_str(&format!(" · 退出码 {code}"));
    }
    if let Some(ms) = item.duration_ms {
        if !caption.is_empty() {
            caption.push_str(" · ");
        }
        caption.push_str(&duration(ms));
    }
    ui::label(caption, 12., 500.).color(if item.failed() {
        Color::srgba(0xffaaa1ff)
    } else {
        ui::muted()
    })
}
pub struct Change {
    pub path: String,
    moved_to: Option<String>,
    status: FileStatus,
    pub source: String,
    theme: Theme,
    counts: OnceCell<(usize, usize)>,
    // Keep collapsed history cheap. Build syntax and virtual rows on first expansion.
    view: OnceCell<Box<DiffState>>,
}

impl Change {
    pub fn list(changes: &Value) -> Vec<Self> {
        changes
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|change| {
                let kind = &change["kind"];
                let moved_to = kind["move_path"].as_str().map(str::to_owned);
                let status = match kind["type"].as_str() {
                    Some("add") => FileStatus::Added,
                    Some("delete") => FileStatus::Deleted,
                    _ if moved_to.is_some() => FileStatus::Renamed,
                    _ => FileStatus::Modified,
                };
                Some(Self {
                    path: change["path"].as_str()?.to_owned(),
                    moved_to,
                    status,
                    source: change["diff"].as_str()?.to_owned(),
                    theme: Theme::default(),
                    counts: OnceCell::new(),
                    view: OnceCell::new(),
                })
            })
            .collect()
    }

    pub fn counts(&self) -> (usize, usize) {
        *self.counts.get_or_init(|| match self.status {
            FileStatus::Added => (self.source.lines().count(), 0),
            FileStatus::Deleted => (0, self.source.lines().count()),
            _ => {
                let mut counts = (0, 0);
                for line in self.source.lines().skip_while(|l| !l.starts_with("@@")) {
                    if line.starts_with('+') {
                        counts.0 += 1;
                    }
                    if line.starts_with('-') {
                        counts.1 += 1;
                    }
                }
                counts
            }
        })
    }
    fn file(&self) -> Option<FileDiff> {
        let src = &self.source;
        // Codex sends whole contents for additions/deletions and unified hunks for updates.
        let mut file = match self.status {
            FileStatus::Added => FileDiff::from_texts(&self.path, "", src),
            FileStatus::Deleted => FileDiff::from_texts(&self.path, src, ""),
            _ if src.is_empty() => FileDiff::from_texts(&self.path, "", ""),
            _ => {
                let patch = if src.starts_with("@@ ") {
                    format!("--- a/file\n+++ b/file\n{src}")
                } else {
                    src.clone()
                };
                let file = diff::parse(&patch).into_iter().next()?;
                if file.hunks.is_empty() && !file.binary {
                    return None;
                }
                file
            }
        };
        file.old_path = (self.status != FileStatus::Added).then(|| self.path.clone());
        file.new_path = (self.status != FileStatus::Deleted)
            .then(|| self.moved_to.as_ref().unwrap_or(&self.path).clone());
        file.status = self.status;
        Some(file)
    }

    fn state(&self) -> &DiffState {
        self.view
            .get_or_init(|| Box::new(DiffState::new(self.file().into_iter().collect())))
    }
}

// Unstructured Markdown patches may contain fragments with no file or hunk headers.
pub fn fragment(source: &str) -> El {
    fragment_with(source, Theme::default(), 13.)
}
fn fragment_with(source: &str, theme: Theme, size: f32) -> El {
    let mut body = col()
        .w_full()
        .selection_group(true)
        .fill(theme.paper())
        .py(6.);
    for line in source.lines() {
        let (fill, ink) =
            if line.starts_with("@@") || line.starts_with("--- ") || line.starts_with("+++ ") {
                (
                    theme.paper(),
                    Color::srgba(if theme.light { 0x626267ff } else { 0xabb7ceff }),
                )
            } else if line.starts_with('+') {
                (
                    theme.added(),
                    Color::srgba(if theme.light { 0x176634ff } else { 0xa1efbdff }),
                )
            } else if line.starts_with('-') {
                (
                    theme.removed(),
                    Color::srgba(if theme.light { 0x9a302aff } else { 0xffb6b2ff }),
                )
            } else {
                (
                    theme.paper(),
                    Color::srgba(if theme.light { 0x29292cff } else { 0xe1e2e6ff }),
                )
            };
        body = body.child(
            text(line.to_owned())
                .font(TextStyle::new(size, 450.).mono().lh(size + 9.))
                .w_full()
                .min_h(22.)
                .px(12.)
                .wrap_anywhere()
                .selectable(true)
                .color(ink)
                .fill(fill),
        );
    }
    body.clip_rounded(10.)
}

fn patch(s: &State, chat: usize, item: usize, index: usize, copies: &Copies) -> El {
    let message = &s.chats[chat].history.items[item];
    let change = &message.changes[index];
    let state = change.state();
    let path = match &change.moved_to {
        Some(target) => format!("{} → {target}", change.path),
        None => change.path.clone(),
    };
    let label = match change.status {
        FileStatus::Added => "新增",
        FileStatus::Deleted => "删除",
        FileStatus::Renamed => "移动",
        _ => "修改",
    };
    let target = change.moved_to.as_deref().unwrap_or(&change.path);
    let path_button = crate::timeline::link(
        ui::label(&path, 13., 550.).shrink().truncate().help(path),
        target,
    );
    let mut header = row()
        .w_full()
        .center_y()
        .h(36.)
        .pl(12.)
        .pr(6.)
        .gap(8.)
        .child(ui::label(label, 12., 500.).color(ui::muted()))
        .child(path_button);
    let body = if let Some(file) = state.files().first() {
        header = header
            .child(
                ui::label(format!("+{}", file.additions()), 13., 600.)
                    .color(Color::srgba(0x7beba1ff)),
            )
            .child(
                ui::label(format!("−{}", file.deletions()), 13., 600.)
                    .color(Color::srgba(0xff9991ff)),
            );
        let split = state.mode() == DiffMode::Split;
        header = header.child(
            ui::button(if split { "统一" } else { "并排" })
                .focusable(true)
                .h(26.)
                .on_press(move |s: &mut State| {
                    let change = &mut s.chats[chat].history.items[item].changes[index];
                    change.view.get_mut().unwrap().set_mode(if split {
                        DiffMode::Unified
                    } else {
                        DiffMode::Split
                    });
                }),
        );
        let look = change.theme.look(s.prefs.code_size);
        let mut height = 0.0_f32;
        for row in 0..state.row_count() {
            height += match state.row_meta(row).unwrap().kind {
                DiffRowKind::FileHeader => 0.,
                DiffRowKind::FileNote => 40.,
                DiffRowKind::Gap(_) => 32.,
                DiffRowKind::Line => s.prefs.code_size + 9.,
            };
            if height >= 364. {
                break;
            }
        }
        let height = height.clamp(36., 364.);
        DiffView::new(
            move |s: &State| s.chats[chat].history.items[item].changes[index].state(),
            move |s: &mut State| {
                s.chats[chat].history.items[item].changes[index]
                    .view
                    .get_mut()
                    .unwrap()
            },
        )
        .key(format!("diff-{chat}-{}-{index}", message.key))
        .look(look)
        .header_height(0.)
        .scroll_bar(true)
        .fold_row(FoldRow::LineInfo)
        .labels(|label| match label {
            DiffLabel::UnmodifiedLines(n) | DiffLabel::UnchangedLines(n) => {
                Some(format!("{n} 行未修改"))
            }
            DiffLabel::MovedWithoutChanges => Some("仅移动文件".into()),
            DiffLabel::EmptyFile => Some("空文件".into()),
            DiffLabel::BinaryFile => Some("二进制文件".into()),
            _ => None,
        })
        .build(s, kit(!change.theme.light))
        .w_full()
        .h(height)
        .clip_rounded(10.)
    } else {
        fragment_with(&change.source, change.theme, s.prefs.code_size)
    };
    header = header.child(
        ui::button(if change.theme.light {
            "深色"
        } else {
            "浅色"
        })
        .h(26.)
        .focusable(true)
        .on_press(move |s: &mut State| {
            let theme = &mut s.chats[chat].history.items[item].changes[index].theme;
            theme.light = !theme.light;
        }),
    );
    let copy = copies.button(Part::Patch(index), "复制更改", move |s| {
        let change = &s.chats[chat].history.items[item].changes[index];
        change
            .state()
            .files()
            .first()
            .map_or_else(|| change.source.clone(), FileDiff::patch)
    });
    col()
        .w_full()
        .radius(12.)
        .fill(Color::BLACK.alpha(0.34))
        .child(header.child(rune::el().grow(1.)).child(copy.size(28., 28.)))
        .child(body)
}

impl Command {
    fn log(&self, item: &Item) -> &AnsiLog {
        self.log.get_or_init(|| {
            let mut log = AnsiLog::new().overwrite_cr(true);
            log.push(&item.body);
            if !item.live() {
                log.finish();
            }
            Box::new(log)
        })
    }
}

fn log(s: &State, chat: usize, index: usize) -> &AnsiLog {
    let item = &s.chats[chat].history.items[index];
    let Detail::Command(cmd) = &item.detail else {
        unreachable!()
    };
    cmd.log(item)
}

fn terminal(s: &State, chat: usize, index: usize, cmd: &Command) -> El {
    let item = &s.chats[chat].history.items[index];
    let mut body = col().w_full().gap(5.);
    let size = s.prefs.code_size;
    let font = TextStyle::new(size, 450.).mono().lh(size + 8.);
    body = body.child(
        text(item.title.trim_start_matches("运行  ").to_owned())
            .font(font)
            .wrap_anywhere()
            .selectable(true)
            .color(Color::WHITE),
    );
    for (process, input) in &cmd.interactions {
        let input = if input.is_empty() {
            "等待输出"
        } else {
            input
        };
        body = body.child(
            ui::label(format!("终端 {process}  ›  {input}"), size, 480.)
                .color(ui::muted())
                .selectable(true)
                .wrap_anywhere(),
        );
    }
    if item.body.is_empty() {
        return body.child(empty(item));
    }
    if let Some(highlight) = crate::search::highlight(s, index, &item.body) {
        return body.child(highlight);
    }
    let log = cmd.log(item);
    const PREVIEW: usize = 30;
    if log.line_count() > PREVIEW || item.body.len() > 16384 {
        let caption = if cmd.show_all {
            "收起输出".into()
        } else {
            format!("展开全部 · {} 行", log.line_count())
        };
        let toggle = ui::button(caption)
            .focusable(true)
            .on_press(move |s: &mut State| {
                if let Detail::Command(cmd) = &mut s.chats[chat].history.items[index].detail {
                    cmd.show_all = !cmd.show_all;
                }
            });
        if cmd.show_all {
            let view = LogView::new(move |s: &State| self::log(s, chat, index))
                .style(font)
                .plain()
                .height(440.)
                .scroll_bar()
                .wrap_anywhere(true)
                .selectable(true)
                .stick_bottom(item.live())
                .build(s, kit(true));
            return body.child(view).child(toggle);
        }
        let from = log.line_count().saturating_sub(PREVIEW);
        let mut preview = col().w_full().selection_group(true);
        let palette = rune_kit::AnsiPalette::from_kit(kit(true));
        for line in log.lines().skip(from) {
            let row = rune::rich(line.text().to_owned(), line.resolve_spans(&palette))
                .font(font)
                .color(ui::muted())
                .wrap_anywhere()
                .selectable(true);
            preview = preview.child(row);
        }
        return body
            .child(
                preview
                    .max_h(260.)
                    .scroll(rune::ScrollSpec { stick_bottom: true }),
            )
            .child(toggle);
    }
    body.child(
        AnsiLogView::new(log)
            .style(font)
            .wrap_anywhere(true)
            .plain()
            .selectable(true)
            .internal_scroll(false)
            .build(kit(true)),
    )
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

fn sources(search: &crate::items::Search, item: &Item) -> El {
    let mut panel = col().w_full().gap(5.);
    if !item.body.is_empty() {
        panel = panel.child(
            ui::label(&item.body, 14., 500.)
                .wrap_anywhere()
                .selectable(true),
        );
    }
    if !search.url.is_empty() {
        panel = panel.child(crate::timeline::link(ui::button(&search.url), &search.url));
    }
    for result in &search.results {
        let url = result["url"].as_str().or_else(|| result.as_str());
        let title = result["title"].as_str().or(url).unwrap_or_default();
        let mut card = col()
            .w_full()
            .radius(8.)
            .padding(9.)
            .gap(3.)
            .fill(Color::WHITE.alpha(0.06));
        if !title.is_empty() {
            card = card.child(ui::label(title, 13., 550.).truncate());
        }
        if let Some(snippet) = result["snippet"].as_str() {
            card = card.child(
                ui::label(snippet, 12., 450.)
                    .color(ui::muted())
                    .wrap_anywhere(),
            );
        }
        if let Some(url) = url.filter(|u| u.starts_with("https://") || u.starts_with("http://")) {
            if title != url {
                card = card.child(ui::label(url, 12., 450.).color(ui::muted()).truncate());
            }
            panel = panel.child(crate::timeline::link(card, url));
        } else {
            panel = panel.child(
                ui::label(format!("{result:#}"), 13., 450.)
                    .wrap_anywhere()
                    .selectable(true),
            );
        }
    }
    if search.results.is_empty() && search.url.is_empty() {
        panel = panel.child(
            ui::label(
                if item.live() {
                    "正在搜索…"
                } else {
                    "没有返回来源"
                },
                12.,
                450.,
            )
            .color(ui::muted()),
        );
    }
    panel
}

fn agents(s: &State, targets: &[crate::items::Agent], model: &str, effort: &str) -> El {
    let mut panel = col().w_full().gap(4.);
    if targets.is_empty() && !model.is_empty() {
        panel = panel.child(ui::label(format!("{model} {effort}"), 13., 450.).color(ui::muted()));
    }
    for target in targets {
        let thread = target.thread.clone();
        let child = s.rpc.threads.get(&thread).map(|&id| &s.chats[id]);
        let name = child
            .map(|c| c.name.as_str())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| {
                if target.path.is_empty() {
                    &thread
                } else {
                    &target.path
                }
            });
        let status = match target.status.as_str() {
            "started" | "pendingInit" => "启动中",
            "interacted" => "已交互",
            "interrupted" => "已中断",
            "completed" => "已完成",
            "running" => "进行中",
            "errored" => "失败",
            "notFound" => "未找到",
            "shutdown" => "已关闭",
            other => other,
        };
        let model = if model.is_empty() {
            child
                .and_then(|c| c.resolved_model.as_deref().or(c.options.model.as_deref()))
                .unwrap_or_default()
        } else {
            model
        };
        let role = s
            .timeline
            .agent_roles
            .get(&thread)
            .map_or("", String::as_str);
        let details = [name, role, model, effort, status]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        panel = panel.child(
            ui::button(details)
                .focusable(true)
                .help(&thread)
                .on_press(move |s: &mut State| s.open_thread(&thread)),
        );
        if !target.message.is_empty() {
            panel = panel.child(
                ui::label(&target.message, 13., 460.)
                    .wrap_anywhere()
                    .selectable(true)
                    .color(ui::muted()),
            );
        }
    }
    panel
}

fn result(s: &State, chat: usize, index: usize, copies: &Copies) -> El {
    let item = &s.chats[chat].history.items[index];
    let style = MarkdownStyle::from_kit(kit(true))
        .body_font(TextStyle::new(s.prefs.font_size - 1., 450.).lh(s.prefs.font_size + 8.))
        .code_block_font(
            TextStyle::new(s.prefs.code_size, 450.)
                .mono()
                .lh(s.prefs.code_size + 8.),
        )
        .text(ui::muted());
    if let Detail::Reasoning { content, .. } = &item.detail {
        let mut panel = col().w_full().gap(7.);
        if item.body.is_empty() && content.is_empty() {
            return empty(item);
        }
        for value in [&item.body, content]
            .into_iter()
            .filter(|v| !v.trim().is_empty())
        {
            let text = crate::search::highlight(s, index, value).unwrap_or_else(|| {
                crate::links::wire(Markdown::borrowed(), s, index)
                    .wrap_anywhere(true)
                    .selectable(true)
                    .render_str(&style, value)
            });
            panel = panel.child(text);
            if item.body == *content {
                break;
            }
        }
        return panel;
    }
    let mut head = row().w_full().center_y().gap(7.).min_h(28.);
    let title = match &item.detail {
        Detail::Search(search) => search.action.clone(),
        Detail::Command(cmd) => {
            let cwd = std::path::Path::new(&cmd.cwd);
            let relative = cwd.strip_prefix(&s.chats[chat].project).unwrap_or(cwd);
            if cmd.cwd.is_empty() {
                "运行结果".into()
            } else if relative.as_os_str().is_empty() {
                "工作目录 · .".into()
            } else {
                format!("工作目录 · {}", relative.display())
            }
        }
        _ if item.failed() => "错误信息".into(),
        _ => "执行结果".into(),
    };
    head = head
        .child(
            ui::label(&title, 12., 520.)
                .help(title)
                .color(ui::muted())
                .grow(1.)
                .shrink()
                .truncate(),
        )
        .child(badge(item));
    if !item.body.is_empty() {
        head = head.child(
            copies
                .button(Part::Output, "复制输出", move |s| {
                    let item = &s.chats[chat].history.items[index];
                    if let Detail::Command(cmd) = &item.detail {
                        cmd.log(item).plain_text()
                    } else {
                        item.body.clone()
                    }
                })
                .size(27., 27.),
        );
    }
    let mut panel = col()
        .w_full()
        .radius(12.)
        .continuous_corners()
        .fill(Color::BLACK.alpha(0.31))
        .px(13.)
        .pt(6.)
        .pb(12.)
        .gap(5.);
    if let Detail::Tool {
        arguments,
        show_input,
        ..
    } = &item.detail
    {
        panel = panel.child(
            ui::button(if *show_input {
                "▾  输入参数"
            } else {
                "▸  输入参数"
            })
            .focusable(true)
            .on_press(move |s: &mut State| {
                if let Detail::Tool { show_input, .. } =
                    &mut s.chats[chat].history.items[index].detail
                {
                    *show_input = !*show_input;
                }
            }),
        );
        if *show_input {
            panel = panel.child(
                Markdown::new(format!("~~~json\n{arguments}\n~~~"))
                    .selectable(true)
                    .wrap_anywhere(true)
                    .render(&style),
            );
        }
    }
    panel = panel.child(head);
    match &item.detail {
        Detail::Command(cmd) => return panel.child(terminal(s, chat, index, cmd)),
        Detail::Search(search) => return panel.child(sources(search, item)),
        Detail::Agents {
            targets,
            model,
            effort,
        } => panel = panel.child(agents(s, targets, model, effort)),
        _ => (),
    }
    if !item.user_parts.is_empty() {
        panel = panel.child(crate::timeline::parts(s, &item.user_parts, &item.key));
    }
    if !item.body.trim().is_empty() {
        let value = crate::search::highlight(s, index, &item.body).unwrap_or_else(|| {
            text(item.body.clone())
                .font(
                    TextStyle::new(s.prefs.code_size, 450.)
                        .lh(s.prefs.code_size + 8.)
                        .mono(),
                )
                .color(ui::muted())
                .wrap_anywhere()
                .selectable(true)
        });
        panel = panel.child(value);
    } else if item.user_parts.is_empty()
        && !matches!(&item.detail,Detail::Agents{targets,..} if !targets.is_empty())
    {
        panel = panel.child(empty(item));
    }
    panel
}
pub fn view(s: &State, chat: usize, index: usize) -> El {
    let item = &s.chats[chat].history.items[index];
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

#[test]
fn a_live_patch_replaces_the_previous_file_set_and_survives_completion() {
    use crate::items::{History, Item};
    use serde_json::json;
    let mut h = History::default();
    let event = json!({"id":"edit", "type":"fileChange", "changes":[]});
    h.snapshot(Item::parse("turn", &event, true).unwrap());
    let changes = json!([
        {"path":"a.rs", "kind":{"type":"update", "move_path":"b.rs"}, "diff":"@@ -8,2 +8,2 @@\n fn f() {\n-before\n+after\n"},
        {"path":"c.rs", "kind":{"type":"add"}, "diff":"a\nb\n"},
        {"path":"d.rs", "kind":{"type":"delete"}, "diff":"c\n"}
    ]);
    h.patch_updated("turn", "edit", &json!([changes[1]]));
    h.patch_updated("turn", "edit", &changes);
    h.snapshot(Item::parse("turn", &event, false).unwrap());
    h.patch_updated("turn", "edit", &json!([]));
    let changes = &h.items[0].changes;
    assert_eq!(changes.len(), 3);
    let moved = &changes[0].state().files()[0];
    assert_eq!(moved.path(), "b.rs");
    assert_eq!(moved.hunks[0].lines[1].old, Some(9));
    assert_eq!((moved.additions(), moved.deletions()), (1, 1));
    assert_eq!(changes[1].state().files()[0].additions(), 2);
    assert_eq!(changes[2].state().files()[0].deletions(), 1);
}

#[test]
fn long_patch_scrolls_to_its_last_line_inside_the_timeline() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    let data = serde_json::json!({"type":"fileChange","id":"patch", "changes":[
        {"path":"test.txt","kind":{"type":"add"},"diff":"line\n".repeat(150)}
    ]});
    let mut item = crate::items::Item::parse("turn", &data, false).unwrap();
    item.group_open = true;
    item.expanded = true;
    rt.state.chats[0].history.snapshot(item);
    rt.frame(0.);
    let (x, y) = rt.find("diff-0-turn/patch-0").unwrap();
    let header = rt.find("detail-turn/patch").unwrap();
    let visible = |s: &State| {
        s.current().history.items[0].changes[0]
            .state()
            .visible_rows()
    };
    let last = rt.state.current().history.items[0].changes[0]
        .state()
        .row_count()
        - 1;
    assert!(!visible(&rt.state).contains(&last));
    rt.wheel(x, y, -4000.);
    rt.frame(1. / 60.);
    rt.settle_all();
    rt.frame(1. / 60.);
    assert!(
        visible(&rt.state).contains(&last),
        "{:?}",
        visible(&rt.state)
    );
    assert_eq!(rt.find("detail-turn/patch").unwrap(), header);
}
