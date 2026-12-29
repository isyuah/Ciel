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
    Clipboard(Arc<[u8]>),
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
    pub fn name(&self) -> String {
        match self {
            Self::File(p) | Self::Audio(p) | Self::Image(p) => p
                .file_name()
                .unwrap_or(p.as_os_str())
                .to_string_lossy()
                .into_owned(),
            Self::Clipboard(_) => "剪贴板图片.png".into(),
        }
    }
    pub fn preview(&self, cache: &ImageCache, size: f32) -> Option<Image> {
        match self {
            Self::Image(p) => Some(cache.file_scaled(p, size, 1.)),
            Self::Clipboard(bytes) => Some(cache.load_scaled(bytes.clone(), size, 1.)),
            _ => None,
        }
    }
    pub fn input(&self, model: &Value) -> Value {
        match self {
            Self::Audio(path)
                if model["inputModalities"]
                    .as_array()
                    .is_some_and(|modes| !modes.iter().any(|m| m == "audio")) =>
            {
                Self::File(path.clone()).input(model)
            }
            Self::File(path) => json!({"type":"mention","name":self.name(),"path":path}),
            Self::Audio(path) => json!({"type":"localAudio","path":path}),
            Self::Image(path) => json!({"type":"localImage","path":path}),
            Self::Clipboard(bytes) => {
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
            files.push(Attachment::Clipboard(image.png().into()));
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
                tx.focus("prompt", false);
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
            if matches!(files[next], Attachment::Image(_) | Attachment::Clipboard(_)) {
                self.open_image(next);
                break;
            }
        }
    }
}

pub struct Viewer {
    draft_index: Option<usize>,
    name: String,
    zoom: f32,
    image: Image,
}

impl Viewer {
    pub fn new(file: &Attachment, draft_index: Option<usize>, cache: &ImageCache) -> Self {
        Self {
            draft_index,
            name: file.name(),
            zoom: 1.,
            image: file.preview(cache, 4096.).unwrap(),
        }
    }
}

pub fn viewer(v: &Viewer) -> El {
    let zoom = v.zoom;
    let mut picture = el()
        .w_full()
        .h_full()
        .pixels_fit(v.image.pixels(), SurfaceFit::Fit);
    if let Some(error) = v.image.error() {
        picture = label(error.to_string(), 14., 500.);
    } else if let Some([w, h]) = v.image.size()
        && zoom != 1.
    {
        picture = picture.size(w as f32 * zoom, h as f32 * zoom);
    }
    let bar = row()
        .center_y()
        .gap(8.)
        .child(label(&v.name, 14., 550.).truncate().max_w(360.))
        .children(v.draft_index.map(|_| {
            icon_button(&ic::CHEVRON_LEFT, "上一张").on_press(|s: &mut State| s.next_image(false))
        }))
        .children(v.draft_index.map(|_| {
            icon_button(&ic::CHEVRON_RIGHT, "下一张").on_press(|s: &mut State| s.next_image(true))
        }))
        .child(
            icon_button(&ic::MINUS, "缩小").on_press(move |s: &mut State| {
                s.viewer.as_mut().unwrap().zoom = (zoom / 1.25).max(0.1)
            }),
        )
        .child(
            button(if zoom == 1. {
                "适应窗口".into()
            } else {
                format!("{:.0}%", 100. * zoom)
            })
            .on_press(|s: &mut State| s.viewer.as_mut().unwrap().zoom = 1.),
        )
        .child(
            icon_button(&ic::PLUS, "放大").on_press(move |s: &mut State| {
                s.viewer.as_mut().unwrap().zoom = (zoom * 1.25).min(6.)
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
            .child(
                col()
                    .grow(1.)
                    .shrink()
                    .min_h(0.)
                    .w_full()
                    .scroll_xy()
                    .child(picture),
            )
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
    for (index, file) in s.current().draft.files.iter().enumerate() {
        let name = file.name();
        let mut tile = el()
            .size(104., 72.)
            .radius(12.)
            .clip_rounded(12.)
            .fill(Color::WHITE.alpha(0.09))
            .help(name.clone());
        if let Some(image) = file.preview(s.cache.as_ref().unwrap(), 180.) {
            tile = tile.child(
                el().key(format!("preview-{index}"))
                    .w_full()
                    .h_full()
                    .pixels_fit(image.pixels(), SurfaceFit::Fill)
                    .on_press(move |s: &mut State| s.open_image(index)),
            );
        } else {
            let symbol = if matches!(file, Attachment::Audio(_)) {
                &ic::OUTLINE_WAVE_AUDIO
            } else {
                &ic::FILE_DOCUMENT
            };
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
        let remove = icon_button(&ic::CLOSE_SMALL, "移除附件")
            .key(format!("remove-attachment-{index}"))
            .size(22., 22.)
            .radius(11.)
            .pin(None, Some(4.), Some(4.), None)
            .fill(Color::BLACK.alpha(0.68))
            .on_press(move |s: &mut State| {
                s.chats[s.active].draft.files.remove(index);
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
