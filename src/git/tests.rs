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
fn git_drawer_stages_browses_and_unstages_without_losing_the_draft() {
    let (wake, ready) = mpsc::channel();
    let complete_jobs = |rt: &mut rune::Runtime<State>| {
        while rt.state.git.job.is_some() || rt.state.git.refresh {
            if rt.state.git.job.is_some() {
                ready
                    .recv_timeout(std::time::Duration::from_secs(20))
                    .unwrap();
            }
            rt.update(|s, tx| {
                poll(s, tx);
            });
        }
        assert_eq!(rt.state.git.drawer.error, None);
        assert_eq!(rt.state.git.scan_error, None);
        rt.frame(0.);
        rt.settle_all();
    };

    let test = RepoTest::new();
    let root = &test.0;
    fs::write(root.join("a.txt"), "first\n").unwrap();
    fs::write(root.join("b.txt"), "second\n").unwrap();
    let mut rt = crate::app().headless_runtime((840., 590.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    rt.state.waker = Some(std::sync::Arc::new(move || wake.send(()).unwrap()));
    rt.state.sessions[ChatId(0)].workspace.project = root.clone();
    rt.frame(0.);
    if rt.find("close-notification").is_some() {
        rt.click("close-notification");
    }
    rt.click("git-changes");
    assert_eq!(rt.state.menu, Some(Menu::Git));
    complete_jobs(&mut rt);
    rt.click_by_role("button", "暂存全部");
    complete_jobs(&mut rt);
    assert_eq!(rt.state.git.drawer.page, Page::Work);
    assert!(repository(&rt.state).unwrap().work.files.is_empty());
    rt.click("git-generate");
    let draft = rt.state.git.drawer.commit.text.clone();
    assert!(!draft.is_empty());

    rt.click("git-Staged");
    rt.settle_all();
    let list_width = rt.presented("menu-Git").unwrap().0[2];
    assert_eq!(rt.find_all_by_role("button", "取消暂存文件").len(), 2);
    rt.click_by_role("button", "a.txt");
    complete_jobs(&mut rt);
    let detail = |rt: &rune::Runtime<State>| {
        rt.state
            .git
            .drawer
            .detail
            .as_ref()
            .unwrap()
            .file
            .path
            .clone()
    };
    assert_eq!(detail(&rt), "a.txt");
    rt.click("git-detail-more");
    rt.frame(0.05);
    rt.settle_all();
    rt.click("git-discard-file");
    rt.frame(0.05);
    assert!(rt.find("git-discard-confirm").is_some());
    rt.click_by_role("button", "取消");
    rt.frame(0.05);
    assert!(rt.find("git-discard-confirm").is_none());
    let list = rt.presented("git-files").unwrap().0;
    let diff = rt.presented("git-detail").unwrap().0;
    assert!(
        list[2] >= 300. && list[0] + list[2] <= diff[0] && diff[2] > 400.,
        "list={list:?} diff={diff:?}"
    );
    rt.click("git-diff-mode");
    rt.frame(0.05);
    assert_eq!(
        rt.state.git.drawer.detail.as_ref().unwrap().diff.mode(),
        rune_kit::diff::DiffMode::Split
    );
    let panel = rt.presented("menu-Git").unwrap().0;
    assert!(panel[2] > list_width && panel[0] >= 0. && panel[0] + panel[2] <= 840.);
    rt.click_by_role("button", "下一文件");
    complete_jobs(&mut rt);
    assert_eq!(detail(&rt), "b.txt");
    rt.click("git-toggle-dock");
    rt.frame(0.05);
    rt.settle_all();
    assert!(rt.find("git-dock").is_some() && rt.state.menu.is_none());
    assert_eq!(detail(&rt), "b.txt");
    rt.click("git-toggle-dock");
    rt.frame(0.05);
    rt.settle_all();
    rt.click_by_role("button", "上一文件");
    complete_jobs(&mut rt);
    assert_eq!(detail(&rt), "a.txt");
    rt.click("git-stage-file");
    complete_jobs(&mut rt);
    assert_eq!(
        git(root, &["diff", "--cached", "--name-only"]).unwrap(),
        "b.txt\n"
    );
    assert_eq!(rt.state.git.drawer.commit.text, draft);
    rt.click_by_role("button", "取消暂存全部");
    complete_jobs(&mut rt);
    assert!(repository(&rt.state).unwrap().staged.files.is_empty());
    assert!(rt.find("git-subject").is_none());
    rt.click("git-Work");
    rt.settle_all();
    assert_eq!(rt.find_all_by_role("button", "暂存文件").len(), 2);
}

#[test]
fn git_drawer_keeps_review_choices_across_workspace_navigation() {
    let mut rt = crate::app().headless_runtime((940., 720.), rune::Env::new(true, 1.));
    rt.state.open_review();
    rt.state.git.scanned = Some(rt.state.current().workspace.project.clone());
    rt.state.git.refresh = false;
    rt.frame(0.);
    rt.click_by_role("radio", "基准分支");
    rt.click_by_role("radio", "独立审查会话");
    rt.click("git-Workspace");
    assert_eq!(rt.state.git.drawer.page, Page::Workspace);
    assert!(rt.find("git-new-here").is_some());
    rt.click("git-Review");
    assert!(rt.state.git.drawer.review.target == review::Target::Base);
    assert!(rt.state.git.drawer.review.separate);
    assert!(rt.find("review-base").is_some());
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
fn inline_review_binds_early_thread_to_the_original_draft() {
    let (mut s, rx) = crate::test_support::connected();
    s.sessions.current_mut().input.draft.text.insert("draft");
    s.open_review();
    s.git.drawer.review.separate = false;
    review::start(&mut s);
    assert_eq!(rx.try_recv().unwrap()["method"], "thread/start");
    s.register(&json!({"id":"early"}));
    let old = s.sessions.threads["early"];
    let source = s.sessions.active;
    response(
        &mut s,
        Request::Start(source, false),
        &json!({"thread":{"id":"early"}}),
    );
    assert_eq!(s.sessions.threads["early"], source);
    assert_eq!(s.current().input.draft.text.text, "draft");
    assert!(s.sessions[old].meta.deleted);
    assert_eq!(rx.try_recv().unwrap()["params"]["threadId"], "early");
}
#[test]
fn review_creates_a_real_thread_for_independent_delivery() {
    let (mut s, rx) = crate::test_support::connected();
    s.sessions[ChatId(0)].meta.thread = Some("original".into());
    s.open_review();
    s.git.drawer.review.separate = true;
    s.git.drawer.review.target = review::Target::Custom;
    s.git.drawer.review.instructions = TextEdit::new("检查数据竞争");
    review::start(&mut s);
    assert_eq!(rx.try_recv().unwrap()["method"], "thread/start");
    response(
        &mut s,
        Request::Start(ChatId(0), true),
        &json!({"thread":{"id":"independent","cwd":"."}}),
    );
    let req = rx.try_recv().unwrap();
    assert_eq!(req["method"], "review/start");
    assert_eq!(
        req["params"],
        json!({"threadId":"independent","delivery":"inline","target":{"type":"custom","instructions":"检查数据竞争"}})
    );
    assert_eq!(s.sessions.select_branch, Some((ChatId(0), ChatId(1))));
    response(
        &mut s,
        Request::Review(ChatId(1)),
        &json!({"reviewThreadId":"independent","turn":{"id":"review","status":"inProgress"}}),
    );
    assert_eq!(
        s.sessions[ChatId(1)].turn_state.id.as_deref(),
        Some("review")
    );
    assert!(!s.sessions[ChatId(0)].busy());
}

#[test]
fn latest_turn_replaces_old_diff_and_preserves_prior_turns() {
    let mut s = State::new();
    s.sessions.threads.insert("t".into(), ChatId(0));
    for (turn, path) in [("one", "a.txt"), ("two", "old.txt"), ("two", "new.txt")] {
        s.sessions[ChatId(0)].turn_state.id = Some(turn.into());
        let patch = format!(
            "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1 @@\n+text\n"
        );
        notify(
            &mut s,
            "turn/diff/updated",
            &json!({"threadId":"t","turnId":turn,"diff":patch}),
        );
    }
    assert!(s.sessions[ChatId(0)].turn_state.has_diff);
    checkpoint::ensure_session(&mut s, ChatId(0));
    assert!(s.git.history.live[&ChatId(0)].patch.contains("new.txt"));
    assert_eq!(s.git.history.sessions[&ChatId(0)].total(), (2, 0, 2));
    assert!(!s.git.history.sessions[&ChatId(0)].patch.contains("old.txt"));
    notify(
        &mut s,
        "turn/diff/updated",
        &json!({"threadId":"t","turnId":"two","diff":""}),
    );
    assert!(!s.sessions[ChatId(0)].turn_state.has_diff);
    checkpoint::ensure_session(&mut s, ChatId(0));
    assert!(s.git.history.live[&ChatId(0)].patch.is_empty());
    assert_eq!(s.git.history.sessions[&ChatId(0)].total(), (1, 0, 1));
}
#[test]
fn inline_review_resumes_then_accepts_completion_before_response() {
    let (mut s, rx) = crate::test_support::connected();
    s.sessions[ChatId(0)].meta.thread = Some("existing".into());
    s.open_review();
    s.git.drawer.review.target = review::Target::Base;
    s.git.drawer.review.base = "main".into();
    review::start(&mut s);
    assert_eq!(rx.try_recv().unwrap()["method"], "thread/resume");
    response(
        &mut s,
        Request::Resume(ChatId(0)),
        &json!({"thread":{"id":"existing"}}),
    );
    assert_eq!(
        rx.try_recv().unwrap()["params"],
        json!({"target":{"type":"baseBranch","branch":"main"},"delivery":"inline","threadId":"existing"})
    );
    s.sessions[ChatId(0)].turn_state.completed = Some("done".into());
    response(
        &mut s,
        Request::Review(ChatId(0)),
        &json!({"reviewThreadId":"existing","turn":{"id":"done","status":"inProgress"}}),
    );
    assert!(!s.current().busy());
    assert!(!s.current().history.loading);
}

#[test]
fn independent_review_failure_preserves_source_loading_and_releases_request() {
    let (mut s, rx) = crate::test_support::connected();
    s.sessions[ChatId(0)].history.loading = true;
    s.open_review();
    s.git.drawer.review.separate = true;
    review::start(&mut s);
    assert_eq!(rx.try_recv().unwrap()["method"], "thread/start");
    failed(
        &mut s,
        Request::Start(ChatId(0), true),
        &json!({"message":"offline"}),
    );
    assert!(s.current().history.loading);
    review::start(&mut s);
    assert_eq!(rx.try_recv().unwrap()["method"], "thread/start");
    disconnect(&mut s);
    assert!(s.current().history.loading);
    assert!(s.git.reviews.is_empty());
}

#[test]
fn diff_feedback_keeps_deleted_lines_separate_from_current_source() {
    use rune_kit::diff::{LineRange, LineRef, Side};
    let mut rt = crate::app().headless_runtime((1120., 820.), rune::Env::new(true, 1.));
    let patch = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-old\n+new\n"
        .to_owned();
    let file = Changes::parse(patch.clone()).files.remove(0);
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), "new\n").unwrap();
    rt.state.sessions.current_mut().workspace.project = dir.path().to_owned();
    rt.state.menu = Some(Menu::Git);
    let drawer = &mut rt.state.git.drawer;
    drawer.project = dir.path().to_owned();
    drawer.page = Page::Turn;
    drawer.show(file, patch);
    let select = |s: &mut State, side| {
        let diff = &mut s.git.drawer.detail.as_mut().unwrap().diff;
        diff.set_selection(Some(LineRange::line(0, LineRef::new(side, 1))));
    };
    select(&mut rt.state, Side::Old);
    rt.frame(0.);
    rt.settle_all();
    rt.click("git-comment");
    rt.frame(0.1);
    rt.settle_all();
    rt.paste("请恢复旧值");
    rt.frame(0.2);
    rt.click("git-note-save");
    rt.frame(0.3);
    rt.update(|s, _| select(s, Side::New));
    rt.frame(0.4);
    rt.click("git-quote");
    rt.frame(0.5);
    let body = rt.state.current().input.draft.display_text();
    assert!(
        body.contains("变更前）\n> old\n批注：请恢复旧值") && body.contains("变更后）\n> new"),
        "{body}"
    );
    rt.click("git-source");
    rt.frame(0.6);
    assert!(rt.find("reader").is_some());
    assert!(rt.state.menu.is_none());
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
fn wide_git_dock_keeps_conversation_list_and_diff_visible() {
    let mut rt = crate::app().headless_runtime((1600., 850.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    let patch =
        "diff --git a/file b/file\n--- a/file\n+++ b/file\n@@ -1 +1 @@\n-old\n+new\n".to_owned();
    let changes = Changes::parse(patch.clone());
    let id = rt.state.sessions.active;
    rt.state.open_git(id);
    rt.state.git.refresh = false;
    rt.state.git.scanned = Some(rt.state.current().workspace.project.clone());
    rt.state.git.drawer.page = Page::Turn;
    rt.state.git.drawer.show(changes.files[0].clone(), patch);
    rt.state.git.history.live.insert(id, changes);
    rt.frame(0.05);
    rt.click("git-toggle-dock");
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.);
    let rect = |key| rt.presented(key).unwrap().0;
    let draft = rect("prompt");
    let list = rect("git-files");
    let diff = rect("git-detail");
    assert!(
        draft[2] > 120.
            && draft[0] + draft[2] <= list[0]
            && list[2] >= 300.
            && list[0] + list[2] <= diff[0]
            && diff[0] + diff[2] <= 1600.,
        "draft={draft:?} list={list:?} diff={diff:?}"
    );
}

#[test]
fn git_error_parser_and_non_repo_empty_state_work_cleanly() {
    let (summary, raw) = view::parse_git_error(
        "Git 退出（exit code: 128）：fatal: not a git repository (or any of the parent directories): .git",
    );
    assert_eq!(summary, "当前目录不是 Git 仓库");
    assert!(raw.is_some());

    let (summary, raw) =
        view::parse_git_error("补丁冲突，Git 退出（exit code: 1）：error: patch failed");
    assert!(summary.contains("冲突"));
    assert!(raw.is_some());

    let (summary, raw) = view::parse_git_error("请先解决工作区合并冲突");
    assert_eq!(summary, "请先解决工作区合并冲突");
    assert!(raw.is_none());

    let mut rt = crate::app().headless_runtime((920., 700.), rune::Env::new(true, 1.));
    let id = rt.state.sessions.active;
    rt.state.open_git(id);
    rt.state.git.refresh = false;
    rt.state.git.scanned = Some(rt.state.current().workspace.project.clone());
    rt.state.git.repo = None;
    rt.state.git.scan_error =
        Some("Git 退出（exit code: 128）：fatal: not a git repository".into());
    rt.frame(0.05);
    rt.settle_all();
    // Non-repo empty state replaces the raw error banner on repo-dependent pages.
    assert!(rt.find("git-non-repo").is_some());
    assert!(rt.find("git-error").is_none());

    // Action error shows friendly banner with collapsible raw stderr.
    rt.state.git.drawer.error =
        Some("Git 退出（exit code: 128）：fatal: invalid reference: missing-branch".into());
    rt.frame(0.05);
    rt.settle_all();
    assert!(rt.find("git-error").is_some());
    assert!(rt.find("git-error-toggle").is_some());
    assert!(rt.find("git-error-raw").is_none());
    rt.click("git-error-toggle");
    rt.frame(0.05);
    assert!(rt.find("git-error-raw").is_some());
    rt.click("git-error-dismiss");
    rt.frame(0.05);
    assert!(rt.find("git-error").is_none());
}

#[test]
fn narrow_docked_git_detail_keeps_header_and_secondary_toolbar_separate() {
    let mut rt = crate::app().headless_runtime((1080., 760.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    let patch = "diff --git a/src/very/deeply/nested/component_view.rs b/src/very/deeply/nested/component_view.rs\n--- a/src/very/deeply/nested/component_view.rs\n+++ b/src/very/deeply/nested/component_view.rs\n@@ -1 +1 @@\n-old\n+new\n".to_owned();
    let changes = Changes::parse(patch.clone());
    let id = rt.state.sessions.active;
    rt.state.open_git(id);
    rt.state.git.docked = true;
    rt.state.menu = None;
    rt.state.git.refresh = false;
    rt.state.git.scanned = Some(rt.state.current().workspace.project.clone());
    rt.state.git.drawer.page = Page::Turn;
    rt.state.git.drawer.show(changes.files[0].clone(), patch);
    rt.state.git.history.live.insert(id, changes);
    rt.frame(0.05);
    rt.settle_all();
    let header = rt.presented("git-detail-header").unwrap().0;
    let tools = rt.presented("git-detail-tools").unwrap().0;
    assert!(
        tools[1] >= header[1] + header[3] - 1.,
        "expected secondary toolbar below header: header={header:?} tools={tools:?}"
    );
    assert!(rt.find("git-diff-mode").is_some());
    assert!(rt.find("git-source").is_some());
    rt.click("git-detail-more");
    rt.frame(0.05);
    rt.settle_all();
    assert!(rt.find("git-copy-file").is_some());
    assert!(rt.find("git-discard-file").is_none());
    rt.key(rune::Key::Escape.into());
    rt.frame(0.05);
    assert!(rt.find("git-file-actions").is_none());
    assert!(rt.find("git-source").is_some());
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

#[test]
fn drawer_stages_one_hunk_commits_pushes_and_discards_the_other() {
    let test = RepoTest::new();
    let root = &test.0;
    let dir = root.parent().unwrap();
    git(dir, &["init", "--bare", "-b", "main", "origin.git"]).unwrap();
    git(root, &["remote", "add", "origin", "../origin.git"]).unwrap();
    let original = (1..=25).map(|i| format!("line {i}\n")).collect::<String>();
    let path = root.join("sample.txt");
    fs::write(&path, &original).unwrap();
    stage(root, &[]).unwrap();
    git(root, &["commit", "-m", "sample"]).unwrap();
    let first = original.replace("line 1\n", "first\n");
    let edited = first.replace("line 25\n", "last\n");
    let mut rt = crate::app().headless_runtime((1380., 950.), rune::Env::new(true, 1.));
    let _requests = crate::test_support::connect(&mut rt.state);
    let chat = rt.state.sessions.active;
    rt.state.sessions[chat].workspace.project = root.clone();
    rt.state.sessions[chat].workspace.loose = false;
    rt.frame(0.);
    if rt.find("close-notification").is_some() {
        rt.click("close-notification");
    }
    let wait = |rt: &mut rune::Runtime<State>, key: &str| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            rt.update_if(crate::workbench::poll);
            rt.update_if(poll);
            rt.frame(0.05);
            rt.settle_all();
            assert_eq!(rt.state.git.drawer.error, None);
            assert_eq!(rt.state.git.scan_error, None);
            if !rt.state.git.refresh && rt.state.git.job.is_none() && rt.find(key).is_some() {
                break;
            }
            assert!(
                std::time::Instant::now() < until,
                "waiting for {key} on {:?}",
                rt.state.git.drawer.page
            );
            std::thread::yield_now();
        }
    };
    rt.click("project-tree");
    wait(&mut rt, "tree-entry-1");
    rt.click_by_role("button", "sample.txt");
    wait(&mut rt, "file-edit");
    rt.click("file-edit");
    rt.frame(0.05);
    rt.key(rune::Key::Command('a').into());
    rt.paste(&edited);
    rt.frame(0.05);
    rt.key(rune::Key::Command('s').into());
    wait(&mut rt, "file-save");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while rt.state.workbench.unsaved(chat) {
        rt.update_if(crate::workbench::poll);
        assert!(std::time::Instant::now() < until);
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    rt.click("git-changes");
    wait(&mut rt, "git-files");
    rt.click_by_role("button", "sample.txt");
    wait(&mut rt, "git-detail");
    assert!(rt.find("hunk-stage-0").is_some());
    assert!(rt.find("hunk-discard-1").is_some());
    rt.click("hunk-stage-0");
    wait(&mut rt, "git-subject");
    assert_eq!(git(root, &["show", ":sample.txt"]).unwrap(), first);
    rt.click("git-subject");
    rt.paste("stage first");
    rt.frame(0.05);
    rt.click("git-commit-submit");
    wait(&mut rt, "git-Push");
    rt.click("git-Push");
    wait(&mut rt, "git-files");
    assert_eq!(
        git(&dir.join("origin.git"), &["show", "main:sample.txt"]).unwrap(),
        first
    );
    rt.click_by_role("button", "sample.txt");
    wait(&mut rt, "git-detail");
    rt.click("hunk-discard-0");
    rt.frame(0.05);
    rt.click_by_role("button", "确认丢弃");
    wait(&mut rt, "git-empty");
    assert_eq!(fs::read_to_string(&path).unwrap(), first);
    rt.click("git-Log");
    wait(&mut rt, "git-amend");
    assert_eq!(
        rt.state.git.drawer.log.as_ref().unwrap().entries[0].subject,
        "stage first"
    );
    rt.click("git-Branches");
    wait(&mut rt, "git-new-branch");
}
