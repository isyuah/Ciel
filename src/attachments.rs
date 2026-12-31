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
    Annotated(Arc<Annotated>),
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
            Self::Image(_) | Self::Clipboard { .. } | Self::Annotated(_)
                if !modes.iter().any(|v| v == "image") =>
            {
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
            Self::Annotated(image) => image.name.clone(),
        }
    }
    pub(crate) fn image_part(&self) -> UserPart {
        match self {
            Self::Image(path) => UserPart::Image(path.clone()),
            Self::Clipboard { bytes, .. } => UserPart::ImageData(bytes.clone()),
            Self::Annotated(image) => UserPart::ImageData(image.output.clone()),
            _ => unreachable!("viewer requires an image"),
        }
    }
    pub fn preview(&self, cache: &ImageCache, size: f32) -> Option<Image> {
        match self {
            Self::Image(p) => Some(cache.file_scaled(p, size, 1.)),
            Self::Clipboard { bytes, .. } => Some(cache.load_scaled(bytes.clone(), size, 1.)),
            Self::Annotated(image) => Some(cache.load_scaled(image.output.clone(), size, 1.)),
            _ => None,
        }
    }
    pub fn outgoing(&self) -> impl Iterator<Item = Self> {
        let original = match self {
            Self::Annotated(image) => image.extra_image(),
            _ => None,
        };
        std::iter::once(self.clone()).chain(original)
    }
    pub fn input(&self, model: &Value) -> Value {
        match self {
            Self::Audio(path) if self.warning(model).is_some() => {
                Self::File(path.clone()).input(model)
            }
            Self::File(path) => json!({"type":"mention","name":self.name(),"path":path}),
            Self::Audio(path) => json!({"type":"localAudio","path":path}),
            Self::Image(path) => json!({"type":"localImage","path":path}),
            Self::Clipboard { bytes, .. } => image_input(bytes),
            Self::Annotated(image) => image_input(&image.output),
        }
    }
}

fn image_input(bytes: &[u8]) -> Value {
    json!({"type":"image","url":format!("data:image/png;base64,{}",STANDARD.encode(bytes))})
}

mod input;
mod markup;
mod strip;
#[cfg(test)]
mod tests;
mod viewer;

pub use markup::Annotated;
pub use strip::strip;
pub use viewer::{Mermaid, Viewer, viewer};
