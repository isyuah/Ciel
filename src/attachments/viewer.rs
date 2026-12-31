use super::*;

mod canvas;
mod controls;
mod editing;
mod feedback;
#[cfg(test)]
mod tests;
use editing::Editor;
use markup::{Drawing, Edit, Point, Region};

impl State {
    pub(crate) fn open_image(&mut self, index: usize) {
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
        if viewer.pending.is_some() {
            return;
        }
        if viewer.editor.changed
            || !viewer.editor.prompt.text.is_empty()
            || viewer.editor.caption.is_some()
        {
            viewer.message = Some("请先引用或发送当前图片，按 Esc 可放弃更改".into());
            return;
        }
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
                Attachment::Image(_) | Attachment::Clipboard { .. } | Attachment::Annotated(_)
            ) {
                self.open_image(next);
                break;
            }
        }
    }
}

#[derive(Clone)]
pub struct Mermaid {
    pub source: Rc<str>,
    pub style: Rc<rune_kit::MarkdownStyle>,
    pub width: f32,
    svg: Rc<std::cell::OnceCell<Rc<String>>>,
}

impl Mermaid {
    pub fn new(source: Rc<str>, style: Rc<rune_kit::MarkdownStyle>, width: f32) -> Self {
        Self {
            source,
            style,
            width,
            svg: Rc::new(std::cell::OnceCell::new()),
        }
    }

    pub fn svg(&self) -> Rc<String> {
        self.svg
            .get_or_init(|| {
                let text = rune_kit::mermaid::drawing(&self.source, &self.style, self.width)
                    .map(|drawing| drawing.to_svg())
                    .unwrap_or_default();
                Rc::new(text)
            })
            .clone()
    }
}

enum Pictures {
    Gallery(Rc<Vec<UserPart>>),
    Rendered(ImageLoad),
    Mermaid(Mermaid),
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
    editor: Editor,
    pending: Option<feedback::Pending>,
    message: Option<String>,
}

impl Viewer {
    pub fn image(name: String, image: Image) -> Self {
        Self::open(name, Pictures::Rendered(ImageLoad::new(image)), 0)
    }
    pub fn mermaid(diagram: Mermaid) -> Self {
        Self::open("Mermaid".into(), Pictures::Mermaid(diagram), 0)
    }
    pub fn new(file: &Attachment, draft_index: Option<usize>) -> Self {
        let part = match file {
            Attachment::Annotated(image) => UserPart::ImageData(image.original.clone()),
            _ => file.image_part(),
        };
        let mut viewer = Self::open(file.name(), Pictures::Gallery(Rc::new(vec![part])), 0);
        if let Attachment::Annotated(image) = file {
            viewer.editor.drawing = image.drawing.clone();
        }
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
            editor: Editor::default(),
            pending: None,
            message: None,
        }
    }
    pub(super) fn step(&mut self, forward: bool) {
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
            Pictures::Mermaid(_) => false,
        }
    }
    pub(super) fn display(&self, cache: &ImageCache, viewport: [f32; 2], scale: f32) -> Image {
        let parts = match &self.pictures {
            Pictures::Rendered(load) => return load.handle.clone(),
            Pictures::Gallery(parts) => parts,
            Pictures::Mermaid(_) => unreachable!("mermaid viewer renders vector canvas"),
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
    pub(super) fn export(&self, cache: &ImageCache) -> Image {
        match &self.pictures {
            Pictures::Gallery(parts) => crate::media::export(&parts[self.index], cache),
            Pictures::Rendered(load) => load.handle.clone(),
            Pictures::Mermaid(_) => unreachable!("mermaid viewer exports via SVG/PNG actions"),
        }
    }
}

pub fn viewer(v: &Viewer, cache: &ImageCache, window: (f32, f32), scale: f32) -> El {
    let editable = !matches!(v.pictures, Pictures::Mermaid(_));
    let extra = if editable { controls::HEIGHT + 10. } else { 0. };
    let size = [
        (window.0 - 40.).max(1.),
        (window.1 - TITLEBAR_HEIGHT - 82. - extra).max(1.),
    ];
    let (picture, mermaid_svg) = canvas::picture(v, cache, size, scale);
    let zoom = v.zoom.scale();
    let count = match &v.pictures {
        Pictures::Gallery(parts) => parts.len(),
        Pictures::Rendered(_) | Pictures::Mermaid(_) => 1,
    };
    let multiple = v.draft_index.is_some() || count > 1;
    let mut bar = row()
        .key("picture-heading")
        .w_full()
        .h(32.)
        .center_y()
        .gap(8.)
        .child(
            label(&v.name, 14., 550.)
                .truncate()
                .shrink()
                .min_w(0.)
                .grow(1.),
        )
        .children(v.message.as_ref().map(|message| {
            label(message, 13., 520.)
                .key("picture-message")
                .color(Tone::Warning.ink())
                .truncate()
                .max_w(410.)
                .help(message.clone())
        }))
        .children((count > 1).then(|| {
            label(format!("{} / {count}", v.index + 1), 13., 500.)
                .key("picture-count")
                .color(crate::ui::muted())
        }))
        .children(multiple.then(|| {
            icon_button(&ic::CHEVRON_LEFT, "上一张")
                .key("picture-previous")
                .on_press(|s: &mut State| s.next_image(false))
        }))
        .children(multiple.then(|| {
            icon_button(&ic::CHEVRON_RIGHT, "下一张")
                .key("picture-next")
                .on_press(|s: &mut State| s.next_image(true))
        }))
        .child(
            icon_button(&ic::MINUS, "缩小")
                .key("picture-zoom-out")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.viewer.as_mut().unwrap().zoom.zoom_by(0.8, tx)
                }),
        )
        .child(
            ghost(&format!("{:.0}%", 100. * zoom))
                .key("picture-fit")
                .help("适应窗口")
                .on_press(|s: &mut State, tx: &mut Tx| s.viewer.as_mut().unwrap().zoom.fit(tx)),
        )
        .child(
            icon_button(&ic::PLUS, "放大")
                .key("picture-zoom-in")
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.viewer.as_mut().unwrap().zoom.zoom_by(1.25, tx)
                }),
        );
    if let Some(svg) = mermaid_svg {
        bar = bar
            .child(ghost("SVG").on_press(move |_: &mut State, tx: &mut Tx| {
                crate::media::save("Mermaid", "svg", svg.as_bytes().to_vec(), tx)
            }))
            .child(ghost("PNG").on_press(|_: &mut State, tx: &mut Tx| {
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
    let ready = match &v.pictures {
        Pictures::Rendered(image) => image.handle.is_ready(),
        Pictures::Gallery(_) => v
            .raster
            .borrow()
            .as_ref()
            .is_some_and(|r| r.requested.handle.is_ready() || r.previous.is_some()),
        Pictures::Mermaid(_) => false,
    };
    let background = code_surface();
    let background = if is_solid() {
        background
    } else {
        background.fill(Color::srgba(0x101010f5))
    };
    appear(
        background
            .radius(0.)
            .key("lightbox")
            .pin(Some(0.), Some(TITLEBAR_HEIGHT), Some(0.), Some(0.))
            .padding(20.)
            .hit()
            .items_center()
            .gap(10.)
            .child(bar)
            .child(picture)
            .children(editable.then(|| controls::feedback_bar(v, ready))),
    )
}
