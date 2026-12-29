use crate::{
    State,
    blocks::{Copies, Part},
    items::{Activity, Kind},
    ui,
};
use rune::{Color, El, TextStyle, col, row, text};
use rune_kit::diff::{
    self, DiffLabel, DiffLook, DiffRowKind, DiffState, DiffView, FileDiff, FileStatus, FoldRow,
};
use rune_theme_opencode::{icons as ic, kit};
use serde_json::Value;
use std::cell::OnceCell;

fn added() -> Color {
    Color::srgba(0xe6f5e9ff)
}
fn removed() -> Color {
    Color::srgba(0xfce8e5ff)
}
fn paper() -> Color {
    Color::srgba(0xfbfbfcff)
}

pub struct Change {
    path: String,
    moved_to: Option<String>,
    status: FileStatus,
    source: String,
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
                    view: OnceCell::new(),
                })
            })
            .collect()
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
    let mut body = col().w_full().selection_group(true).fill(paper()).py(6.);
    for line in source.lines() {
        let (fill, ink) =
            if line.starts_with("@@") || line.starts_with("--- ") || line.starts_with("+++ ") {
                (Color::srgba(0xf2f2f3ff), Color::srgba(0x626267ff))
            } else if line.starts_with('+') {
                (added(), Color::srgba(0x176634ff))
            } else if line.starts_with('-') {
                (removed(), Color::srgba(0x9a302aff))
            } else {
                (paper(), Color::srgba(0x29292cff))
            };
        body = body.child(
            text(line.to_owned())
                .font(TextStyle::new(13., 450.).mono().lh(22.))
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
    let mut header = row()
        .w_full()
        .center_y()
        .h(36.)
        .pl(12.)
        .pr(6.)
        .gap(8.)
        .child(ui::label(label, 12., 500.).color(ui::muted()))
        .child(ui::label(&path, 13., 550.).shrink().truncate().help(path));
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
        let look = DiffLook::from_kit(kit(false))
            .bg(paper())
            .added(added(), added(), Color::srgba(0xbfe8c8ff))
            .removed(removed(), removed(), Color::srgba(0xffc9c2ff))
            .code_font(TextStyle::new(13., 450.).mono().lh(22.));
        let mut height = 0.0_f32;
        for row in 0..state.row_count() {
            height += match state.row_meta(row).unwrap().kind {
                DiffRowKind::FileHeader => 0.,
                DiffRowKind::FileNote => 40.,
                DiffRowKind::Gap(_) => 32.,
                DiffRowKind::Line => 22.,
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
        .build(s, kit(false))
        .w_full()
        .h(height)
        .clip_rounded(10.)
    } else {
        fragment(&change.source)
    };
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

fn result(s: &State, chat: usize, index: usize, copies: &Copies) -> El {
    let item = &s.chats[chat].history.items[index];
    let body = if item.body.is_empty() {
        if item.live() {
            "进行中…"
        } else {
            "无输出"
        }
    } else {
        &item.body
    };
    let text = text(body.to_owned())
        .font(TextStyle::new(13., 450.).lh(21.).mono())
        .color(ui::muted())
        .wrap_anywhere()
        .selectable(true);
    if item.kind == Kind::Work(Activity::Think) {
        return text;
    }
    let mut header = row()
        .w_full()
        .h(28.)
        .center_y()
        .gap(7.)
        .child(rune::icon(&ic::TERMINAL, 15.).color(ui::muted()))
        .child(ui::label("运行结果", 12., 520.).color(ui::muted()).grow(1.));
    if let Some(code) = item.exit_code {
        let (caption, color) = if code == 0 {
            ("成功".into(), Color::srgba(0x9be4b0ff))
        } else {
            (format!("退出码 {code}"), Color::srgba(0xffaaa1ff))
        };
        header = header.child(ui::label(caption, 12., 520.).color(color));
    }
    if !item.body.is_empty() {
        header = header.child(
            copies
                .button(Part::Output, "复制输出", move |s| {
                    s.chats[chat].history.items[index].body.clone()
                })
                .size(28., 28.),
        );
    }
    col()
        .w_full()
        .radius(12.)
        .continuous_corners()
        .fill(Color::BLACK.alpha(0.38))
        .px(13.)
        .pt(6.)
        .pb(12.)
        .gap(4.)
        .child(header)
        .child(text)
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
