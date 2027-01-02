mod changes;
mod drawer;
mod reviews;
mod worktrees;

use super::*;
use crate::ChatId;
use repo::{discard, git, local_patch, stage, unstage};
use std::fs;
pub(super) struct RepoTest(pub(super) PathBuf);
impl RepoTest {
    pub(super) fn new() -> Self {
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ciel-test-{}-{id}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let root = dir.join("repo");
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "-b", "main"]).unwrap();
        for (key, value) in [
            ("user.email", "git-test@example.org"),
            ("user.name", "Ciel tests"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
            ("core.hooksPath", ".git/no-hooks"),
        ] {
            git(&root, &["config", key, value]).unwrap();
        }
        fs::write(root.join("主 文件.txt"), "base\n").unwrap();
        stage(&root, &[]).unwrap();
        git(&root, &["commit", "-m", "init"]).unwrap();
        Self(root)
    }
}
impl Drop for RepoTest {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.parent().unwrap());
    }
}
