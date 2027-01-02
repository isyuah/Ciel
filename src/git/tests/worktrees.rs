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

#[test]
fn existing_chat_switches_in_place_and_keeps_turn_paths_after_restart() {
    use crate::test_support::{connect, settle};
    let repo = RepoTest::new();
    let main = &repo.0;
    let location = Repo::read(main).unwrap().location;
    let Outcome::Created(linked, _, _) =
        worktree::create(&location, main, "main", "feature", None).unwrap()
    else {
        panic!()
    };
    fs::write(main.join("local"), "untouched").unwrap();
    fs::write(linked.join("local"), "separate").unwrap();
    let db = main.parent().unwrap().join("local.sqlite3");
    let mut rt = crate::app().headless_runtime((1180., 820.), rune::Env::new(true, 1.));
    let rx = connect(&mut rt.state);
    rt.state
        .open_store(&db, std::sync::Arc::new(|| {}))
        .unwrap();
    let metadata = json!({"id":"thread","cwd":main,"projectId":"p","gitInfo":{"branch":"main"}});
    rt.state.register(&metadata);
    let id = rt.state.sessions.threads["thread"];
    rt.state.sessions.active = id;
    let c = rt.state.sessions.current_mut();
    c.history.loaded = true;
    c.input.options.plan = true;
    c.input.draft.text.insert("草稿");
    c.history.prepend(vec![
        crate::items::Item::parse(
            "t1",
            &json!({"id":"m","type":"agentMessage","text":"回答"}),
            false,
        )
        .unwrap(),
    ]);
    rt.state.git.scanned = Some(main.clone());
    rt.state.git.repo = Some(Repo::read(main).unwrap());
    settle(&mut rt);
    rt.click("chat-project");
    settle(&mut rt);
    assert!(rt.find("workspace-tree-0").is_some());
    rt.click("workspace-tree-1");
    assert!(rt.state.current().switching_directory());
    rt.state
        .submit(crate::chat::SendMode::Queue, &mut Tx::default());
    assert_eq!(rt.state.current().input.draft.text.text, "草稿");
    let reply = |s: &mut State, method: &str, result: Value| {
        let request = rx
            .try_iter()
            .find(|v| v["method"] == method)
            .unwrap_or_else(|| panic!("missing {method}"));
        s.receive(json!({"id":request["id"],"result":result}))
            .unwrap();
        request["params"].clone()
    };
    let s = &mut rt.state;
    reply(
        s,
        "thread/turns/list",
        json!({"data":[{"id":"t1","status":"completed"}]}),
    );
    reply(s, "thread/unsubscribe", json!({"status":"unsubscribed"}));
    let thread = json!({"id":"thread","cwd":linked,"projectId":"p"});
    let resume = reply(s, "thread/resume", json!({"thread":thread,"cwd":linked}));
    assert_eq!(resume["threadId"], "thread");
    assert!(crate::sidebar::same_path(
        Path::new(resume["cwd"].as_str().unwrap()),
        &linked
    ));
    assert_eq!(s.current().workspace.project, *main);
    let update = reply(s, "thread/metadata/update", json!({"thread":thread}));
    assert_eq!(update["projectId"], "p");
    assert_eq!(s.sessions.active, id);
    assert!(s.current().input.options.plan);
    assert_eq!(s.current().history.items[0].body, "回答");
    assert_eq!(s.current().workspace.project, linked);
    assert_eq!(s.current().item_directory(0), main);
    assert_eq!(s.current().turn_directory("t2"), linked);
    assert_eq!(s.current().workspace.branch, "feature");
    assert_eq!(fs::read(main.join("local")).unwrap(), b"untouched");
    assert_eq!(fs::read(linked.join("local")).unwrap(), b"separate");
    s.close_drafts();
    let mut restarted = State::new();
    restarted
        .open_store(&db, std::sync::Arc::new(|| {}))
        .unwrap();
    restarted.register(&metadata);
    let id = restarted.sessions.threads["thread"];
    restarted.load_draft(id).unwrap();
    assert_eq!(restarted.sessions[id].workspace.project, linked);
    assert_eq!(restarted.sessions[id].turn_directory("t1"), main);
    restarted.close_drafts();
}
