use super::*;
use rune::{Env, Key, Runtime};
use std::time::{Duration, Instant};

fn settle(rt: &mut Runtime<State>) {
    rt.frame(0.05);
    rt.settle_all();
    rt.frame(0.05);
}

fn wait_for_action(rt: &mut Runtime<State>) {
    let deadline = Instant::now() + Duration::from_secs(6);
    while rt
        .state
        .viewer
        .as_ref()
        .is_some_and(|v| v.pending.is_some())
    {
        rt.update_if(State::poll_viewer);
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    if let Some(viewer) = &rt.state.viewer {
        panic!("viewer still open: {:?}", viewer.message);
    }
    settle(rt);
}

fn picture(rt: &mut Runtime<State>) {
    let image = rt
        .state
        .cache
        .as_ref()
        .unwrap()
        .rgba(420, 280, vec![255; 420 * 280 * 4]);
    image.wait().unwrap();
    rt.update(|s, _| s.viewer = Some(Viewer::image("示例.png".into(), image)));
    settle(rt);
}

fn draw(rt: &mut Runtime<State>, tool: &str, from: Point, to: Point) {
    rt.click_by_role("radio", tool);
    settle(rt);
    let (x, y) = rt.find("image-canvas").unwrap();
    rt.pointer_down(x + from[0], y + from[1]);
    rt.pointer_move(x + to[0], y + to[1]);
    rt.pointer_up(x + to[0], y + to[1]);
    settle(rt);
}

#[test]
fn crop_is_private_by_default_and_editable_after_reference() {
    let mut rt = crate::app().headless_runtime((840., 590.), Env::new(true, 1.));
    rt.state
        .sessions
        .current_mut()
        .input
        .draft
        .text
        .insert("原草稿");
    picture(&mut rt);
    draw(&mut rt, "框选", [80., 50.], [-80., -50.]);
    draw(&mut rt, "箭头", [-40., 25.], [42., -18.]);
    rt.click("picture-prompt");
    rt.paste("调整这里");
    settle(&mut rt);
    rt.click("picture-reference");
    wait_for_action(&mut rt);
    let draft = &rt.state.current().input.draft;
    assert_eq!(draft.text.text, "原草稿\n调整这里");
    assert_eq!(draft.user_parts().len(), 1);
    let Attachment::Annotated(edited) = &draft.files[0] else {
        panic!()
    };
    let output = rt.state.cache.as_ref().unwrap().load(edited.output.clone());
    assert_eq!(output.wait().unwrap(), [160, 100]);
    assert!(output.to_rgba().unwrap().2.iter().any(|&v| v < 200));
    rt.click("preview-0");
    settle(&mut rt);
    let v = rt.state.viewer.as_ref().unwrap();
    v.raster
        .borrow()
        .as_ref()
        .unwrap()
        .requested
        .handle
        .wait()
        .unwrap();
    rt.update_if(State::poll_viewer);
    settle(&mut rt);
    draw(&mut rt, "擦除", [-40., 25.], [-40., 25.]);
    rt.click("picture-undo");
    settle(&mut rt);
    rt.click("picture-redo");
    settle(&mut rt);
    rt.click("include-original");
    settle(&mut rt);
    rt.click("picture-reference");
    wait_for_action(&mut rt);
    let draft = &rt.state.current().input.draft;
    assert_eq!(draft.files.len(), 1);
    let Attachment::Annotated(edited) = &draft.files[0] else {
        panic!()
    };
    assert!(edited.drawing.with_original());
    let parts = draft.user_parts();
    let [UserPart::ImageData(crop), UserPart::ImageData(original)] = parts.as_slice() else {
        panic!("expected the selection and its original")
    };
    assert_eq!(crop, &edited.output);
    assert_eq!(original, &edited.original);
    let output = rt.state.cache.as_ref().unwrap().load(edited.output.clone());
    assert_eq!(output.wait().unwrap(), [160, 100]);
    assert!(output.to_rgba().unwrap().2.iter().all(|&v| v == 255));

    let (x, y) = rt.find("preview-0").unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    settle(&mut rt);
    rt.click("open-link");
    settle(&mut rt);
    let viewer = rt.state.viewer.as_ref().unwrap();
    assert_eq!(viewer.draft_index, Some(0));
    assert!(viewer.editor.drawing.with_original());
}

#[test]
fn zoomed_file_crop_keeps_native_pixels_after_source_is_deleted() {
    let mut rt = crate::app().headless_runtime((840., 590.), Env::new(true, 1.));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("原图.png");
    let rgba = vec![255; 1200 * 800 * 4];
    std::fs::write(&path, rune::encode_png_rgba8(1200, 800, &rgba).unwrap()).unwrap();
    rt.update(|s, tx| crate::links::open_local(s, path.clone(), None, tx));
    settle(&mut rt);
    let v = rt.state.viewer.as_ref().unwrap();
    v.raster
        .borrow()
        .as_ref()
        .unwrap()
        .requested
        .handle
        .wait()
        .unwrap();
    rt.update_if(State::poll_viewer);
    settle(&mut rt);
    rt.click_by_role("button", "放大");
    settle(&mut rt);
    let scale = rt.state.viewer.as_ref().unwrap().zoom.scale();
    draw(
        &mut rt,
        "框选",
        [-100. * scale, -80. * scale],
        [100. * scale, 80. * scale],
    );
    draw(&mut rt, "画笔", [-24., 12.], [24., 12.]);
    rt.click("picture-reference");
    wait_for_action(&mut rt);
    std::fs::remove_file(path).unwrap();
    let Attachment::Annotated(image) = &rt.state.current().input.draft.files[0] else {
        panic!()
    };
    let cache = rt.state.cache.as_ref().unwrap();
    assert_eq!(
        cache.load(image.original.clone()).wait().unwrap(),
        [1200, 800]
    );
    assert_eq!(cache.load(image.output.clone()).wait().unwrap(), [200, 160]);
}

#[test]
fn direct_send_uses_only_current_crop_and_preserves_composer() {
    let mut rt = crate::app().headless_runtime((1080., 780.), Env::new(true, 1.));
    let requests = crate::test_support::connect(&mut rt.state);
    let generative = rt.state.prefs.generative;
    let chat = rt.state.sessions.current_mut();
    chat.meta.thread = Some("thread".into());
    chat.session.subscription = crate::chat::Subscription::Subscribed;
    chat.session.generative = Some(generative);
    chat.input.draft.text.insert("保留这条草稿");
    chat.input
        .draft
        .files
        .push(Attachment::File("draft.md".into()));
    picture(&mut rt);
    draw(&mut rt, "框选", [-60., -40.], [60., 40.]);
    rt.click("include-original");
    settle(&mut rt);
    draw(&mut rt, "框选", [-160., -90.], [120., 76.]);
    draw(&mut rt, "文字", [-80., -20.], [-80., -20.]);
    rt.paste("对齐标题");
    settle(&mut rt);
    assert_eq!(rt.presented_focus_key(), Some("picture-caption"));
    rt.key(Key::Enter.into());
    settle(&mut rt);
    rt.click("picture-prompt");
    rt.paste("请修改");
    settle(&mut rt);
    assert_eq!(rt.presented_focus_key(), Some("picture-prompt"));
    rt.key(Key::Enter.into());
    rt.frame(0.02);
    wait_for_action(&mut rt);
    let sent = requests
        .try_iter()
        .find(|m| m["method"] == "turn/start")
        .unwrap();
    let input = sent["params"]["input"].as_array().unwrap();
    assert_eq!(input.len(), 2);
    assert_eq!(input[0]["text"], "请修改");
    let bytes = STANDARD
        .decode(
            input[1]["url"]
                .as_str()
                .unwrap()
                .strip_prefix("data:image/png;base64,")
                .unwrap(),
        )
        .unwrap();
    let image = rt.state.cache.as_ref().unwrap().load(bytes);
    assert_eq!(image.wait().unwrap(), [280, 166]);
    assert!(image.to_rgba().unwrap().2.iter().any(|&v| v < 200));
    let draft = &rt.state.current().input.draft;
    assert_eq!(draft.text.text, "保留这条草稿");
    assert_eq!(draft.files[0].name(), "draft.md");
}
