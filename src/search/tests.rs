use super::*;
use matching::context;

#[test]
fn unicode_case_and_offsets() {
    assert_eq!(matches("İ中文A", "中文a", false), vec![2..9]);
    assert!(matches("a", "A", true).is_empty());
}
#[test]
fn stale_partial_results_are_ignored() {
    let mut s = State::new();
    s.search.global.stream = Some(5);
    notify(
        &mut s,
        "thread/search/partial",
        &json!({"requestId":4,"data":[{"thread":{"id":"old"}}]}),
    );
    assert!(s.search.global.results.is_empty());
}
#[test]
fn context_shows_late_unicode_hits_and_keeps_highlight_ranges_valid() {
    let body = format!("{}\n通道 Rust 语言", "前文".repeat(200));
    let line = context(&body, "RUST");
    assert!(line.starts_with('…'));
    assert_eq!(&line[matches(&line, "rust", false)[0].clone()], "Rust");
}
