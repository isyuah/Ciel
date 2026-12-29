use super::repo::{self, Result};
use rune_kit::diff::{self, FileStatus};
use std::{collections::HashMap, ops::Range, process::Command};

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub(super) struct Changes {
    pub patch: String,
    pub files: Vec<File>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct File {
    pub path: String,
    pub old_path: Option<String>,
    pub additions: usize,
    pub deletions: usize,
    pub status: char,
    pub binary: bool,
    pub ranges: Vec<Range<usize>>,
}
impl File {
    pub fn paths(&self) -> Vec<String> {
        let mut paths = vec![self.path.clone()];
        if let Some(old) = &self.old_path {
            paths.push(old.clone());
        }
        paths
    }
    pub fn title(&self) -> String {
        match &self.old_path {
            Some(old) => format!("{old} → {}", self.path),
            None => self.path.clone(),
        }
    }
}
impl Changes {
    // Keep the original bytes of server patches (including index lines and binary
    // payloads). A turn update is a replacement, multiple turns can touch one file.
    pub fn parse(patch: String) -> Self {
        let mut files: Vec<File> = vec![];
        let mut by_path: HashMap<String, usize> = HashMap::new();
        let mut offsets: Vec<_> = patch
            .match_indices("diff --git ")
            .filter_map(|(start, _)| {
                (start == 0 || patch.as_bytes()[start - 1] == b'\n').then_some(start)
            })
            .collect();
        if offsets.is_empty() {
            let files = diff::parse(&patch);
            if files.len() > 1 {
                return Self::parse(files.iter().map(|f| f.patch()).collect());
            }
            offsets.push(0);
        }
        offsets.push(patch.len());
        for pair in offsets.windows(2) {
            let range = pair[0]..pair[1];
            for file in diff::parse(&patch[range.clone()]) {
                let path = file.path().to_owned();
                let old_path = if file.status == FileStatus::Renamed {
                    file.old_path.clone()
                } else {
                    None
                };
                let key = old_path.as_ref().unwrap_or(&path);
                let status = match file.status {
                    FileStatus::Added | FileStatus::Copied => 'A',
                    FileStatus::Deleted => 'D',
                    FileStatus::Renamed => 'R',
                    _ => 'M',
                };
                let index = by_path.remove(key).unwrap_or_else(|| {
                    files.push(File {
                        path: path.clone(),
                        old_path,
                        additions: 0,
                        deletions: 0,
                        status,
                        binary: false,
                        ranges: vec![],
                    });
                    files.len() - 1
                });
                by_path.insert(path.clone(), index);
                let entry = &mut files[index];
                if status == 'R' && entry.old_path.is_none() && entry.status != 'A' {
                    entry.old_path = file.old_path.clone();
                }
                if status == 'A' && entry.status == 'D' {
                    entry.status = 'M';
                }
                entry.path = path;
                entry.binary |= file.binary;
                entry.additions += file.additions();
                entry.deletions += file.deletions();
                if status == 'D' || status == 'R' && entry.status != 'A' {
                    entry.status = status;
                }
                if entry.ranges.last() != Some(&range) {
                    entry.ranges.push(range.clone());
                }
            }
        }
        Self { patch, files }
    }
    pub fn file_patch(&self, i: usize) -> String {
        self.files[i]
            .ranges
            .iter()
            .map(|range| &self.patch[range.clone()])
            .collect()
    }
    // Raw records and numstat have identical order. NUL separators also cover
    // tabs and newlines in the old and new paths of a rename.
    pub fn stat(command: &mut Command) -> Result<Self> {
        let output = repo::text(repo::run(
            command.args(["--raw", "--numstat", "-z", "--no-abbrev", "--"]),
            None,
        )?)?;
        let mut fields = output.split_terminator('\0').peekable();
        let mut files = vec![];
        while fields.peek().is_some_and(|s| s.starts_with(':')) {
            let raw = fields.next().unwrap();
            let status = raw
                .split_whitespace()
                .last()
                .and_then(|v| v.chars().next())
                .ok_or("缺少 Git 文件状态")?;
            let first = fields.next().ok_or("缺少 Git 文件名")?.to_string();
            let (path, old_path) = if matches!(status, 'R' | 'C') {
                (
                    fields.next().ok_or("缺少 Git 新文件名")?.to_owned(),
                    Some(first),
                )
            } else {
                (first, None)
            };
            files.push(File {
                path,
                old_path,
                additions: 0,
                deletions: 0,
                status,
                binary: false,
                ranges: vec![],
            });
        }
        for file in &mut files {
            let mut parts = fields.next().ok_or("缺少 Git 变更统计")?.splitn(3, '\t');
            let added = parts.next().unwrap();
            let removed = parts.next().ok_or("缺少删除数")?;
            if parts.next() == Some("") {
                fields.next();
                fields.next();
            }
            file.binary = added == "-" && removed == "-";
            if !file.binary {
                file.additions = added.parse().map_err(|_| "Git 新增数无效")?;
                file.deletions = removed.parse().map_err(|_| "Git 删除数无效")?;
            }
        }
        // Keep the object IDs to catch staged edits with equal line counts.
        Ok(Self {
            patch: output,
            files,
        })
    }
    pub fn total(&self) -> (usize, usize, usize) {
        (
            self.files.iter().map(|f| f.additions).sum(),
            self.files.iter().map(|f| f.deletions).sum(),
            self.files.len(),
        )
    }
    pub fn subject(&self) -> String {
        let mut groups = vec![];
        for (status, verb) in [
            ('A', "新增"),
            ('M', "更新"),
            ('D', "删除"),
            ('R', "重命名"),
            ('T', "更改类型"),
        ] {
            let mut files = self.files.iter().filter(|f| f.status == status);
            if let Some(first) = files.next() {
                let count = files.count() + 1;
                let name = first.path.rsplit('/').next().unwrap();
                groups.push(if count == 1 {
                    format!("{verb} {name}")
                } else {
                    format!("{verb} {name} 等 {count} 个文件")
                });
            }
        }
        groups.join("，").replace(['\r', '\n'], " ")
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn summarizes_multiple_statuses_renames_binary_files_and_unicode_paths() {
        let patch = concat!(
            "diff --git a/新增.rs b/新增.rs\nnew file mode 100644\nindex 0000000000000000000000000000000000000000..1111111111111111111111111111111111111111\n--- /dev/null\n+++ b/新增.rs\n@@ -0,0 +1,2 @@\n+第一行\n+第二行\n",
            "diff --git a/old.rs b/new.rs\nsimilarity index 100%\nrename from old.rs\nrename to new.rs\n",
            "diff --git a/二进制.dat b/二进制.dat\nindex 0000000000000000000000000000000000000000..1111111111111111111111111111111111111111 100644\nBinary files a/二进制.dat and b/二进制.dat differ\n",
            "diff --git a/gone.rs b/gone.rs\ndeleted file mode 100644\nindex 1111111111111111111111111111111111111111..0000000000000000000000000000000000000000\n--- a/gone.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-old\n"
        );
        let changes = Changes::parse(patch.into());
        assert_eq!(changes.total(), (2, 1, 4));
        assert_eq!(
            changes.files.iter().map(|f| f.status).collect::<Vec<_>>(),
            ['A', 'R', 'M', 'D']
        );
        assert_eq!(changes.files[0].path, "新增.rs");
        assert_eq!(changes.files[1].old_path.as_deref(), Some("old.rs"));
        assert!(changes.file_patch(2).contains("Binary files"));
    }
}
