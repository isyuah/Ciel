use super::*;

use serde_json::json;
use std::time::{Duration, Instant};

#[test]
fn cache_hit_rate_handles_zero_and_clamps_overflow() {
    assert_eq!(cache_hit_rate(0, 0), None);
    assert_eq!(cache_hit_rate(150_000, 200_000), Some(75.0));
    assert_eq!(cache_hit_rate(250_000, 200_000), Some(100.0));
}

#[test]
fn stream_metrics_excludes_tool_execution_time_from_tps() {
    let mut metrics = crate::chat::StreamMetrics::default();
    let t0 = Instant::now();
    metrics.on_turn_start(t0);
    // 0.5s of reasoning streaming
    metrics.on_delta(t0);
    metrics.on_delta(t0 + Duration::from_millis(500));
    // Tool starts -> closes burst; 10s tool execution produces no deltas
    metrics.close_burst();
    // 0.5s of final answer streaming
    metrics.on_delta(t0 + Duration::from_secs(11));
    metrics.on_delta(t0 + Duration::from_millis(11_500));
    metrics.on_usage(&crate::chat::TokenUsage::parse(
        &json!({"last": {"outputTokens": 120}}),
    ));
    metrics.on_turn_end(t0 + Duration::from_secs(12));

    let tps = metrics.last_tps.expect("should compute streaming tps");
    assert!((tps - 120.0).abs() < 1.0, "expected ~120 tok/s, got {tps}");
    assert_eq!(metrics.last_duration_ms, Some(12_000));
}

#[test]
fn magpie_route_displays_arrow_without_mutating_user_selection_and_clears_on_pick() {
    let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    rt.update(|s, _| {
            s.config.models = vec![
                json!({"model":"group/auto-route","displayName":"Auto-Route","defaultReasoningEffort":"medium","supportedReasoningEfforts":[{"reasoningEffort":"medium"},{"reasoningEffort":"high"}]}),
                json!({"model":"anzhiyu/gpt-6.3-astra","displayName":"GPT-6.3 Astra","defaultReasoningEffort":"high","supportedReasoningEfforts":[{"reasoningEffort":"medium"},{"reasoningEffort":"high"}]}),
            ];
            s.sessions[ChatId(0)].input.options.model = Some("group/auto-route".into());
            s.sessions[ChatId(0)].input.options.effort = Some("medium".into());
            s.sessions[ChatId(0)].runtime.route = Some(crate::magpie::Route {
                seq: 42,
                id: Some(7),
                model: "anzhiyu/gpt-6.3-astra".into(),
                effort: Some("high".into()),
                served: Some("gpt-6.3-astra".into()),
                done: true,
                status: Some(200),
            });
            s.tip = Some(Tip::Model);
        });
    rt.frame(0.05);
    assert!(rt.find("model-asked").is_some());
    assert!(rt.find("model-route-arrow").is_some());
    assert!(rt.find("model-actual").is_some());
    assert!(rt.find("model-info-card").is_some());
    // Original user selection must never be overwritten by Magpie route info.
    assert_eq!(
        rt.state.current().input.options.model.as_deref(),
        Some("group/auto-route")
    );
    assert_eq!(
        rt.state.current().input.options.effort.as_deref(),
        Some("medium")
    );

    // Manually picking a different model clears stale route display.
    rt.click("model");
    rt.frame(0.05);
    rt.click("model-anzhiyu/gpt-6.3-astra");
    rt.frame(0.05);
    assert!(rt.state.current().runtime.route.is_none());
    assert!(rt.find("model-route-arrow").is_none());
    assert!(rt.find("model-selected").is_some());
}

#[test]
fn tooltip_card_hover_keeps_card_alive_for_scrolling_and_closes_after_leave() {
    let mut rt = crate::app().headless_runtime((1180., 800.), rune::Env::new(true, 1.));
    rt.window_focus(true);
    rt.frame(0.);
    rt.settle_all();

    let (mx, my) = rt.find("model").expect("model trigger mounted");
    rt.pointer_move(mx, my);
    rt.frame(0.20);
    rt.settle_all();
    assert_eq!(rt.state.tip, Some(Tip::Model));
    let (cx, cy) = rt.find("model-info-card").expect("model tooltip card mounted");

    // Move pointer onto the tooltip card and wait well past LEAVE_DELAY_MS.
    rt.pointer_move(cx, cy);
    rt.frame(0.05);
    rt.frame(0.30);
    rt.frame(0.30);
    assert_eq!(rt.state.tip, Some(Tip::Model));
    assert!(rt.find("model-info-card").is_some());

    // Wheel scrolling on the tooltip card keeps it open.
    rt.wheel(cx, cy, -60.);
    rt.frame(0.10);
    assert_eq!(rt.state.tip, Some(Tip::Model));

    // Leaving both card and trigger closes the tooltip after the leave grace period.
    rt.pointer_move(10., 10.);
    rt.frame(0.05);
    assert_eq!(rt.state.tip, Some(Tip::Model));
    rt.frame(0.20);
    assert_eq!(rt.state.tip, None);
}

#[test]
fn project_tooltip_counts_multi_root_and_project_id_sessions_matching_sidebar() {
    let mut s = State::new();
    let mut tx = rune::Tx::default();
    crate::sidebar::response(
        &mut s,
        crate::sidebar::Request::Projects(0),
        &json!({
            "data": [
                {
                    "id": "proj-multi",
                    "name": "MultiRoot",
                    "roots": [
                        {"path": "D:/MultiRoot/api"},
                        {"path": "D:/MultiRoot/web"}
                    ]
                },
                {
                    "id": "proj-other",
                    "name": "Other",
                    "roots": [{"path": "D:/Other"}]
                }
            ]
        }),
    );

    // 1. Primary root thread
    s.register(&json!({"id": "t-root1", "cwd": "D:/MultiRoot/api"}));
    // 2. Second root thread
    s.register(&json!({"id": "t-root2", "cwd": "D:/MultiRoot/web"}));
    // 3. Session associated via explicit projectId even though cwd is elsewhere
    s.register(&json!({"id": "t-explicit", "cwd": "D:/Scratch", "projectId": "proj-multi"}));
    // 4. Local draft session in second root (counted by sidebar when it has local draft content)
    s.new_in(
        PathBuf::from("D:/MultiRoot/web"),
        crate::chat::WorkspaceKind::Project,
        &mut tx,
    );
    let draft_id = s.sessions.active;
    s.sessions[draft_id].input.draft.text = rune::TextEdit::new("待发送草稿");
    s.sessions[draft_id].workspace.project_id = Some("proj-multi".into());
    // Excluded: archived, deleted, subagent, and other project
    s.register(&json!({"id": "t-archived", "cwd": "D:/MultiRoot/api", "archived": true}));
    let archived = s.sessions.threads["t-archived"];
    s.sessions[archived].meta.archived = true;
    s.register(&json!({"id": "t-deleted", "cwd": "D:/MultiRoot/api"}));
    let deleted = s.sessions.threads["t-deleted"];
    s.sessions[deleted].meta.deleted = true;
    s.register(&json!({"id": "t-sub", "cwd": "D:/MultiRoot/api", "parentThreadId": "t-root1"}));
    let sub = s.sessions.threads["t-sub"];
    s.sessions[sub].meta.subagent = true;
    s.register(&json!({"id": "t-other", "cwd": "D:/Other"}));

    assert_eq!(
        project_session_count(&s, Path::new("D:/MultiRoot/api")),
        4
    );
    assert_eq!(
        project_session_count(&s, Path::new("D:/MultiRoot/web")),
        4
    );
    assert_eq!(project_session_count(&s, Path::new("D:/Other")), 1);
}
