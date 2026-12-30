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
