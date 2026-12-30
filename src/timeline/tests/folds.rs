use super::*;
use serde_json::json;

const HEADER: &str = "plan-t/p";
const FOOTER: &str = "plan-footer-t/p";
const FRAME: f64 = 1. / 60.;

fn press(rt: &mut rune::Runtime<State>, title: &str) {
    let [x, y, w, h] = rt.find_all_by_role("button", title)[0].rect;
    rt.pointer_down(x + w / 2., y + h / 2.);
    rt.pointer_up(x + w / 2., y + h / 2.);
}

fn position(rt: &mut rune::Runtime<State>, key: &str, offset: f32) {
    rt.update(|_, tx| tx.scroll_key_to(key, offset));
    rt.frame(FRAME);
    rt.frame(FRAME);
}

fn plan_scene(height: f32, lines: usize, following: bool) -> rune::Runtime<State> {
    let mut rt = crate::app().headless_runtime((1120., height), rune::Env::new(true, 1.));
    let c = rt.state.sessions.current_mut();
    c.meta.thread = Some("thread".into());
    let h = &mut c.history;
    let before = json!({"id":"before","type":"agentMessage","text":"前文\n\n".repeat(24)});
    h.snapshot(Item::parse("t", &before, false).unwrap());
    let body = (1..=lines)
        .map(|i| format!("**步骤 {i}**　检查时间线中的消息状态，验证滚动与折叠行为。\n\n"))
        .collect::<String>();
    h.snapshot(Item::parse("t", &json!({"id":"p","type":"plan","text":body}), false).unwrap());
    if following {
        let work = json!({"id":"work","type":"reasoning","summary":["**回归检查**\n\n".to_owned() + &"验证结果\n\n".repeat(120)]});
        let mut item = Item::parse("t", &work, false).unwrap();
        item.group_open = true;
        item.expanded = true;
        h.snapshot(item);
    }
    rt.frame(0.);
    rt.settle_all();
    rt.frame(FRAME);
    rt
}

fn duration(rt: &mut rune::Runtime<State>, title: &str, key: &str, axis: usize) -> usize {
    let start = rt.presented(key).unwrap().0[axis];
    press(rt, title);
    let mut positions = [0.; 45];
    for value in &mut positions {
        rt.frame(FRAME);
        *value = rt.presented(key).unwrap().0[axis];
    }
    rt.frame(FRAME);
    let distance = rt.presented(key).unwrap().0[axis] - start;
    assert!(distance.abs() > 80., "{title} {positions:?}");
    let frames = positions
        .iter()
        .take_while(|&&p| (p - start) / distance < 0.95)
        .count()
        + 1;
    assert!((5..=20).contains(&frames), "{title} {positions:?}");
    frames
}

#[test]
fn plan_and_completed_fence_share_the_same_fold_duration() {
    let mut frames = Vec::new();
    for lines in [6, 55] {
        let mut rt = plan_scene(3200., lines, true);
        position(&mut rt, HEADER, 50.);
        frames.push(duration(&mut rt, "收起计划", FOOTER, 1));
        frames.push(duration(&mut rt, "展开计划", FOOTER, 1));
    }
    for lines in [42, 120] {
        let mut rt = crate::app().headless_runtime((1120., 3400.), rune::Env::new(true, 1.));
        let body = format!(
            "说明\n\n~~~rust\n{}~~~\n\n结束",
            "let x = 1;\n".repeat(lines)
        );
        let msg = json!({"id":"code","type":"agentMessage","text":body});
        rt.state
            .sessions
            .current_mut()
            .history
            .snapshot(Item::parse("t", &msg, false).unwrap());
        rt.frame(0.);
        rt.settle_all();
        rt.frame(FRAME);
        frames.push(duration(&mut rt, "收起", "message-t/code", 3));
        frames.push(duration(&mut rt, "展开", "message-t/code", 3));
    }
    assert!(
        frames.iter().max().unwrap() - frames.iter().min().unwrap() <= 3,
        "{frames:?}"
    );
}

#[test]
fn live_plan_folds_then_resumes_paced_streaming() {
    let mut rt = plan_scene(3200., 55, false);
    rt.update(|s, _| {
        let h = &mut s.sessions.current_mut().history;
        h.snapshot(Item::parse("t", &json!({"id":"p","type":"plan"}), true).unwrap());
    });
    rt.settle_all();
    rt.frame(FRAME);
    let close = duration(&mut rt, "收起计划", FOOTER, 1);
    let open = duration(&mut rt, "展开计划", FOOTER, 1);
    assert!(open.abs_diff(close) <= 3, "{open} {close}");
    assert_eq!(rt.scroll_pinned("timeline"), Some(true));
    let before = rt.presented("message-t/p").unwrap().0[3];
    rt.update(|s, _| {
        s.sessions
            .current_mut()
            .history
            .delta("t", "p", &"新进展\n\n".repeat(100))
    });
    for _ in 0..15 {
        rt.frame(FRAME);
    }
    let growth = rt.presented("message-t/p").unwrap().0[3] - before;
    assert!(growth > 0. && growth < 1800., "{growth}");
}

#[test]
fn sticky_plan_releases_at_its_end_and_collapses_around_the_visible_header() {
    let mut rt = plan_scene(800., 180, true);
    let view = rt.presented("timeline").unwrap().0;
    position(&mut rt, "detail-t/work", 33.);
    assert!(
        rt.presented(HEADER)
            .is_none_or(|(rect, _)| rect[1] + rect[3] <= view[1] + 1.)
    );
    assert!((rt.presented("group-t/work").unwrap().0[1] - view[1]).abs() < 1.);
    position(&mut rt, HEADER, 80.);
    rt.wheel(view[0] + view[2] / 2., view[1] + 200., -2200.);
    rt.frame(FRAME);
    assert!(rt.presented("message-t/p").unwrap().0[1] < view[1] - 2. * view[3]);
    assert!((rt.presented(HEADER).unwrap().0[1] - view[1]).abs() < 1.);
    press(&mut rt, "收起计划");
    let mut heights = Vec::new();
    for _ in 0..54 {
        rt.frame(FRAME);
        let header = rt.presented(HEADER).unwrap().0;
        assert!((header[1] - view[1]).abs() < 1., "{header:?} {view:?}");
        if let Some((footer, _)) = rt.presented(FOOTER) {
            heights.push(footer[1] - header[1] - header[3]);
        }
    }
    assert!(
        heights.windows(2).filter(|h| h[0] > h[1] + 1.).count() >= 5,
        "{heights:?}"
    );
    assert!(heights.last().unwrap().abs() < 1.);
    assert!(rt.presented("message-t/p").is_none());
    assert!(!rt.state.current().history.items[1].expanded);
    press(&mut rt, "展开计划");
    for _ in 0..45 {
        rt.frame(FRAME);
        assert!((rt.presented(HEADER).unwrap().0[1] - view[1]).abs() < 1.);
    }
    assert!(rt.presented("message-t/p").unwrap().0[3] > 3. * view[3]);
}
