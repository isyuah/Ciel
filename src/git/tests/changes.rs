use super::*;

#[test]
fn staging_partial_discard_and_rename_are_path_scoped() {
    let test = RepoTest::new();
    let root = &test.0;
    let name = "主 文件.txt";
    let paths = vec![name.into()];
    fs::write(root.join(name), "staged\n").unwrap();
    stage(root, &paths).unwrap();
    fs::write(root.join(name), "unstaged\n").unwrap();
    fs::write(root.join("new.bin"), [0, 1, 2, 3]).unwrap();
    let repo = Repo::read(root).unwrap();
    assert_eq!(repo.total, (1, 1, 2));
    assert_eq!(repo.staged.total(), (1, 1, 1));
    let patch = local_patch(root, false, &paths).unwrap();
    fs::write(root.join(name), "later\n").unwrap();
    assert!(discard(root, false, &paths, &patch).is_err());
    assert_eq!(fs::read_to_string(root.join(name)).unwrap(), "later\n");
    let patch = local_patch(root, false, &paths).unwrap();
    discard(root, false, &paths, &patch).unwrap();
    assert_eq!(fs::read_to_string(root.join(name)).unwrap(), "staged\n");
    assert_eq!(git(root, &["show", ":主 文件.txt"]).unwrap(), "staged\n");
    assert_eq!(fs::read(root.join("new.bin")).unwrap(), [0, 1, 2, 3]);
    fs::rename(root.join(name), root.join("renamed.txt")).unwrap();
    let repo = Repo::read(root).unwrap();
    let renamed = repo.work.files.iter().find(|f| f.status == 'R').unwrap();
    assert_eq!(renamed.old_path.as_deref(), Some(name));
    stage(root, &renamed.paths()).unwrap();
    assert!(
        local_patch(root, false, &[])
            .unwrap()
            .starts_with(b"diff --git a/new.bin")
    );
}

#[test]
fn unstage_preserves_working_files_and_scopes_both_paths_of_a_rename() {
    let test = RepoTest::new();
    let root = &test.0;
    fs::rename(root.join("主 文件.txt"), root.join("new.txt")).unwrap();
    fs::write(root.join("other.txt"), "other\n").unwrap();
    stage(root, &[]).unwrap();
    fs::write(root.join("new.txt"), "edited again\n").unwrap();
    let staged = Repo::read(root).unwrap().staged;
    let rename = staged.files.iter().find(|f| f.status == 'R').unwrap();
    unstage(root, &rename.paths()).unwrap();
    let staged = Repo::read(root).unwrap().staged;
    assert_eq!(staged.files.len(), 1);
    assert_eq!(staged.files[0].path, "other.txt");
    assert_eq!(git(root, &["show", ":主 文件.txt"]).unwrap(), "base\n");
    unstage(root, &[]).unwrap();
    assert!(Repo::read(root).unwrap().staged.files.is_empty());
    assert!(!root.join("主 文件.txt").exists());
    assert_eq!(
        fs::read_to_string(root.join("new.txt")).unwrap(),
        "edited again\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("other.txt")).unwrap(),
        "other\n"
    );
}

#[test]
fn unstage_before_the_first_commit_only_removes_index_entries() {
    let test = RepoTest::new();
    let root = &test.0;
    git(root, &["switch", "--orphan", "fresh"]).unwrap();
    fs::write(root.join("-first.txt"), "first\n").unwrap();
    fs::write(root.join("second.txt"), "second\n").unwrap();
    stage(root, &[]).unwrap();
    fs::write(root.join("-first.txt"), "changed\n").unwrap();
    unstage(root, &["-first.txt".into()]).unwrap();
    assert_eq!(git(root, &["ls-files"]).unwrap(), "second.txt\n");
    unstage(root, &[]).unwrap();
    assert!(git(root, &["ls-files"]).unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(root.join("-first.txt")).unwrap(),
        "changed\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("second.txt")).unwrap(),
        "second\n"
    );
}

#[test]
fn commit_switch_and_discard_check_the_exact_staged_content() {
    let test = RepoTest::new();
    let root = &test.0;
    let name = "主 文件.txt";
    let paths = vec![name.into()];
    git(root, &["branch", "side"]).unwrap();
    repo::switch(root, "side").unwrap();
    fs::write(root.join(name), "edited\n").unwrap();
    stage(root, &paths).unwrap();
    let expected = Repo::read(root).unwrap().staged;
    fs::write(root.join(name), "edited twice\n").unwrap();
    stage(root, &paths).unwrap();
    assert!(repo::commit(root, "stale", &expected, false).is_err());
    let patch = local_patch(root, true, &paths).unwrap();
    fs::write(root.join(name), "newer\n").unwrap();
    assert!(discard(root, true, &paths, &patch).is_err());
    assert_eq!(fs::read_to_string(root.join(name)).unwrap(), "newer\n");
    let expected = Repo::read(root).unwrap().staged;
    let subject = expected.subject();
    repo::commit(root, &subject, &expected, false).unwrap();
    assert_eq!(
        git(root, &["log", "-1", "--format=%s"]).unwrap().trim_end(),
        subject
    );
    assert_eq!(
        git(root, &["show", "HEAD:主 文件.txt"]).unwrap(),
        "edited twice\n"
    );
    assert_eq!(fs::read_to_string(root.join(name)).unwrap(), "newer\n");
}

#[test]
fn stage_and_unstage_one_hunk_and_commit_with_body() {
    let test = RepoTest::new();
    let root = &test.0;
    let paths = vec!["主 文件.txt".to_owned()];
    let path = root.join(&paths[0]);
    let base = (1..=30).map(|i| format!("line {i}\n")).collect::<String>();
    fs::write(&path, &base).unwrap();
    stage(root, &paths).unwrap();
    git(root, &["commit", "-m", "base"]).unwrap();
    let changed = base
        .replace("line 1\n", "start\nextra\n")
        .replace("line 30", "end");
    fs::write(&path, &changed).unwrap();
    let patch = repo::text(local_patch(root, false, &paths).unwrap()).unwrap();
    repo::apply_hunk(root, repo::HunkAction::Stage, &paths, &patch, 1).unwrap();
    assert!(repo::apply_hunk(root, repo::HunkAction::Stage, &paths, &patch, 0).is_err());
    assert_eq!(
        git(root, &["show", ":主 文件.txt"]).unwrap(),
        base.replace("line 30", "end")
    );
    let staged = repo::text(local_patch(root, true, &paths).unwrap()).unwrap();
    repo::apply_hunk(root, repo::HunkAction::Unstage, &paths, &staged, 0).unwrap();
    assert_eq!(git(root, &["show", ":主 文件.txt"]).unwrap(), base);
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    repo::apply_hunk(root, repo::HunkAction::Stage, &paths, &patch, 0).unwrap();
    let message = "补充文件开头\n\n保留最后一行，方便后续复核。";
    repo::commit(root, message, &Repo::read(root).unwrap().staged, false).unwrap();
    assert_eq!(
        git(root, &["log", "-1", "--format=%B"]).unwrap().trim(),
        message
    );
}

#[test]
fn stash_identity_and_amended_history() {
    use operations::{Log, StashAction, stash};
    let test = RepoTest::new();
    let root = &test.0;
    let history = || Log::read(&Repo::read(root).unwrap().location.current, 0).unwrap();
    let before = history().entries.remove(0);
    repo::commit(root, "edited\n\nextra", &Changes::default(), true).unwrap();
    let after = history().entries.remove(0);
    assert_ne!(before.id, after.id);
    assert_eq!(after.subject, "edited");
    assert_eq!(after.body.trim(), "extra");
    fs::write(root.join("untracked"), "new").unwrap();
    stash(root, "one").unwrap();
    let first = history().stashes.remove(0);
    assert!(!root.join("untracked").exists());
    fs::write(root.join("主 文件.txt"), "second").unwrap();
    stash(root, "two").unwrap();
    assert!(StashAction::Drop.run(root, &first).is_err());
    let second = history().stashes.remove(0);
    StashAction::Apply.run(root, &second).unwrap();
    StashAction::Drop.run(root, &second).unwrap();
    StashAction::Pop.run(root, &first).unwrap();
    assert!(history().stashes.is_empty());
    assert_eq!(fs::read_to_string(root.join("untracked")).unwrap(), "new");
    assert_eq!(
        fs::read_to_string(root.join("主 文件.txt")).unwrap(),
        "second"
    );
}
