use super::*;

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
