use super::*;

#[test]
fn apply_excludes_main_only_commits_and_cleanup_refuses_dirty_tree() {
    let test = RepoTest::new();
    let main = &test.0;
    let location = Repo::read(main).unwrap().location;
    let Outcome::Created(root, _, _) =
        worktree::create(&location, main, "main", "feature", None).unwrap()
    else {
        panic!()
    };
    fs::write(main.join("independent"), "mine\n").unwrap();
    stage(main, &[]).unwrap();
    git(main, &["commit", "-m", "main only"]).unwrap();
    fs::write(root.join("agent"), "theirs\n").unwrap();
    let location = Repo::read(&root).unwrap().location;
    let diff = worktree::compare(location.clone()).unwrap();
    assert_eq!(diff.changes.files.len(), 2);
    assert!(!diff.contribution.contains("independent"));
    assert!(worktree::execute(&location, worktree::Action::Remove, "", "").is_err());
    worktree::execute(&location, worktree::Action::Apply, &diff.contribution, "").unwrap();
    assert_eq!(
        fs::read_to_string(main.join("independent")).unwrap(),
        "mine\n"
    );
    assert_eq!(fs::read_to_string(main.join("agent")).unwrap(), "theirs\n");
}

#[test]
fn integrate_commits_to_main_and_remove_clean_worktree() {
    for action in [worktree::Action::Merge, worktree::Action::Pick] {
        let test = RepoTest::new();
        let main = &test.0;
        let base = Repo::read(main).unwrap().location;
        let Outcome::Created(root, _, _) =
            worktree::create(&base, main, "main", "topic/one", None).unwrap()
        else {
            panic!()
        };
        fs::write(root.join("feature.txt"), "new feature\n").unwrap();
        stage(&root, &[]).unwrap();
        git(&root, &["commit", "-m", "feature"]).unwrap();
        let loc = Repo::read(&root).unwrap().location;
        worktree::execute(&loc, action, "", &loc.current.head).unwrap();
        assert_eq!(
            fs::read_to_string(main.join("feature.txt")).unwrap(),
            "new feature\n"
        );
        let loc = Repo::read(&root).unwrap().location;
        worktree::execute(&loc, worktree::Action::Remove, "", "").unwrap();
        assert!(!root.exists());
        assert_eq!(
            git(main, &["rev-parse", "topic/one"]).unwrap().trim_end(),
            loc.current.head
        );
    }
}

#[test]
fn conflict_during_merge_keeps_main_clean_and_source_intact() {
    let test = RepoTest::new();
    let main = &test.0;
    let base = Repo::read(main).unwrap().location;
    let Outcome::Created(root, _, _) =
        worktree::create(&base, main, "main", "topic", None).unwrap()
    else {
        panic!()
    };
    for (dir, txt) in [(main, "mine\n"), (&root, "theirs\n")] {
        fs::write(dir.join("主 文件.txt"), txt).unwrap();
        stage(dir, &[]).unwrap();
        git(dir, &["commit", "-m", "change"]).unwrap();
    }
    let loc = Repo::read(&root).unwrap().location;
    assert!(worktree::execute(&loc, worktree::Action::Merge, "", "").is_err());
    assert_eq!(
        fs::read_to_string(main.join("主 文件.txt")).unwrap(),
        "mine\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("主 文件.txt")).unwrap(),
        "theirs\n"
    );
    assert!(git(main, &["status", "--porcelain"]).unwrap().is_empty());
    assert!(!main.join(".git/MERGE_HEAD").exists());
}

#[test]
fn local_remotes_track_sync_and_measure_divergence() {
    use operations::{Branch, Sync};
    let test = RepoTest::new();
    let root = &test.0;
    let dir = root.parent().unwrap();
    git(dir, &["init", "--bare", "-b", "main", "remote.git"]).unwrap();
    git(root, &["remote", "add", "origin", "../remote.git"]).unwrap();
    let sync = |action: Sync| {
        let repo = Repo::read(root).unwrap();
        action
            .run(
                &repo.location.current,
                repo.refs.upstream.as_ref(),
                repo.refs.push_remote.as_deref(),
            )
            .unwrap();
    };
    sync(Sync::Push);
    let counts = || {
        let up = Repo::read(root).unwrap().refs.upstream.unwrap();
        (up.ahead, up.behind)
    };
    assert_eq!(counts(), (0, 0));
    git(dir, &["clone", "remote.git", "peer"]).unwrap();
    let peer = dir.join("peer");
    git(
        &peer,
        &[
            "-c",
            "user.name=Peer",
            "-c",
            "user.email=peer@example.org",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-m",
            "remote change",
        ],
    )
    .unwrap();
    git(
        &peer,
        &["push", "origin", "main", "HEAD:refs/heads/feature/peer"],
    )
    .unwrap();
    sync(Sync::Fetch);
    assert_eq!(counts(), (0, 1));
    sync(Sync::Pull);
    assert_eq!(counts(), (0, 0));
    Branch::Track("origin/feature/peer".into())
        .run(root, "")
        .unwrap();
    assert_eq!(
        Repo::read(root).unwrap().location.current.branch,
        "feature/peer"
    );
    Branch::Create.run(root, "test").unwrap();
    Branch::Rename("test".into()).run(root, "renamed").unwrap();
    repo::switch(root, "main").unwrap();
    Branch::Delete("renamed".into()).run(root, "").unwrap();
    assert!(
        !Repo::read(root)
            .unwrap()
            .refs
            .local
            .contains(&"renamed".to_owned())
    );
    git(root, &["commit", "--allow-empty", "-m", "local change"]).unwrap();
    assert_eq!(counts(), (1, 0));
    sync(Sync::Push);
    assert_eq!(counts(), (0, 0));
}
