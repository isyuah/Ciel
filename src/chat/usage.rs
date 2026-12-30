use super::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct TokenCounts {
    pub total: Option<u64>,
    pub input: Option<u64>,
    pub cached: Option<u64>,
    pub output: Option<u64>,
    pub reasoning: Option<u64>,
}
impl TokenCounts {
    fn parse(v: &Value) -> Self {
        let count = |snake: &str, camel: &str| v[snake].as_u64().or_else(|| v[camel].as_u64());
        Self {
            total: count("total_tokens", "totalTokens"),
            input: count("input_tokens", "inputTokens"),
            cached: count("cached_input_tokens", "cachedInputTokens"),
            output: count("output_tokens", "outputTokens"),
            reasoning: count("reasoning_output_tokens", "reasoningOutputTokens"),
        }
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct TokenUsage {
    pub last: TokenCounts,
    pub total: TokenCounts,
    pub context_window: Option<u64>,
    pub auto_compact_limit: Option<u64>,
}
impl TokenUsage {
    pub fn parse(v: &Value) -> Self {
        let limit = |key: &str| v[key].as_u64().filter(|&n| n > 0);
        Self {
            last: TokenCounts::parse(v.get("last").unwrap_or(&v["last_token_usage"])),
            total: TokenCounts::parse(v.get("total").unwrap_or(&v["total_token_usage"])),
            context_window: limit("modelContextWindow").or_else(|| limit("model_context_window")),
            auto_compact_limit: limit("modelAutoCompactTokenLimit")
                .or_else(|| limit("autoCompactTokenLimit"))
                .or_else(|| limit("model_auto_compact_token_limit")),
        }
    }
}
#[derive(Default, Clone)]
pub struct StreamMetrics {
    burst_start: Option<Instant>,
    burst_end: Option<Instant>,
    active_secs: f64,
    turn_start: Option<Instant>,
    pub last_tps: Option<f64>,
    pub last_duration_ms: Option<u64>,
}
impl StreamMetrics {
    pub fn on_turn_start(&mut self, now: Instant) {
        self.burst_start = None;
        self.burst_end = None;
        self.active_secs = 0.0;
        self.turn_start = Some(now);
    }
    pub fn on_delta(&mut self, now: Instant) {
        if self.burst_start.is_none() {
            self.burst_start = Some(now);
        }
        self.burst_end = Some(now);
    }
    pub fn close_burst(&mut self) {
        if let (Some(start), Some(end)) = (self.burst_start.take(), self.burst_end.take())
            && end > start
        {
            self.active_secs += (end - start).as_secs_f64();
        }
    }
    pub fn on_usage(&mut self, usage: &TokenUsage) {
        self.close_burst();
        let output = usage.last.output.unwrap_or_default();
        let secs = std::mem::take(&mut self.active_secs);
        if output > 0 && secs >= 0.05 {
            self.last_tps = Some(output as f64 / secs);
        }
    }
    pub fn on_turn_end(&mut self, now: Instant) {
        self.close_burst();
        if let Some(start) = self.turn_start.take()
            && now >= start
        {
            self.last_duration_ms = Some((now - start).as_millis() as u64);
        }
    }
    pub fn clear_live(&mut self) {
        self.burst_start = None;
        self.burst_end = None;
        self.active_secs = 0.0;
        self.turn_start = None;
    }
}
