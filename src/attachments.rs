use crate::{State, ui::*, wallpaper::PICTURES};
use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{
    ClipboardContent, Color, El, FileDialogOptions, Image, ImageCache, SurfaceFit, Tx, col, el,
    icon, row,
};
use rune_theme_opencode::icons as ic;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};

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
        let files = &mut self.chats[self.active].draft.files;
        if !c.files().is_empty() {
            files.extend(c.files().iter().cloned().map(Attachment::from));
        } else if let Some(image) = c.image() {
            files.push(Attachment::screenshot(image.png().into()));
        } else {
            return false;
        }
        self.save_draft(self.active);
        tx.follow_edge();
        self.menu = None;
        true
    }
    pub fn attach(&mut self, tx: &mut Tx) {
        self.menu = None;
        let id = self.active;
        tx.open_files(
            FileDialogOptions::new(),
            move |s: &mut State, result, tx| {
                match result {
                    Ok(paths) => {
                        s.chats[id]
                            .draft
                            .files
                            .extend(paths.into_iter().flatten().map(Attachment::from));
                        s.save_draft(id);
                    }
                    Err(e) => s.error = Some(e.to_string()),
                }
                if s.active == id {
                    crate::composer::focus_prompt(s, tx);
                }
            },
        );
    }
    fn open_image(&mut self, index: usize) {
        self.viewer = Some(Viewer::new(
            &self.current().draft.files[index],
            Some(index),
            self.cache.as_ref().unwrap(),
        ));
    }
    pub fn next_image(&mut self, forward: bool) {
        if self
            .viewer
            .as_ref()
            .is_some_and(|viewer| viewer.gallery.is_some())
        {
            self.viewer.as_mut().unwrap().step(forward);
            return;
        }
        let files = &self.current().draft.files;
        let Some(index) = self.viewer.as_ref().unwrap().draft_index else {
            return;
        };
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

pub struct Viewer {
    draft_index: Option<usize>,
    name: String,
    zoom: rune_kit::ZoomPan,
    image: Image,
    gallery: Option<Vec<(String, Image)>>,
    index: usize,
}

impl Viewer {
    pub fn image(name: String, image: Image) -> Self {
        Self {
            draft_index: None,
            name,
            zoom: rune_kit::ZoomPan::new(),
            image,
            gallery: None,
            index: 0,
        }
    }
    pub fn new(file: &Attachment, draft_index: Option<usize>, cache: &ImageCache) -> Self {
        Self {
            draft_index,
            name: file.name(),
            zoom: rune_kit::ZoomPan::new(),
            image: file.preview(cache, 4096.).unwrap(),
            gallery: None,
            index: 0,
        }
    }

    pub fn from_parts(
        parts: &[crate::items::UserPart],
        index: usize,
        cache: &ImageCache,
    ) -> Option<Self> {
        let gallery = parts
            .iter()
            .filter_map(|part| {
                let (name, image) = match part {
                    crate::items::UserPart::Image(path) => (
                        path.file_name()
                            .unwrap_or(path.as_os_str())
                            .to_string_lossy()
                            .into_owned(),
                        cache.file_scaled(path, 4096., 1.),
                    ),
                    crate::items::UserPart::ImageData(bytes) => (
                        "内嵌图片".to_owned(),
                        cache.load_scaled(bytes.clone(), 4096., 1.),
                    ),
                    crate::items::UserPart::ImageUrl(url) => {
                        (url.clone(), cache.url(url, 4096., 1.))
                    }
                    _ => return None,
                };
                Some((name, image))
            })
            .collect::<Vec<_>>();
        if gallery.is_empty() {
            return None;
        }
        let index = index.min(gallery.len() - 1);
        let (name, image) = gallery[index].clone();
        Some(Self {
            draft_index: None,
            name,
            zoom: rune_kit::ZoomPan::new(),
            image,
            gallery: Some(gallery),
            index,
        })
    }

    fn step(&mut self, forward: bool) {
        let gallery = self.gallery.as_ref().unwrap();
        self.index = if forward {
            (self.index + 1) % gallery.len()
        } else {
            (self.index + gallery.len() - 1) % gallery.len()
        };
        (self.name, self.image) = gallery[self.index].clone();
        self.zoom = rune_kit::ZoomPan::new();
    }
}

pub fn viewer(v: &Viewer, window: (f32, f32)) -> El {
    let size = [
        (window.0 - 40.).max(1.),
        (window.1 - TITLEBAR_HEIGHT - 82.).max(1.),
    ];
    let picture = if let Some([w, h]) = v.image.size() {
        let content = el().hit().pixels_fit(v.image.pixels(), SurfaceFit::Fit);
        rune_kit::Canvas::new(
            |s: &mut State| &mut s.viewer.as_mut().unwrap().zoom,
            [w as f32, h as f32],
            content,
        )
        .key("image-canvas")
        .label(v.name.clone())
        .max_scale(16.)
        .build(&v.zoom, size)
        .on_background_press(|s: &mut State| s.viewer = None)
        .on_secondary_press(|s: &mut State, p, tx| {
            let v = s.viewer.as_ref().unwrap();
            crate::links::LinkMenu::image(s, v.name.clone(), v.image.clone(), p, tx);
        })
    } else {
        el().w_full().grow(1.).center().child(label(
            if v.image.error().is_some() {
                "图片无法读取"
            } else {
                "正在加载图片…"
            },
            14.,
            500.,
        ))
    };
    let zoom = v.zoom.scale();
    let multiple = v.draft_index.is_some() || v.gallery.as_ref().is_some_and(|g| g.len() > 1);
    let bar = row()
        .center_y()
        .gap(8.)
        .child(label(&v.name, 14., 550.).truncate().max_w(360.))
        .children(
            v.gallery
                .as_ref()
                .filter(|images| images.len() > 1)
                .map(|images| {
                    label(format!("{} / {}", v.index + 1, images.len()), 13., 500.)
                        .color(crate::ui::muted())
                }),
        )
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
        )
        .child(
            icon_button(&ic::CLOSE, "关闭预览")
                .key("close-image")
                .on_press(|s: &mut State| s.viewer = None),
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

pub fn strip(s: &State) -> El {
    let mut list = row()
        .w_full()
        .gap(6.)
        .h(80.)
        .scroll_x()
        .scroll_x_wheel(true);
    let model = s.config.model(s.model_name());
    for (index, file) in s.current().draft.files.iter().enumerate() {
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
        } else if let Some(image) = file.preview(s.cache.as_ref().unwrap(), 180.) {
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
                            let file = &s.current().draft.files[index];
                            let full = file.preview(s.cache.as_ref().unwrap(), 4096.).unwrap();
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
                s.chats[s.active].draft.files.remove(index);
                crate::composer::focus_prompt(s, tx);
                s.save_draft(s.active);
            });
        list = list.child(appear(
            tile.key(format!("attachment-{index}")).child(remove),
        ));
    }
    list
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
