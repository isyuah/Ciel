use crate::items::Item;
use chrono::{DateTime, Datelike, Local, NaiveDate};
use serde_json::Value;

#[derive(Default)]
pub struct TurnTime {
    pub start: Option<u64>,
    first: Option<u64>,
    end: Option<u64>,
    duration: Option<u64>,
}
impl TurnTime {
    pub fn update(&mut self, turn: &Value) {
        let ms = |key: &str| turn[key].as_u64()?.checked_mul(1000);
        self.start = ms("startedAt").or(self.start);
        self.end = ms("completedAt").or(self.end);
        self.duration = turn["durationMs"].as_u64().or(self.duration);
    }
    pub fn observe(&mut self, item: &Item) {
        if let Some(ms) = item.started_ms {
            self.first = Some(self.first.map_or(ms, |first| first.min(ms)));
        }
    }
    pub fn duration_ms(&self, answer: Option<&Item>) -> Option<u64> {
        let span = answer
            .and_then(|item| item.completed_ms)
            .zip(self.first)
            .and_then(|(end, start)| end.checked_sub(start));
        span.or(self.duration)
            .or_else(|| self.end?.checked_sub(self.start?))
    }
    pub fn elapsed(&self, answer: &Item) -> Option<String> {
        let ms = self.duration_ms(Some(answer))?;
        Some(format!("用时 {}", format_duration(ms)))
    }
}
pub fn format_duration(ms: u64) -> String {
    if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.)
    } else {
        format!("{}m {:02}s", ms / 60000, ms / 1000 % 60)
    }
}
fn pattern(day: NaiveDate, today: NaiveDate) -> &'static str {
    if day == today {
        "%H:%M"
    } else if Some(day) == today.pred_opt() {
        "昨天 %H:%M"
    } else if day.year() == today.year() {
        "%m-%d %H:%M"
    } else {
        "%Y-%m-%d %H:%M"
    }
}
pub fn local_time(ms: u64) -> Option<String> {
    let time = DateTime::from_timestamp_millis(ms.try_into().ok()?)?.with_timezone(&Local);
    Some(
        time.format(pattern(time.date_naive(), Local::now().date_naive()))
            .to_string(),
    )
}
#[test]
fn final_answer_uses_full_turn_and_old_records_fall_back_to_seconds() {
    use serde_json::json;
    let mut t = TurnTime::default();
    let user = Item::parse(
        "t",
        &json!({"type":"userMessage","id":"u","startedAtMs":1000}),
        false,
    )
    .unwrap();
    let answer = Item::parse(
        "t",
        &json!({"type":"agentMessage","id":"a","startedAtMs":12000,"completedAtMs":13400}),
        false,
    )
    .unwrap();
    assert_eq!(t.elapsed(&answer), None);
    t.update(&json!({"startedAt":1,"completedAt":139}));
    assert_eq!(t.elapsed(&answer).unwrap(), "用时 2m 18s");
    t.observe(&user);
    t.observe(&answer);
    assert_eq!(t.elapsed(&answer).unwrap(), "用时 12.4s");
}
