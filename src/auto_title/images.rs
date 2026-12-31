use crate::{attachments::Attachment, media::image_settled};
use base64::{Engine, engine::general_purpose::STANDARD};
use rune::{Image, ImageCache, ImageLimits, Latest, Tx, Waker};

const MAX_SIDE: f32 = 768.;
const MAX_IMAGES: usize = 2;
const LOAD_TIMEOUT: f64 = 15.;

pub(super) enum Images {
    Loading {
        items: Vec<Image>,
        deadline: Option<f64>,
    },
    Encoding(Latest<Vec<String>>),
    Ready(Vec<String>),
}

impl Images {
    pub(super) fn load(cache: &ImageCache, files: &[Attachment]) -> Self {
        // Retain CPU pixels for encoding even when chat previews are GPU-only.
        let limits = ImageLimits::new()
            .with_first_frame_only(true)
            .with_mips(false);
        let items: Vec<_> = files
            .iter()
            .filter_map(|file| match file {
                Attachment::Image(path) => {
                    Some(cache.file_scaled_with_limits(path, MAX_SIDE, 1., limits))
                }
                Attachment::Clipboard { bytes, .. } => {
                    Some(cache.load_scaled_with_limits(bytes.clone(), MAX_SIDE, 1., limits))
                }
                Attachment::Annotated(image) => {
                    Some(cache.load_scaled_with_limits(image.output.clone(), MAX_SIDE, 1., limits))
                }
                Attachment::File(_) | Attachment::Audio(_) => None,
            })
            .take(MAX_IMAGES)
            .collect();
        if items.is_empty() {
            return Self::Ready(Vec::new());
        }
        Self::Loading {
            items,
            deadline: None,
        }
    }

    pub(super) fn poll(&mut self, wake: Option<&Waker>, now: f64, tx: &mut Tx) {
        match self {
            Self::Loading { items, deadline } => {
                let deadline = *deadline.get_or_insert(now + LOAD_TIMEOUT);
                if now < deadline && !items.iter().all(image_settled) {
                    tx.wake_at(deadline);
                    return;
                }
                let pixels: Vec<_> = items
                    .iter()
                    .filter(|image| image.is_ready())
                    .map(|image| image.pixels().clone())
                    .collect();
                if pixels.len() < items.len() {
                    tracing::warn!(
                        loaded = pixels.len(),
                        total = items.len(),
                        timeout = now >= deadline,
                        "自动标题图片加载不完整"
                    );
                }
                if pixels.is_empty() {
                    *self = Self::Ready(Vec::new());
                    return;
                }
                let encoder = Latest::new(wake.unwrap().clone());
                encoder.request(pixels, |pixels| {
                    pixels
                        .into_iter()
                        .filter_map(|p| {
                            p.to_png()
                                .inspect_err(|err| {
                                    tracing::warn!(error = %err, "自动标题图片编码失败");
                                })
                                .ok()
                        })
                        .map(|png| {
                            let mut url = String::from("data:image/png;base64,");
                            STANDARD.encode_string(png, &mut url);
                            url
                        })
                        .collect()
                });
                *self = Self::Encoding(encoder);
            }
            Self::Encoding(encoder) if !encoder.is_pending() => {
                *self = Self::Ready(encoder.take().unwrap_or_default());
            }
            _ => (),
        }
    }

    pub(super) fn ready(&self) -> bool {
        matches!(self, Self::Ready(_))
    }

    pub(super) fn is_empty(&self) -> bool {
        matches!(self, Self::Ready(urls) if urls.is_empty())
    }

    pub(super) fn take(&mut self) -> Vec<String> {
        let Self::Ready(urls) = self else {
            unreachable!()
        };
        std::mem::take(urls)
    }
}
