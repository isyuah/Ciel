use super::*;

#[test]
fn image_menu_enables_export_once_after_decode() {
    let (mut state, image, release) = crate::media::deferred_image("assets/ciel.png");
    LinkMenu::image(
        &mut state,
        "ciel.png".into(),
        image.clone(),
        PointerPress { x: 120., y: 100. },
        &mut Tx::default(),
    );
    let mut rt = rune::Runtime::new(
        state,
        |s, _| {
            el().w_full()
                .h_full()
                .child(s.link_menu.as_ref().unwrap().view(s))
        },
        (600., 400.),
        rune::Env::new(true, 1.),
    );
    rt.frame(0.);
    let buttons_disabled = |rt: &rune::Runtime<State>| {
        ["复制图片", "另存为…"].map(|label| rt.find_by_role("button", label).unwrap().disabled)
    };
    assert_eq!(buttons_disabled(&rt), [true; 2]);
    assert!(!rt.state.poll(1., &mut Tx::default()));

    release();
    image.wait().unwrap();
    assert!(rt.update_if(|s, tx| s.poll(2., tx)));
    rt.frame(1. / 60.);
    assert_eq!(buttons_disabled(&rt), [false; 2]);
    assert!(!rt.state.poll(3., &mut Tx::default()));
}

#[test]
fn plain_selection_adds_a_quote_without_changing_the_editor() {
    let mut rt = rune::Runtime::new(
        State::new(),
        |s, _| {
            let mut root = rune::col()
                .w_full()
                .h_full()
                .child(
                    rune::col()
                        .w_full()
                        .on_secondary_press(LinkMenu::selection)
                        .child(
                            ui::label("selected text", 16., 450.)
                                .key("sample")
                                .selectable(true),
                        ),
                )
                .child(
                    ui::search(&s.current().input.draft.text, "prompt", "对话输入")
                        .on_edit(|s: &mut State| &mut s.sessions[ChatId(0)].input.draft.text),
                );
            if let Some(menu) = &s.link_menu {
                root = root.child(menu.view(s));
            }
            root
        },
        (600., 400.),
        rune::Env::new(true, 1.),
    );
    let edit = &mut rt.state.sessions[ChatId(0)].input.draft.text;
    edit.insert("ab");
    edit.set_selection(1, 1);
    rt.frame(0.);
    let (x, y) = rt.find("sample").unwrap();
    rt.pointer_down(1., y);
    rt.pointer_move(x + 65., y);
    rt.pointer_up(x + 65., y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(0.1);
    assert!(rt.state.link_menu.is_some());
    rt.click("quote-selection");
    rt.frame(0.2);
    assert_eq!(rt.state.current().input.draft.text.text, "ab");
    assert_eq!(rt.state.current().input.draft.quotes, ["selected text"]);
    assert_eq!(rt.presented_focus_key(), Some("prompt"));
}
#[test]
fn missing_image_at_window_corner_copies_path_without_clipping() {
    let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    let missing = cache.file_scaled("missing.png", 320., 1.);
    assert!(missing.wait().is_err() && missing.is_not_found());
    let mut state = State::new();
    state.cache = Some(Rc::new(cache));
    let mut rt = rune::Runtime::new(
        state,
        |s, _| {
            let image = s
                .cache
                .as_ref()
                .unwrap()
                .file_scaled("missing.png", 320., 1.);
            let mut root = rune::col().w_full().h_full().child(
                crate::media::broken(Path::new("missing.png"), image)
                    .w_full()
                    .h_full(),
            );
            if let Some(menu) = &s.link_menu {
                root = root.child(menu.view(s));
            }
            root
        },
        (320., 200.),
        rune::Env::new(true, 1.),
    );
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    rt.frame(0.);
    rt.secondary_down(317., 198.);
    rt.secondary_up(317., 198.);
    rt.frame(0.1);
    let (x, y) = rt.find("link-menu").unwrap();
    assert!(x + 95. <= 320. && y < 180.);
    rt.click("copy-path");
    assert_eq!(
        clip.text().as_deref().map(String::as_str),
        Some("missing.png")
    );
}
#[test]
fn missing_gallery_image_in_memoized_markdown_keeps_its_project_path() {
    let mut rt = crate::app().headless_runtime((1020., 900.), rune::Env::new(true, 1.));
    crate::timeline::demo(&mut rt.state);
    let project = std::env::temp_dir();
    let path = project.join("ciel-missing-gallery-1.png");
    rt.state.sessions[ChatId(0)].workspace.project = project;
    rt.state.sessions[ChatId(0)].history.items[3].body =
        "![a](ciel-missing-gallery-1.png)\n\n![b](ciel-missing-gallery-2.png)".into();
    rt.frame(0.);
    let missing = rt
        .state
        .cache
        .as_ref()
        .unwrap()
        .file_scaled(&path, 352., 1.);
    assert!(missing.wait().is_err());
    rt.frame(0.1);
    rt.settle_all();
    let (x, y) = rt.find("media-inline-0-demo/4-0-0").unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(0.2);
    let menu = rt.state.link_menu.as_ref().unwrap();
    assert_eq!(menu.path.as_ref(), Some(&path));
    assert!(menu.image.is_none());
}
#[test]
fn local_targets_resolve_from_the_project_and_decode_once() {
    let root = std::env::current_dir().unwrap();
    let path = root.join("预览 图.png");
    let file_url = Url::from_file_path(&path).unwrap();
    for address in [
        "预览%20图.png",
        "预览%20图.png:15:8",
        "预览 图.png#L4",
        file_url.as_str(),
    ] {
        let Target::Local(actual) = Target::resolve(address, &root).unwrap() else {
            panic!()
        };
        assert_eq!(actual, path);
    }
    assert!(Target::resolve("javascript:alert(1)", &root).is_err());
    assert!(Target::resolve("file://server/share/a.png", &root).is_err());
    #[cfg(windows)]
    for address in [
        "E:/Proj/image.png",
        "file:///E:/Proj/image.png",
        r"E:\Proj\image.png",
        "/E:/Proj/image.png",
    ] {
        let Target::Local(actual) = Target::resolve(address, &root).unwrap() else {
            panic!()
        };
        assert_eq!(actual, Path::new("E:/Proj/image.png"));
    }
}

#[test]
fn inline_image_remeasures_after_decode_and_opens_without_a_draft() {
    let mut rt = crate::app().headless_runtime((1020., 1000.), rune::Env::new(true, 1.));
    crate::timeline::demo(&mut rt.state);
    rt.state.sessions[ChatId(0)].history.items[3].body = "![壁纸](assets/twilight.png)".into();
    rt.frame(0.);
    let path = rt
        .state
        .current()
        .workspace
        .project
        .join("assets/twilight.png");
    let image = rt.state.cache.as_ref().unwrap().file_resized(
        path,
        [rt.state.inline_images.side() as f32; 2],
        1.,
        rune::SurfaceFit::Fit,
    );
    image.wait().unwrap();
    let [w, h] = image.intrinsic_size().unwrap();
    rt.frame(1. / 60.);
    rt.settle_all();
    rt.frame(1. / 60.);
    let rect = rt.find_by_role("button", "壁纸").unwrap().rect;
    assert!((rect[3] - rect[2] * h / w).abs() < 1.);
    rt.click_by_role("button", "壁纸");
    assert!(rt.state.viewer.is_some());
}

#[test]
fn markdown_links_open_files_preview_images_and_copy_from_context_menu() {
    let mut rt = crate::app().headless_runtime((1040., 940.), rune::Env::new(true, 1.));
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    crate::timeline::demo(&mut rt.state);
    let project = rt.state.current().workspace.project.clone();
    rt.state.sessions[ChatId(0)].history.items[3].body =
        "[项目文件](Cargo.toml) · [图标](assets/ciel.png) · [文档](https://openai.com/)".into();
    rt.frame(0.);
    rt.click_by_role("link", "项目文件");
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.find("reader").is_some());
    assert!(rt.take_path_requests().is_empty());
    rt.click("file-external");
    let paths = rt.take_path_requests();
    assert_eq!(paths[0].path, project.join("Cargo.toml"));
    assert_eq!(paths[0].action, rune::PathAction::Open);
    rt.click("reader-hide");
    rt.frame(0.);
    rt.settle_all();
    let (x, y) = rt.find("https://openai.com/").unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(0.);
    assert!(rt.popup_menu().is_none());
    rt.click_by_role("button", "复制链接");
    assert_eq!(
        clip.text().as_deref().map(String::as_str),
        Some("https://openai.com/")
    );
    rt.click_by_role("link", "图标");
    assert!(rt.state.viewer.is_some());
    assert!(rt.state.current().input.draft.files.is_empty());
    rt.click("close-image");
    assert!(rt.state.viewer.is_none());
}
