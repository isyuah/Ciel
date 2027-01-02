use super::*;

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
