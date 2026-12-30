use super::*;

#[test]
fn broken_gallery_images_settle_and_let_later_tiles_load() {
    let mut rt = crate::app().headless_runtime((1200., 900.), rune::Env::new(true, 1.));
    crate::timeline::demo(&mut rt.state);
    rt.state.sessions[ChatId(0)].history.items[3].body = [
        "![a](data:image/png;base64,YQ==)",
        "![b](data:image/png;base64,Yg==)",
        "![c](data:image/png;base64,Yw==)",
        "![icon](assets/ciel.png)",
    ]
    .join("\n\n");
    rt.frame(0.);
    for frame in 1..=5 {
        for image in rt.state.inline_images.pending.borrow().values() {
            let _ = image.wait();
        }
        rt.frame(frame as f64 / 60.);
    }
    assert!(rt.state.inline_images.pending.borrow().is_empty());
    assert!(rt.state.inline_images.waiting.borrow().is_empty());
    let cache = rt.state.cache.as_ref().unwrap();
    let icon = cache.file_scaled(
        rt.state.current().workspace.project.join("assets/ciel.png"),
        352.,
        1.,
    );
    assert!(icon.is_ready());
    rt.click_by_role("button", "ciel.png");
    assert!(rt.state.viewer.is_some());
}
