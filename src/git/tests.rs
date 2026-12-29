use super::*;
use repo::{discard, git, local_patch, stage};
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
    assert!(repo::commit(root, "stale", &expected).is_err());
    let patch = local_patch(root, true, &paths).unwrap();
    fs::write(root.join(name), "newer\n").unwrap();
    assert!(discard(root, true, &paths, &patch).is_err());
    assert_eq!(fs::read_to_string(root.join(name)).unwrap(), "newer\n");
    let expected = Repo::read(root).unwrap().staged;
    let subject = expected.subject();
    repo::commit(root, &subject, &expected).unwrap();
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
fn review_creates_a_real_thread_for_independent_delivery() {
    let mut s = State::new();
    let (server, rx) = crate::codex::Server::in_memory();
    s.rpc.server = Some(server);
    s.rpc.ready = true;
    s.chats[0].thread = Some("original".into());
    s.open_review();
    s.git.drawer.review.separate = true;
    s.git.drawer.review.target = review::Target::Custom;
    s.git.drawer.review.instructions = TextEdit::new("检查数据竞争");
    review::start(&mut s);
    assert_eq!(rx.try_recv().unwrap()["method"], "thread/start");
    response(
        &mut s,
        Request::Start(0, true),
        &json!({"thread":{"id":"independent","cwd":"."}}),
    );
    let req = rx.try_recv().unwrap();
    assert_eq!(req["method"], "review/start");
    assert_eq!(
        req["params"],
        json!({"threadId":"independent","delivery":"inline","target":{"type":"custom","instructions":"检查数据竞争"}})
    );
    assert_eq!(s.rpc.select_branch, Some((0, 1)));
    response(
        &mut s,
        Request::Review(1),
        &json!({"reviewThreadId":"independent","turn":{"id":"review","status":"inProgress"}}),
    );
    assert_eq!(s.chats[1].turn.as_deref(), Some("review"));
    assert!(!s.chats[0].busy());
}

#[test]
fn latest_turn_replaces_old_diff_and_preserves_prior_turns() {
    let mut s = State::new();
    s.rpc.threads.insert("t".into(), 0);
    for (turn, path) in [("one", "a.txt"), ("two", "old.txt"), ("two", "new.txt")] {
        s.chats[0].turn = Some(turn.into());
        let patch = format!(
            "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1 @@\n+text\n"
        );
        notify(
            &mut s,
            "turn/diff/updated",
            &json!({"threadId":"t","turnId":turn,"diff":patch}),
        );
    }
    assert!(s.chats[0].has_diff);
    assert!(s.git.history.live[&0].patch.contains("new.txt"));
    assert_eq!(s.git.history.sessions[&0].total(), (2, 0, 2));
    assert!(!s.git.history.sessions[&0].patch.contains("old.txt"));
    notify(
        &mut s,
        "turn/diff/updated",
        &json!({"threadId":"t","turnId":"two","diff":""}),
    );
    assert!(!s.chats[0].has_diff);
    assert!(s.git.history.live[&0].patch.is_empty());
    assert_eq!(s.git.history.sessions[&0].total(), (1, 0, 1));
}
#[test]
fn inline_review_resumes_then_accepts_completion_before_response() {
    let mut s = State::new();
    let (server, rx) = crate::codex::Server::in_memory();
    s.rpc.server = Some(server);
    s.rpc.ready = true;
    s.chats[0].thread = Some("existing".into());
    s.open_review();
    s.git.drawer.review.target = review::Target::Base;
    s.git.drawer.review.base = TextEdit::new("main");
    review::start(&mut s);
    assert_eq!(rx.try_recv().unwrap()["method"], "thread/resume");
    response(
        &mut s,
        Request::Resume(0),
        &json!({"thread":{"id":"existing"}}),
    );
    assert_eq!(
        rx.try_recv().unwrap()["params"],
        json!({"target":{"type":"baseBranch","branch":"main"},"delivery":"inline","threadId":"existing"})
    );
    s.chats[0].completed_turn = Some("done".into());
    response(
        &mut s,
        Request::Review(0),
        &json!({"reviewThreadId":"existing","turn":{"id":"done","status":"inProgress"}}),
    );
    assert!(!s.current().busy());
    assert!(!s.current().loading);
}

#[test]
fn independent_review_failure_preserves_source_loading_and_releases_request() {
    let mut s = State::new();
    let (server, rx) = crate::codex::Server::in_memory();
    s.rpc.server = Some(server);
    s.rpc.ready = true;
    s.chats[0].loading = true;
    s.open_review();
    s.git.drawer.review.separate = true;
    review::start(&mut s);
    assert_eq!(rx.try_recv().unwrap()["method"], "thread/start");
    failed(
        &mut s,
        Request::Start(0, true),
        &json!({"message":"offline"}),
    );
    assert!(s.current().loading);
    review::start(&mut s);
    assert_eq!(rx.try_recv().unwrap()["method"], "thread/start");
    disconnect(&mut s);
    assert!(s.current().loading);
    assert!(s.git.reviews.is_empty());
}
