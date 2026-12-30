use super::*;
use rune_kit::diff::FileStatus;
use std::rc::Rc;

#[derive(Default)]
pub(super) struct Preview {
    legacy: Option<Rc<Patch>>,
}
#[derive(Default)]
struct Patch {
    files: usize,
    added: usize,
    removed: usize,
    rows: Vec<(Line, String)>,
}
#[derive(Clone, Copy)]
enum Line {
    File,
    Add,
    Delete,
    Hunk,
    Context,
}

impl Patch {
    fn add(&mut self, path: &str, moved: Option<&str>, status: FileStatus, source: &str) {
        self.files += 1;
        let label = match status {
            FileStatus::Added => "新增",
            FileStatus::Deleted => "删除",
            FileStatus::Renamed => "移动",
            _ => "修改",
        };
        let mut title = format!("{label}  {path}");
        if let Some(target) = moved {
            title.push_str(&format!(" → {target}"));
        }
        self.rows.push((Line::File, title));
        let mut in_hunk = false;
        for line in source.lines() {
            let (kind, prefix) = match status {
                FileStatus::Added => (Line::Add, "+"),
                FileStatus::Deleted => (Line::Delete, "-"),
                _ if line.starts_with("@@") => {
                    in_hunk = true;
                    (Line::Hunk, "")
                }
                _ if !in_hunk && (line.starts_with("--- ") || line.starts_with("+++ ")) => {
                    (Line::Hunk, "")
                }
                _ if line.starts_with('+') => (Line::Add, ""),
                _ if line.starts_with('-') => (Line::Delete, ""),
                _ => (Line::Context, ""),
            };
            self.added += usize::from(matches!(kind, Line::Add));
            self.removed += usize::from(matches!(kind, Line::Delete));
            self.rows.push((kind, format!("{prefix}{line}")));
        }
    }
    fn line(&self, i: usize) -> El {
        let (kind, text) = &self.rows[i];
        let (bg, fg) = match kind {
            Line::File => (0x2b2b2bff, 0xffffffff),
            Line::Hunk => (0x222c36ff, 0xa9cdffff),
            Line::Add => (0x15372cff, 0xacf2c8ff),
            Line::Delete => (0x42242aff, 0xffb8b8ff),
            Line::Context => (0x1a1a1aff, 0xd7dae1ff),
        };
        rune::text(text.clone())
            .font(TextStyle::new(12.5, 490.).mono().lh(20.))
            .px(9.)
            .w_full()
            .min_h(20.)
            .selectable(true)
            .wrap_anywhere()
            .color(Color::srgba(fg))
            .fill(Color::srgba(bg))
    }
}
fn stats(files: usize, added: usize, removed: usize) -> El {
    row()
        .center_y()
        .gap(7.)
        .child(detail(format!("{files} 个文件")))
        .child(
            ui::label(format!("+{added}"), 12., 560.)
                .color(Color::srgba(0x98e3beff))
                .radius(6.)
                .px(6.)
                .py(3.)
                .fill(Color::srgba(0x36c67b1a)),
        )
        .child(
            ui::label(format!("−{removed}"), 12., 560.)
                .color(Color::srgba(0xffafb2ff))
                .radius(6.)
                .px(6.)
                .py(3.)
                .fill(Color::srgba(0xe5484d22)),
        )
}
impl Preview {
    pub fn new(p: &Value) -> Self {
        let legacy = p["fileChanges"].as_object().map(|files| {
            let mut patch = Patch::default();
            for (path, change) in files {
                let moved = change["move_path"].as_str();
                let status = match change["type"].as_str() {
                    Some("add") => FileStatus::Added,
                    Some("delete") => FileStatus::Deleted,
                    _ if moved.is_some() => FileStatus::Renamed,
                    _ => FileStatus::Modified,
                };
                let source = change["unified_diff"]
                    .as_str()
                    .or_else(|| change["content"].as_str())
                    .unwrap_or_default();
                patch.add(path, moved, status, source);
            }
            Rc::new(patch)
        });
        Self { legacy }
    }
    fn item(s: &State, entry: &Pending) -> Option<usize> {
        let key = format!("{}/{}", entry.turn()?, entry.params["itemId"].as_str()?);
        s.current()
            .history
            .items
            .iter()
            .rposition(|m| m.key == key && !m.changes.is_empty())
    }
    pub fn view(&self, s: &State, entry: &Pending) -> El {
        if let Some(i) = Self::item(s, entry) {
            let changes = &s.current().history.items[i].changes;
            let (added, removed) = changes
                .iter()
                .map(|c| c.counts())
                .fold((0, 0), |(a, b), (x, y)| (a + x, b + y));
            return ui::inset(col())
                .padding(7.)
                .w_full()
                .gap(5.)
                .child(stats(changes.len(), added, removed))
                .child(crate::output::view(s, s.sessions.active, i));
        }
        let Some(patch) = self.legacy.clone().filter(|p| p.files > 0) else {
            return detail("尚未收到此操作的文件补丁");
        };
        let stats = stats(patch.files, patch.added, patch.removed);
        let token = entry.token;
        let height = (patch.rows.len() as f32 * 20.).clamp(45., 154.);
        let rows = col().w_full().virtual_rows(
            patch.rows.len(),
            20.,
            move |_: &State, i| format!("patch-{token}-{i}").into(),
            move |_: &State, i| patch.line(i),
        );
        ui::inset(col()).w_full().gap(5.).child(stats).child(
            col()
                .w_full()
                .key(format!("preview-{token}"))
                .h(height)
                .clip_rounded(8.)
                .selection_group(true)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
    }
}

#[test]
fn stats_include_full_file_contents_and_unified_hunks() {
    let preview = Preview::new(&json!({"fileChanges":{
        "a":{"type":"add","content":"-one\n+two\n"},"b":{"type":"delete","content":"old"},
        "c":{"type":"update","unified_diff":"--- a/c\n+++ b/d\n@@ -1 +1 @@\n--- x\n+++ y", "move_path":"d"}
    }}));
    let patch = preview.legacy.unwrap();
    assert_eq!((patch.files, patch.added, patch.removed), (3, 3, 2));
    assert!(patch.rows.iter().any(|(_, s)| s.contains("c → d")));
}
