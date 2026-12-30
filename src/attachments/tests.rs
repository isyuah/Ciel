use super::*;

#[test]
fn viewer_repaints_once_when_a_local_image_finishes_decoding() {
    for (path, valid) in [("assets/ciel.png", true), ("Cargo.toml", false)] {
        let (mut state, image, release) = crate::media::deferred_image(path);
        state.viewer = Some(Viewer::image(path.into(), image.clone()));
        let mut rt = rune::Runtime::new(
            state,
            |s, _| {
                col().w_full().h_full().child(viewer(
                    s.viewer.as_ref().unwrap(),
                    s.cache.as_ref().unwrap(),
                    (1040., 800.),
                    1.,
                ))
            },
            (1040., 800.),
            rune::Env::new(true, 1.),
        );
        rt.frame(0.);
        let has_text = |rt: &rune::Runtime<State>, text: &str| {
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some(text))
        };
        assert!(has_text(&rt, "正在加载图片…"));
        let mut tx = Tx::default();
        assert!(!rt.state.poll(1., &mut tx));
        assert!(!tx.request_poll && tx.wakes.is_empty());

        release();
        assert_eq!(image.wait().is_ok(), valid);
        assert!(rt.update_if(|s, tx| s.poll(2., tx)));
        rt.frame(1. / 60.);
        assert_eq!(rt.find("image-canvas").is_some(), valid);
        assert_eq!(has_text(&rt, "图片无法读取"), !valid);
        assert!(!rt.state.poll(3., &mut Tx::default()));
    }
}

#[test]
fn gallery_displays_a_window_sized_preview_but_exports_the_selected_original() {
    let cache = ImageCache::new(Arc::new(|| {})).with_default_limits(
        rune::ImageLimits::new()
            .with_first_frame_only(true)
            .with_gpu_only(true),
    );
    let parts = Rc::new(vec![
        UserPart::ImageData(
            include_bytes!("../../assets/twilight.png")
                .as_slice()
                .into(),
        ),
        UserPart::Image(PathBuf::from("assets/ciel.png")),
    ]);
    let mut viewer = Viewer::from_parts(parts, 0);
    let preview = viewer.display(&cache, [320., 200.], 1.);
    let loading = preview.intrinsic_size().is_none();
    let [w, _] = preview.wait().unwrap();
    assert!(viewer.poll() || !loading);
    assert!(!viewer.poll());
    let original = viewer.export(&cache);
    assert!(original.wait().unwrap()[0] > w);
    assert_eq!(preview.intrinsic_size(), original.intrinsic_size());
    assert!(original.pixels().to_png().is_ok());
    viewer.step(true);
    let icon = viewer.display(&cache, [320., 200.], 1.);
    let loading = icon.intrinsic_size().is_none();
    icon.wait().unwrap();
    assert!(viewer.poll() || !loading);
    assert!(!viewer.poll());
    assert_ne!(icon.intrinsic_size(), preview.intrinsic_size());
    viewer.step(false);
    assert_eq!(viewer.export(&cache).wait(), original.wait());
}

#[test]
fn audio_uses_local_audio_unless_explicitly_unsupported() {
    let file = Attachment::from(PathBuf::from("录音.WAV"));
    for model in [json!({"inputModalities":["audio","text"]}), json!({})] {
        assert_eq!(
            file.input(&model),
            json!({"type":"localAudio","path":"录音.WAV"})
        );
    }
    assert_eq!(
        file.input(&json!({"inputModalities":["text","image"]})),
        json!({"type":"mention","name":"录音.WAV","path":"录音.WAV"})
    );
}

#[test]
fn only_explicitly_missing_modalities_warn() {
    let image = Attachment::screenshot(vec![0].into());
    let audio = Attachment::Audio("recording.mp3".into());
    for file in [&image, &audio] {
        assert!(file.warning(&json!({})).is_none());
        assert!(file.warning(&json!({"inputModalities":["text"]})).is_some());
        assert!(
            file.warning(&json!({"inputModalities":["image","audio"]}))
                .is_none()
        );
    }
}

#[test]
fn mermaid_fullscreen_renders_vector_canvas_without_svg_rasterization() {
    let mut rt = crate::app().headless_runtime((1080., 760.), rune::Env::new(true, 1.));
    let source = "flowchart TD\n  A[创建或恢复会话] --> B{modelProvider 是 magpie?}\n  B -->|是| C[读取 base_url]";
    let style = rune_kit::MarkdownStyle::from_kit(rune_theme_opencode::kit(true));
    let drawing = rune_kit::mermaid::drawing(source, &style, 760.).expect("valid mermaid");
    let svg = Rc::new(drawing.to_svg());
    rt.update(|s, _| {
        s.viewer = Some(Viewer::mermaid(Mermaid {
            source: source.into(),
            style: Rc::new(style),
            width: 760.,
            svg,
        }));
    });
    rt.frame(0.05);
    assert!(rt.find("lightbox").is_some());
    assert!(rt.find("image-canvas").is_some());
    assert!(rt.find("mermaid-fullscreen").is_some());
    rt.click("close-image");
    rt.frame(0.05);
    assert!(rt.state.viewer.is_none());
}
