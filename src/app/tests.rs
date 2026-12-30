use super::*;
use rune::Tx;

#[test]
fn idle_poll_has_no_frame_requests_or_fast_timers() {
    let mut s = State::new();
    s.new_chat(&mut Tx::default());
    s.poll(0., &mut Tx::default());
    let mut tx = Tx::default();
    assert!(!s.poll(1., &mut tx));
    assert!(!tx.request_poll);
    assert!(tx.wakes.is_empty());

    s.register(&serde_json::json!({"id":"idle", "updatedAt":1}));
    s.poll(2., &mut Tx::default());
    let mut tx = Tx::default();
    s.poll(3., &mut tx);
    assert!(!tx.request_poll);
    assert!(tx.wakes.iter().min().unwrap().as_secs_f64() >= 1.);
}
#[cfg(all(test, windows))]
#[test]
fn titlebar_routes_drag_and_double_click_but_keeps_controls_interactive() {
    use rune::runtime::{DragHitKind, drag_hit_at};
    for (width, scale) in [(840.0, 1.0), (1340.0, 1.5)] {
        let mut rt = app().headless_runtime(
            (width, 720.0),
            rune::Env {
                scale,
                system_dark: true,
            },
        );
        rt.frame(0.0);
        let hits = rt.core().window_drag_hits();
        assert_eq!(
            drag_hit_at(&hits, width * 0.6, ui::TITLEBAR_HEIGHT / 2.0),
            DragHitKind::Caption { double_click: true }
        );
        for key in ["toggle-sidebar", "find-message", "prompt"] {
            let (x, y) = rt.find(key).unwrap();
            assert_eq!(drag_hit_at(&hits, x, y), DragHitKind::Client, "{key}");
        }
    }
}
