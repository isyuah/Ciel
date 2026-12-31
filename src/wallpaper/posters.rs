//! The Windows shell can supply a small poster without opening a full-size
//! software decoder per recent video. Only one request may be outstanding.
use rune::{ImageCache, Pixels, Waker};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
};
use windows::{
    Storage::{
        FileProperties::{ThumbnailMode, ThumbnailType},
        StorageFile,
        Streams::{Buffer, DataReader, InputStreamOptions},
    },
    core::HSTRING,
};

const SIDE: u32 = 204;

#[derive(Default)]
pub(super) struct Posters {
    ready: HashMap<PathBuf, Pixels>,
    pending: Option<(PathBuf, mpsc::Receiver<Pixels>)>,
}

impl Posters {
    pub fn remove(&mut self, path: &Path) {
        self.ready.remove(path);
    }

    pub fn retain(&mut self, recent: &[PathBuf]) {
        self.ready.retain(|path, _| recent.contains(path));
    }

    pub fn clear_ready(&mut self) {
        self.ready.clear();
    }

    pub fn get(&mut self, path: &Path, wake: &Waker) -> Option<&Pixels> {
        if self.pending.is_none() && !self.ready.contains_key(path) {
            let (send, result) = mpsc::sync_channel(1);
            let file = path.to_owned();
            let wake = wake.clone();
            std::thread::spawn(move || {
                let pixels = poster(&file);
                if send.send(pixels).is_ok() {
                    wake();
                }
            });
            self.pending = Some((path.into(), result));
        }
        self.ready.get(path)
    }

    pub fn poll(&mut self, recent: &[PathBuf]) -> bool {
        let Some((path, rx)) = &self.pending else {
            return false;
        };
        match rx.try_recv() {
            Ok(pixels) => {
                if recent.contains(path) {
                    self.ready.insert(path.clone(), pixels);
                }
            }
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => panic!("poster worker disconnected"),
        }
        self.pending = None;
        true
    }
}

fn poster(path: &Path) -> Pixels {
    if let Ok(Some(bytes)) = shell_thumbnail(path) {
        let cache = ImageCache::new(std::sync::Arc::new(|| {}));
        let image = cache.load_scaled(bytes, SIDE as f32, 1.);
        if image.wait().is_ok() {
            return image.pixels().clone();
        }
    }
    // Missing thumbnail providers and files without shell previews still use
    // Rune's first keyframe. The worker waits so two decoders never overlap.
    let batch = rune::Thumbnails::request(path)
        .at(0.)
        .max_size(SIDE)
        .precision(rune::ThumbnailPrecision::NearestKeyframe)
        .start();
    batch.wait();
    batch.frame(0).unwrap().pixels().clone()
}

fn shell_thumbnail(path: &Path) -> windows::core::Result<Option<Vec<u8>>> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
    let image = file
        .GetThumbnailAsyncOverloadDefaultOptions(ThumbnailMode::VideosView, SIDE)?
        .join()?;
    let size = image.Size()?;
    if image.Type()? != ThumbnailType::Image || !(1..=1024 * 1024).contains(&size) {
        return Ok(None);
    }
    let size = size as u32;
    let buffer = Buffer::Create(size)?;
    let data = image
        .ReadAsync(&buffer, size, InputStreamOptions::None)?
        .join()?;
    if data.Length()? != size {
        return Ok(None);
    }
    let mut bytes = vec![0; size as usize];
    DataReader::FromBuffer(&data)?.ReadBytes(&mut bytes)?;
    Ok(Some(bytes))
}
