use crate::{State, items::UserPart, media::ImageLoad, ui::*, wallpaper::PICTURES};
use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{
    ClipboardContent, Color, El, FileDialogOptions, Image, ImageCache, SurfaceFit, Tx, col, el,
    icon, row,
};
use rune_theme_opencode::icons as ic;
use serde_json::{Value, json};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

#[derive(Clone)]
pub enum Attachment {
    File(PathBuf),
    Audio(PathBuf),
    Image(PathBuf),
    Clipboard { name: String, bytes: Arc<[u8]> },
}
impl From<PathBuf> for Attachment {
    fn from(path: PathBuf) -> Self {
        match path
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            ext if PICTURES.contains(&ext)
                || matches!(ext, "gif" | "bmp" | "avif" | "svg" | "ico") =>
            {
                Self::Image(path)
            }
            "mp3" | "wav" | "m4a" | "ogg" | "flac" | "opus" | "aac" | "aiff" | "weba" => {
                Self::Audio(path)
            }
            _ => Self::File(path),
        }
    }
}
impl Attachment {
    pub fn screenshot(bytes: Arc<[u8]>) -> Self {
        Self::Clipboard {
            name: format!(
                "剪贴板图片-{}.png",
                chrono::Local::now().format("%Y%m%d-%H%M%S-%6f")
            ),
            bytes,
        }
    }
    fn warning(&self, model: &Value) -> Option<&'static str> {
        let modes = model["inputModalities"].as_array()?;
        match self {
            Self::Audio(_) if !modes.iter().any(|v| v == "audio") => {
                Some("当前模型不支持音频，将以文件路径发送")
            }
            Self::Image(_) | Self::Clipboard { .. } if !modes.iter().any(|v| v == "image") => {
                Some("当前模型不支持图片输入")
            }
            _ => None,
        }
    }
    pub fn name(&self) -> String {
        match self {
            Self::File(p) | Self::Audio(p) | Self::Image(p) => p
                .file_name()
                .unwrap_or(p.as_os_str())
                .to_string_lossy()
                .into_owned(),
            Self::Clipboard { name, .. } => name.clone(),
        }
    }
    fn image_part(&self) -> UserPart {
        match self {
            Self::Image(path) => UserPart::Image(path.clone()),
            Self::Clipboard { bytes, .. } => UserPart::ImageData(bytes.clone()),
            _ => unreachable!("viewer requires an image"),
        }
    }
    pub fn preview(&self, cache: &ImageCache, size: f32) -> Option<Image> {
        match self {
            Self::Image(p) => Some(cache.file_scaled(p, size, 1.)),
            Self::Clipboard { bytes, .. } => Some(cache.load_scaled(bytes.clone(), size, 1.)),
            _ => None,
        }
    }
    pub fn input(&self, model: &Value) -> Value {
        match self {
            Self::Audio(path) if self.warning(model).is_some() => {
                Self::File(path.clone()).input(model)
            }
            Self::File(path) => json!({"type":"mention","name":self.name(),"path":path}),
            Self::Audio(path) => json!({"type":"localAudio","path":path}),
            Self::Image(path) => json!({"type":"localImage","path":path}),
            Self::Clipboard { bytes, .. } => {
                json!({"type":"image","url":format!("data:image/png;base64,{}",STANDARD.encode(bytes))})
            }
        }
    }
}

impl State {
    pub fn paste(&mut self, c: &ClipboardContent, tx: &mut Tx) -> bool {
        let files = &mut self.sessions.current_mut().input.draft.files;
        if !c.files().is_empty() {
            files.extend(c.files().iter().cloned().map(Attachment::from));
        } else if let Some(image) = c.image() {
            files.push(Attachment::screenshot(image.png().into()));
        } else {
            return false;
        }
        self.save_draft(self.sessions.active);
        tx.follow_edge();
        self.menu = None;
        true
    }
    pub fn attach(&mut self, tx: &mut Tx) {
        self.menu = None;
        let id = self.sessions.active;
        tx.open_files(
            FileDialogOptions::new(),
            move |s: &mut State, result, tx| {
                match result {
                    Ok(paths) => {
                        s.sessions[id]
                            .input
                            .draft
                            .files
                            .extend(paths.into_iter().flatten().map(Attachment::from));
                        s.save_draft(id);
                    }
                    Err(e) => s.notices.report(e.to_string()),
                }
                if s.sessions.active == id {
                    crate::composer::focus_prompt(s, tx);
                }
            },
        );
    }
    fn open_image(&mut self, index: usize) {
        self.viewer = Some(Viewer::new(
            &self.current().input.draft.files[index],
            Some(index),
        ));
    }
    pub fn close_viewer(&mut self, tx: &mut Tx) {
        self.viewer = None;
        tx.request_cold_trim();
    }
    pub fn next_image(&mut self, forward: bool) {
        let viewer = self.viewer.as_mut().unwrap();
        let Some(index) = viewer.draft_index else {
            viewer.step(forward);
            return;
        };
        let files = &self.current().input.draft.files;
        for offset in 1..files.len() {
            let next = (index
                + if forward {
                    offset
                } else {
                    files.len() - offset
                })
                % files.len();
            if matches!(
                files[next],
                Attachment::Image(_) | Attachment::Clipboard { .. }
            ) {
                self.open_image(next);
                break;
            }
        }
    }
}

enum Pictures {
    Gallery(Rc<Vec<UserPart>>),
    Rendered(ImageLoad),
    Mermaid {
        source: String,
        style: rune_kit::MarkdownStyle,
        width: f32,
        svg: Rc<String>,
    },
}

// Retain the previous image only while the next zoom level is decoding.
struct Raster {
    target: [u32; 2],
    requested: ImageLoad,
    previous: Option<Image>,
}

pub struct Viewer {
    draft_index: Option<usize>,
    name: String,
    zoom: rune_kit::ZoomPan,
    pictures: Pictures,
    index: usize,
    raster: RefCell<Option<Raster>>,
}

impl Viewer {
    pub fn image(name: String, image: Image) -> Self {
        Self::open(name, Pictures::Rendered(ImageLoad::new(image)), 0)
    }
    pub fn mermaid(
        source: String,
        style: rune_kit::MarkdownStyle,
        width: f32,
        svg: Rc<String>,
    ) -> Self {
        Self::open(
            "Mermaid".into(),
            Pictures::Mermaid {
                source,
                style,
                width,
                svg,
            },
            0,
        )
    }
    pub fn new(file: &Attachment, draft_index: Option<usize>) -> Self {
        let part = file.image_part();
        let mut viewer = Self::open(file.name(), Pictures::Gallery(Rc::new(vec![part])), 0);
        viewer.draft_index = draft_index;
        viewer
    }
    pub fn from_parts(parts: Rc<Vec<UserPart>>, index: usize) -> Self {
        Self::open(
            crate::media::name(&parts[index]),
            Pictures::Gallery(parts),
            index,
        )
    }
    fn open(name: String, pictures: Pictures, index: usize) -> Self {
        Self {
            draft_index: None,
            name,
            zoom: rune_kit::ZoomPan::new(),
            pictures,
            index,
            raster: RefCell::default(),
        }
    }
    fn step(&mut self, forward: bool) {
        let Pictures::Gallery(parts) = &self.pictures else {
            return;
        };
        let count = parts.len();
        if count > 1 {
            let index = (self.index + if forward { 1 } else { count - 1 }) % count;
            *self = Self::from_parts(parts.clone(), index);
        }
    }
    pub fn poll(&mut self) -> bool {
        match &mut self.pictures {
            Pictures::Rendered(load) => load.poll(),
            Pictures::Gallery(_) => self
                .raster
                .get_mut()
                .as_mut()
                .is_some_and(|r| r.requested.poll()),
            Pictures::Mermaid { .. } => false,
        }
    }
    fn display(&self, cache: &ImageCache, viewport: [f32; 2], scale: f32) -> Image {
        let parts = match &self.pictures {
            Pictures::Rendered(load) => return load.handle.clone(),
            Pictures::Gallery(parts) => parts,
            Pictures::Mermaid { .. } => unreachable!("mermaid viewer renders vector canvas"),
        };
        let mut raster = self.raster.borrow_mut();
        let mut size = viewport;
        if !self.zoom.fitted()
            && let Some(current) = raster.as_ref()
            && let Some(original) = current
                .requested
                .handle
                .intrinsic_size()
                .or_else(|| current.previous.as_ref()?.intrinsic_size())
        {
            size = original.map(|side| side * self.zoom.scale());
        }
        let target =
            size.map(|side| ((side * scale / 128.).ceil() * 128.).clamp(128., 4096.) as u32);
        if raster.as_ref().is_none_or(|r| r.target != target) {
            let pixels = target.map(|v| v as f32);
            let limits = cache.default_limits().with_first_frame_only(false);
            let requested = match &parts[self.index] {
                UserPart::Image(path) => {
                    cache.file_resized_with_limits(path, pixels, 1., SurfaceFit::Fit, limits)
                }
                UserPart::ImageData(bytes) => cache.load_resized_with_limits(
                    bytes.clone(),
                    pixels,
                    1.,
                    SurfaceFit::Fit,
                    limits,
                ),
                UserPart::ImageUrl(url) => cache.url(url, pixels[0].max(pixels[1]), 1.),
                _ => unreachable!("viewer requires an image"),
            };
            let previous = raster.take().and_then(|r| {
                if r.requested.handle.is_ready() {
                    Some(r.requested.handle)
                } else {
                    r.previous
                }
            });
            *raster = Some(Raster {
                target,
                requested: ImageLoad::new(requested),
                previous,
            });
        }
        let current = raster.as_mut().unwrap();
        if crate::media::image_settled(&current.requested.handle) {
            current.previous = None;
        }
        current
            .previous
            .as_ref()
            .unwrap_or(&current.requested.handle)
            .clone()
    }
    fn export(&self, cache: &ImageCache) -> Image {
        match &self.pictures {
            Pictures::Gallery(parts) => crate::media::export(&parts[self.index], cache),
            Pictures::Rendered(load) => load.handle.clone(),
            Pictures::Mermaid { .. } => unreachable!("mermaid viewer exports via SVG/PNG actions"),
        }
    }
}

pub fn viewer(v: &Viewer, cache: &ImageCache, window: (f32, f32), scale: f32) -> El {
    let size = [
        (window.0 - 40.).max(1.),
        (window.1 - TITLEBAR_HEIGHT - 82.).max(1.),
    ];
    let (picture, mermaid_svg) = match &v.pictures {
        Pictures::Mermaid {
            source,
            style,
            width,
            svg,
        } => {
            let canvas = if let Some(drawing) = rune_kit::mermaid::drawing(source, style, *width) {
                let content = el()
                    .key("mermaid-fullscreen")
                    .hit()
                    .size(drawing.size[0], drawing.size[1])
                    .clip_rounded(12.)
                    .fill(drawing.surface)
                    .child(drawing.el);
                rune_kit::Canvas::new(
                    |s: &mut State| &mut s.viewer.as_mut().unwrap().zoom,
                    drawing.size,
                    content,
                )
                .key("image-canvas")
                .label(v.name.clone())
                .max_scale(16.)
                .build(&v.zoom, size)
                .on_background_press(State::close_viewer)
            } else {
                el().w_full()
                    .grow(1.)
                    .center()
                    .child(label("图表无法渲染", 14., 500.))
            };
            (canvas, Some(svg.clone()))
        }
        _ => {
            let image = v.display(cache, size, scale);
            let canvas = if let Some(original) = image.intrinsic_size() {
                let content = el().hit().pixels_fit(image.pixels(), SurfaceFit::Fit);
                rune_kit::Canvas::new(
                    |s: &mut State| &mut s.viewer.as_mut().unwrap().zoom,
                    original,
                    content,
                )
                .key("image-canvas")
                .label(v.name.clone())
                .max_scale(16.)
                .build(&v.zoom, size)
                .on_background_press(State::close_viewer)
                .on_secondary_press(|s: &mut State, p, tx| {
                    let v = s.viewer.as_ref().unwrap();
                    crate::links::LinkMenu::image(
                        s,
                        v.name.clone(),
                        v.export(s.cache.as_ref().unwrap()),
                        p,
                        tx,
                    );
                })
            } else {
                el().w_full().grow(1.).center().child(label(
                    if image.error().is_some() {
                        "图片无法读取"
                    } else {
                        "正在加载图片…"
                    },
                    14.,
                    500.,
                ))
            };
            (canvas, None)
        }
    };
    let zoom = v.zoom.scale();
    let count = match &v.pictures {
        Pictures::Gallery(parts) => parts.len(),
        Pictures::Rendered(_) | Pictures::Mermaid { .. } => 1,
    };
    let multiple = v.draft_index.is_some() || count > 1;
    let mut bar = row()
        .center_y()
        .gap(8.)
        .child(label(&v.name, 14., 550.).truncate().max_w(360.))
        .children((count > 1).then(|| {
            label(format!("{} / {count}", v.index + 1), 13., 500.).color(crate::ui::muted())
        }))
        .children(multiple.then(|| {
            icon_button(&ic::CHEVRON_LEFT, "上一张").on_press(|s: &mut State| s.next_image(false))
        }))
        .children(multiple.then(|| {
            icon_button(&ic::CHEVRON_RIGHT, "下一张").on_press(|s: &mut State| s.next_image(true))
        }))
        .child(
            icon_button(&ic::MINUS, "缩小").on_press(|s: &mut State, tx: &mut Tx| {
                s.viewer.as_mut().unwrap().zoom.zoom_by(0.8, tx)
            }),
        )
        .child(
            button(if zoom == 1. {
                "适应窗口".into()
            } else {
                format!("{:.0}%", 100. * zoom)
            })
            .on_press(|s: &mut State, tx: &mut Tx| s.viewer.as_mut().unwrap().zoom.fit(tx)),
        )
        .child(
            icon_button(&ic::PLUS, "放大").on_press(|s: &mut State, tx: &mut Tx| {
                s.viewer.as_mut().unwrap().zoom.zoom_by(1.25, tx)
            }),
        );
    if let Some(svg) = mermaid_svg {
        bar = bar
            .child(button("SVG").on_press(move |_: &mut State, tx: &mut Tx| {
                crate::media::save("Mermaid", "svg", svg.as_bytes().to_vec(), tx)
            }))
            .child(button("PNG").on_press(|_: &mut State, tx: &mut Tx| {
                tx.capture_subtree(
                    "mermaid-fullscreen",
                    |s: &mut State, result, tx| match result {
                        Ok(pixels) => crate::media::save_png(s, "Mermaid", &pixels, tx),
                        Err(e) => s.notices.report(e),
                    },
                )
            }));
    }
    let bar = bar.child(
        icon_button(&ic::CLOSE, "关闭预览")
            .key("close-image")
            .on_press(State::close_viewer),
    );
    appear(
        col()
            .key("lightbox")
            .pin(Some(0.), Some(TITLEBAR_HEIGHT), Some(0.), Some(0.))
            .padding(20.)
            .fill(Color::BLACK.alpha(0.91))
            .hit()
            .items_center()
            .gap(10.)
            .child(picture)
            .child(bar),
    )
}

pub fn strip(s: &State, scale: f32) -> El {
    let side = (104. * scale).ceil().clamp(128., 256.);
    let mut list = row()
        .w_full()
        .gap(6.)
        .h(80.)
        .scroll_x()
        .scroll_x_wheel(true);
    let model = s.config.model(s.model_name());
    for (index, file) in s.current().input.draft.files.iter().enumerate() {
        let name = file.name();
        let mut tile = el()
            .size(104., 72.)
            .radius(12.)
            .clip_rounded(12.)
            .fill(Color::WHITE.alpha(0.09))
            .help(name.clone());
        if let Attachment::Audio(path) = file {
            tile = crate::audio::card(
                s,
                &path.to_string_lossy(),
                &format!("draft-audio-{index}"),
                true,
            );
        } else if let Some(image) = file.preview(s.cache.as_ref().unwrap(), side) {
            if let Attachment::Image(path) = file
                && image.error().is_some()
            {
                tile = crate::media::broken(path, image).size(154., 72.);
            } else {
                tile = tile.child(
                    el().key(format!("preview-{index}"))
                        .w_full()
                        .h_full()
                        .pixels_fit(image.pixels(), SurfaceFit::Fill)
                        .on_secondary_press(move |s: &mut State, p, tx| {
                            let file = &s.current().input.draft.files[index];
                            let full =
                                crate::media::export(&file.image_part(), s.cache.as_ref().unwrap());
                            let address = match file {
                                Attachment::Image(path) => path.to_string_lossy().into_owned(),
                                _ => file.name(),
                            };
                            crate::links::LinkMenu::image(s, address, full, p, tx);
                        })
                        .on_press(move |s: &mut State| s.open_image(index)),
                );
            }
        } else {
            let symbol = &ic::FILE_DOCUMENT;
            tile = tile.child(
                col()
                    .w_full()
                    .h_full()
                    .px(8.)
                    .gap(6.)
                    .center()
                    .child(icon(symbol, 21.).color(accent()))
                    .child(label(name, 12., 510.).truncate().w_full()),
            );
        }
        if let Some(hint) = file.warning(model) {
            tile = tile.child(
                el().pin(Some(3.), Some(3.), None, None)
                    .center()
                    .size(20., 20.)
                    .radius(10.)
                    .fill(Color::srgba(0x513617ef))
                    .help(hint)
                    .label(hint)
                    .child(icon(&ic::WARNING, 14.).color(Color::srgba(0xffcb79ff))),
            );
        }
        let remove = icon_button(&ic::CLOSE_SMALL, "移除附件")
            .key(format!("remove-attachment-{index}"))
            .size(22., 22.)
            .radius(11.)
            .pin(None, Some(4.), Some(4.), None)
            .fill(Color::BLACK.alpha(0.68))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                s.sessions.current_mut().input.draft.files.remove(index);
                crate::composer::focus_prompt(s, tx);
                s.save_draft(s.sessions.active);
            });
        list = list.child(appear(
            tile.key(format!("attachment-{index}")).child(remove),
        ));
    }
    list
}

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
        UserPart::ImageData(include_bytes!("../assets/twilight.png").as_slice().into()),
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
        s.viewer = Some(Viewer::mermaid(source.into(), style.clone(), 760., svg));
    });
    rt.frame(0.05);
    assert!(rt.find("lightbox").is_some());
    assert!(rt.find("image-canvas").is_some());
    assert!(rt.find("mermaid-fullscreen").is_some());
    rt.click("close-image");
    rt.frame(0.05);
    assert!(rt.state.viewer.is_none());
}
