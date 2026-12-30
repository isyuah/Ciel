use super::*;

#[test]
fn a_live_patch_replaces_the_previous_file_set_and_survives_completion() {
    use crate::items::{History, Item};
    use serde_json::json;
    let mut h = History::default();
    let event = json!({"id":"edit", "type":"fileChange", "changes":[]});
    h.snapshot(Item::parse("turn", &event, true).unwrap());
    let changes = json!([
        {"path":"a.rs", "kind":{"type":"update", "move_path":"b.rs"}, "diff":"@@ -8,2 +8,2 @@\n fn f() {\n-before\n+after\n"},
        {"path":"c.rs", "kind":{"type":"add"}, "diff":"a\nb\n"},
        {"path":"d.rs", "kind":{"type":"delete"}, "diff":"c\n"}
    ]);
    h.patch_updated("turn", "edit", &json!([changes[1]]));
    h.patch_updated("turn", "edit", &changes);
    h.snapshot(Item::parse("turn", &event, false).unwrap());
    h.patch_updated("turn", "edit", &json!([]));
    let changes = &h.items[0].changes;
    assert_eq!(changes.len(), 3);
    let moved = &changes[0].state().files()[0];
    assert_eq!(moved.path(), "b.rs");
    assert_eq!(moved.hunks[0].lines[1].old, Some(9));
    assert_eq!((moved.additions(), moved.deletions()), (1, 1));
    assert_eq!(changes[1].state().files()[0].additions(), 2);
    assert_eq!(changes[2].state().files()[0].deletions(), 1);
}

#[test]
fn long_patch_scrolls_to_its_last_line_inside_the_timeline() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    let data = serde_json::json!({"type":"fileChange","id":"patch", "changes":[
        {"path":"test.txt","kind":{"type":"add"},"diff":"line\n".repeat(150)}
    ]});
    let mut item = crate::items::Item::parse("turn", &data, false).unwrap();
    item.group_open = true;
    item.expanded = true;
    rt.state.sessions[ChatId(0)].history.snapshot(item);
    rt.frame(0.);
    let (x, y) = rt.find("diff-0-turn/patch-0").unwrap();
    let header = rt.find("detail-turn/patch").unwrap();
    let visible = |s: &State| {
        s.current().history.items[0].changes[0]
            .state()
            .visible_rows()
    };
    let last = rt.state.current().history.items[0].changes[0]
        .state()
        .row_count()
        - 1;
    assert!(!visible(&rt.state).contains(&last));
    rt.wheel(x, y, -4000.);
    rt.frame(1. / 60.);
    rt.settle_all();
    rt.frame(1. / 60.);
    assert!(
        visible(&rt.state).contains(&last),
        "{:?}",
        visible(&rt.state)
    );
    assert_eq!(rt.find("detail-turn/patch").unwrap(), header);
}

#[test]
fn patch_diff_view_rebuilds_state_after_release_or_snapshot_replacement() {
    let mut rt = crate::app().headless_runtime((1040., 800.), rune::Env::new(true, 1.));
    let data = serde_json::json!({"type":"fileChange","id":"patch", "changes":[
        {"path":"test.txt","kind":{"type":"add"},"diff":"line\n".repeat(150)}
    ]});
    let mut item = crate::items::Item::parse("turn", &data, true).unwrap();
    item.group_open = true;
    item.expanded = true;
    rt.state.sessions[ChatId(0)].history.snapshot(item);
    rt.frame(0.);
    let (x, y) = rt.find("diff-0-turn/patch-0").unwrap();

    // 模拟切换会话释放视图后，旧界面树在重绘前收到滚轮事件
    rt.state.sessions[ChatId(0)].history.release_views();
    rt.wheel(x, y, -400.);
    rt.frame(1. / 60.);

    // 模拟完成快照整体替换 changes 后，在重绘前收到滚轮事件
    let completed = crate::items::Item::parse("turn", &data, false).unwrap();
    rt.state.sessions[ChatId(0)].history.snapshot(completed);
    rt.wheel(x, y, -400.);
    rt.frame(2. / 60.);
}
