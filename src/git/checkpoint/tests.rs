use super::*;

use crate::git::{
    repo::{git, local_patch, stage},
    tests::RepoTest,
};
use std::fs;
fn diff(root: &Path) -> Source {
    let text = String::from_utf8(local_patch(root, false, &[]).unwrap()).unwrap();
    Source::Diff(Patch::new(0, &text))
}
#[test]
fn reverse_later_turns_first_and_preserve_independent_user_staging() {
    let working = RepoTest::new();
    let root = &working.0;
    fs::write(root.join("user.txt"), "staged\n").unwrap();
    stage(root, &["user.txt".into()]).unwrap();
    fs::write(root.join("主 文件.txt"), "first turn\n").unwrap();
    let first = diff(root);
    fs::write(root.join("主 文件.txt"), "second turn\n").unwrap();
    let second = Source::Change(
        json!({"path":"主 文件.txt","kind":{"type":"update"},"diff":"@@ -1 +1 @@\n-first turn\n+second turn\n"}),
    );
    let plan = prepare(root, vec![second, first]).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("主 文件.txt")).unwrap(),
        "second turn\n"
    );
    plan.restore().unwrap();
    assert_eq!(
        fs::read_to_string(root.join("主 文件.txt")).unwrap(),
        "base\n"
    );
    assert_eq!(git(root, &["show", ":user.txt"]).unwrap(), "staged\n");
}
#[test]
fn conflict_prevents_partial_restore_and_catches_changes_after_preflight() {
    let working = RepoTest::new();
    let root = &working.0;
    fs::write(root.join("new.txt"), "created\n").unwrap();
    fs::remove_file(root.join("主 文件.txt")).unwrap();
    let source = diff(root);
    let plan = prepare(root, vec![diff(root)]).unwrap();
    fs::write(root.join("new.txt"), "user edit\n").unwrap();
    assert!(plan.restore().is_err());
    assert!(prepare(root, vec![source]).is_err());
    assert!(!root.join("主 文件.txt").exists());
    assert_eq!(
        fs::read_to_string(root.join("new.txt")).unwrap(),
        "user edit\n"
    );
    fs::write(root.join("new.txt"), "created\n").unwrap();
    plan.restore().unwrap();
    assert_eq!(
        fs::read_to_string(root.join("主 文件.txt")).unwrap(),
        "base\n"
    );
    assert!(!root.join("new.txt").exists());
}
#[cfg(windows)]
#[test]
fn checkpoint_resolves_deleted_paths_across_windows_directory_aliases() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let project = root.join("子目录");
    fs::create_dir(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let deleted = project.join("gone.txt");
    for name in ["gone.txt", deleted.to_str().unwrap()] {
        assert_eq!(relative(root, &project, name).unwrap(), "子目录/gone.txt");
    }
    assert!(relative(root, &project, "../../outside.txt").is_err());
}
#[test]
fn recorded_changes_resolve_project_paths_and_restore_moves_and_deletions() {
    let working = RepoTest::new();
    let project = working.0.join("目录");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("after.txt"), "moved").unwrap();
    fs::write(project.join("new.txt"), "new file\n").unwrap();
    let changes = vec![
        Source::Change(
            json!({"path":"before.txt", "kind":{"type":"update","move_path":"after.txt"},"diff":""}),
        ),
        Source::Change(json!({"path":"gone.txt", "kind":{"type":"delete"},"diff":"old file\n"})),
        Source::Change(
            json!({"path":project.join("new.txt"), "kind":{"type":"add"},"diff":"new file\n"}),
        ),
    ];
    prepare(&project, changes).unwrap().restore().unwrap();
    assert_eq!(
        fs::read_to_string(project.join("before.txt")).unwrap(),
        "moved"
    );
    assert_eq!(
        fs::read_to_string(project.join("gone.txt")).unwrap(),
        "old file\n"
    );
    assert!(!project.join("new.txt").exists());
    assert!(!project.join("after.txt").exists());
}

#[test]
fn binary_patch_cannot_overwrite_a_later_user_edit() {
    let working = RepoTest::new();
    let root = &working.0;
    let path = root.join("binary.dat");
    fs::write(&path, [0, 1, 2, 255]).unwrap();
    let plan = prepare(root, vec![diff(root)]).unwrap();
    fs::write(&path, [0, 1, 3, 255]).unwrap();
    assert!(plan.restore().is_err());
    assert!(
        prepare(
            root,
            vec![Source::Change(
                json!({"path":"../outside", "kind":{"type":"delete"},"diff":"old"})
            )]
        )
        .is_err()
    );
    assert_eq!(fs::read(path).unwrap(), [0, 1, 3, 255]);
}

#[test]
fn paginated_checkpoint_waits_for_revert_and_can_retry_after_rejection() {
    let working = RepoTest::new();
    let path = working.0.join("主 文件.txt");
    fs::write(&path, "last\n").unwrap();
    let (mut s, rx) = crate::test_support::connected();
    let c = &mut s.sessions[ChatId(0)];
    c.meta.thread = Some("thread".into());
    c.session.subscription = crate::chat::Subscription::Subscribed;
    c.workspace.project = working.0.clone();
    let item = crate::items::Item::parse(
        "first",
        &json!({
            "type":"userMessage", "id":"prompt", "content":[{"type":"text","text":"edit"}]
        }),
        false,
    )
    .unwrap();
    c.history.prepend(vec![item]);
    let turn = |id: &str, from: &str, to: &str| {
        json!({
            "id":id, "itemsView":"full", "status":"completed", "items":[{
                "type":"fileChange", "status":"completed", "changes":[{
                    "path":"主 文件.txt", "kind":{"type":"update"},
                    "diff":format!("@@ -1 +1 @@\n-{from}\n+{to}\n")
                }]
            }]
        })
    };
    let finish_job = |s: &mut State| {
        let job = s.git.job.take().unwrap();
        let result = job
            .rx
            .recv_timeout(std::time::Duration::from_secs(30))
            .unwrap();
        super::super::finish(s, job.kind, result, &mut rune::Tx::default());
    };
    for success in [false, true] {
        s.confirm_revert(0);
        begin(&mut s, 0, "first/prompt");
        let token = s.git.history.serial;
        assert_eq!(rx.try_recv().unwrap()["method"], "thread/turns/list");
        page(
            &mut s,
            token,
            &json!({"data":[turn("last", "middle", "last")],"nextCursor":"next"}),
        );
        assert_eq!(rx.try_recv().unwrap()["params"]["cursor"], "next");
        page(
            &mut s,
            token,
            &json!({"data":[turn("first", "base", "middle")]}),
        );
        finish_job(&mut s);
        assert!(
            rx.try_recv().is_err(),
            "revert must wait for explicit user confirmation after preflight preview"
        );
        let ready = s.git.history.ready.as_ref().expect("ready preview plan");
        assert_eq!(
            ready.plan.changes,
            vec![AffectedFile {
                path: "主 文件.txt".into(),
                moved_from: None,
                status: FileStatus::Modified,
            }]
        );
        confirm_restore(&mut s);
        let request = rx.try_recv().unwrap();
        assert_eq!(request["method"], "thread/revert");
        assert_eq!(request["params"]["beforeTurnId"], "first");
        assert_eq!(fs::read_to_string(&path).unwrap(), "last\n");
        s.sessions[ChatId(0)].history.loading = false;
        reverted(&mut s, ChatId(0), success);
        if !success {
            assert!(s.git.job.is_none());
            assert_eq!(fs::read_to_string(&path).unwrap(), "last\n");
        }
    }
    finish_job(&mut s);
    assert_eq!(fs::read_to_string(&path).unwrap(), "base\n");
}

#[test]
fn revert_modal_previews_affected_files_and_requires_confirmation() {
    let working = RepoTest::new();
    let path = working.0.join("主 文件.txt");
    fs::write(&path, "updated\n").unwrap();
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    let rx = crate::test_support::connect(&mut rt.state);
    let c = &mut rt.state.sessions[ChatId(0)];
    c.meta.thread = Some("thread".into());
    c.session.subscription = crate::chat::Subscription::Subscribed;
    c.workspace.project = working.0.clone();
    let user = crate::items::Item::parse(
        "first",
        &json!({
            "type":"userMessage", "id":"prompt", "content":[{"type":"text","text":"edit file"}]
        }),
        false,
    )
    .unwrap();
    let fc = crate::items::Item::parse(
        "first",
        &json!({
            "type":"fileChange", "id":"fc", "status":"completed",
            "changes":[{"path":"主 文件.txt","kind":{"type":"update"},"diff":"@@ -1 +1 @@\n-base\n+updated\n"}]
        }),
        false,
    )
    .unwrap();
    c.history.prepend(vec![user, fc]);
    rt.state.confirm_revert(0);
    rt.frame(0.);

    assert!(rt.find("checkpoint-estimated-files").is_some());
    assert!(rt.find("git-checkpoint").is_some());
    let texts: Vec<_> = rt.elements().into_iter().filter_map(|e| e.text).collect();
    assert!(texts.iter().any(|t| t == "主 文件.txt"));
    assert!(texts.iter().any(|t| t == "还原修改"));

    while rx.try_recv().is_ok() {}
    rt.click("git-checkpoint");
    rt.frame(0.02);
    assert!(rt.state.git.history.reading.is_some());
    assert!(
        rx.try_iter()
            .any(|r| r["method"] == "thread/turns/list")
    );

    let token = rt.state.git.history.serial;
    rt.update(|s, tx| {
        page(
            s,
            token,
            &json!({"data":[{
                "id":"first", "itemsView":"full", "status":"completed", "items":[{
                    "type":"fileChange", "status":"completed", "changes":[{
                        "path":"主 文件.txt", "kind":{"type":"update"},
                        "diff":"@@ -1 +1 @@\n-base\n+updated\n"
                    }]
                }]
            }]}),
        );
        while s.git.job.is_some() || poll(s) {
            if let Some(job) = s.git.job.take() {
                let result = job
                    .rx
                    .recv_timeout(std::time::Duration::from_secs(30))
                    .unwrap();
                assert!(result.is_ok(), "git job failed: {:?}", result.err());
                super::super::finish(s, job.kind, result, tx);
            }
        }
        assert!(s.git.history.ready.is_some());
    });
    rt.frame(0.04);

    assert!(rt.find("git-checkpoint-ready").is_some());
    assert!(rt.find("checkpoint-verified-files").is_some());
    assert!(rt.find("git-checkpoint-confirm").is_some());
    assert!(
        !rx.try_iter()
            .any(|r| r["method"] == "thread/revert")
    );

    rt.click("git-checkpoint-confirm");
    rt.frame(0.06);
    assert!(
        rx.try_iter()
            .any(|r| r["method"] == "thread/revert")
    );
}

#[test]
fn active_history_spills_exact_patches_and_reuses_them_for_rollback() {
    let working = RepoTest::new();
    let root = &working.0;
    let path = root.join("主 文件.txt");
    fs::write(&path, "changed\n").unwrap();
    let patch = String::from_utf8(local_patch(root, false, &[]).unwrap()).unwrap();
    let mut s = State::new();
    let id = s.sessions.active;
    s.sessions[id].workspace.project = root.clone();
    s.sessions[id].turn_state.id = Some("work".into());
    notify(
        &mut s,
        id,
        "turn/diff/updated",
        &json!({"turnId":"work","diff":patch}),
    );
    // A single large replacement in another turn pushes both out of the hot set.
    let large = "x".repeat(8 * 1024 * 1024 + 1);
    s.git.history.aggregates.replace(id, "next", &large);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while history_bytes(&s, id) != 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "aggregate memory did not drop"
        );
        std::thread::yield_now();
    }
    s.git.history.aggregates.replace(id, "next", "");
    ensure_session(&mut s, id);
    assert_eq!(s.git.history.sessions[&id].patch, patch);
    let saved = s.git.history.aggregates.get(id, "work").unwrap().clone();
    notify(
        &mut s,
        id,
        "turn/diff/updated",
        &json!({"turnId":"work", "diff":""}),
    );
    assert_eq!(history_bytes(&s, id), 0);
    ensure_session(&mut s, id);
    assert!(s.git.history.sessions[&id].patch.is_empty());
    prepare(root, vec![Source::Diff(saved)])
        .unwrap()
        .restore()
        .unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "base\n");
}

#[test]
fn checkpoint_keeps_identical_relative_paths_in_separate_repositories() {
    let a = RepoTest::new();
    let b = RepoTest::new();
    let paths = [a.0.join("主 文件.txt"), b.0.join("主 文件.txt")];
    fs::write(&paths[0], "first\n").unwrap();
    fs::write(&paths[1], "second\n").unwrap();
    let plan = preflight::prepare_roots(vec![(a.0.clone(), diff(&a.0)), (b.0.clone(), diff(&b.0))])
        .unwrap();
    assert_eq!(plan.changes.len(), 2);
    assert_ne!(plan.changes[0].path, plan.changes[1].path);
    fs::write(&paths[1], "later\n").unwrap();
    assert!(plan.restore().is_err());
    assert_eq!(fs::read(&paths[0]).unwrap(), b"first\n");
    fs::write(&paths[1], "second\n").unwrap();
    plan.restore().unwrap();
    for path in paths {
        assert_eq!(fs::read(path).unwrap(), b"base\n");
    }
}
