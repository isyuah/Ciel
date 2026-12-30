use super::*;

#[test]
fn gutter_wheel_scrolls_centered_timeline() {
    use serde_json::json;
    let mut rt = crate::app().headless_runtime((1440., 800.), rune::Env::new(true, 1.));
    rt.state.prefs.reading_width = 0;
    for i in 0..24 {
        let user = json!({"id":format!("u{i}"),"type":"userMessage","content":[{"type":"text","text":format!("问题 {i}")}]});
        let reply = json!({"id":format!("a{i}"),"type":"agentMessage","text":format!("回复内容 {i}\n\n{}", "详细说明。".repeat(24))});
        rt.state.sessions[ChatId(0)]
            .history
            .snapshot(Item::parse(&format!("t{i}"), &user, false).unwrap());
        rt.state.sessions[ChatId(0)]
            .history
            .snapshot(Item::parse(&format!("t{i}"), &reply, false).unwrap());
    }
    rt.frame(0.);
    rt.update(|_, tx| tx.scroll_to_bottom_instant("timeline"));
    rt.frame(0.);
    let timeline_rect = rt.presented("timeline").unwrap().0;
    let rows_rect = rt.presented("rows-0").unwrap().0;
    assert!(
        timeline_rect[2] > rows_rect[2] + 150.,
        "expected wide scroller gutter: timeline={timeline_rect:?} rows={rows_rect:?}"
    );
    let before = rt.scroll_offset_f64("timeline").unwrap().1;
    assert!(before > 200., "{before}");
    // Wheel in the right blank gutter outside the centered reading column.
    let right_gutter_x = rows_rect[0] + rows_rect[2] + 40.;
    let mid_y = timeline_rect[1] + timeline_rect[3] / 2.;
    rt.wheel(right_gutter_x, mid_y, 240.);
    rt.frame(1. / 60.);
    let after_right = rt.scroll_offset_f64("timeline").unwrap().1;
    assert!(
        after_right < before - 50.,
        "right gutter wheel did not scroll: before={before} after={after_right}"
    );
    // Wheel in the left blank gutter (avoiding the 28px rail on the far left).
    let left_gutter_x = rows_rect[0] - 40.;
    rt.wheel(left_gutter_x, mid_y, 240.);
    rt.frame(1. / 60.);
    let after_left = rt.scroll_offset_f64("timeline").unwrap().1;
    assert!(
        after_left < after_right - 50.,
        "left gutter wheel did not scroll: before={after_right} after={after_left}"
    );
}
