use rune_kit::diff::{DiffState, FileStatus};
use serde_json::Value;
use std::cell::OnceCell;

pub struct Change {
    pub path: String,
    pub(crate) moved_to: Option<String>,
    pub(crate) status: FileStatus,
    pub source: String,
    pub(crate) light_override: Option<bool>,
    counts: OnceCell<(usize, usize)>,
    // Keep collapsed history cheap. Build syntax and virtual rows on first expansion.
    pub(crate) view: OnceCell<Box<DiffState>>,
}

impl Change {
    pub fn heap_bytes(&self) -> usize {
        self.path.capacity()
            + self.source.capacity()
            + self.moved_to.as_ref().map_or(0, String::capacity)
            + self
                .view
                .get()
                .map_or(0, |_| self.source.len().saturating_mul(3) + 4096)
    }
    pub fn release_view(&mut self) {
        self.view.take();
    }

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
                    light_override: None,
                    counts: OnceCell::new(),
                    view: OnceCell::new(),
                })
            })
            .collect()
    }

    pub fn title(changes: &[Self]) -> String {
        let Some(first) = changes.first() else {
            return "正在修改文件…".into();
        };
        let action = match first.status {
            FileStatus::Added if changes.len() == 1 => "新建",
            FileStatus::Deleted if changes.len() == 1 => "删除",
            _ => "修改",
        };
        let file = first
            .moved_to
            .as_ref()
            .unwrap_or(&first.path)
            .rsplit(['/', '\\'])
            .next()
            .unwrap();
        let (added, removed) = changes
            .iter()
            .map(Self::counts)
            .fold((0, 0), |(a, b), (x, y)| (a + x, b + y));
        let suffix = if changes.len() > 1 {
            format!(" 等 {} 个文件", changes.len())
        } else {
            String::new()
        };
        format!("{action} {file}{suffix} +{added} −{removed}")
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
}
