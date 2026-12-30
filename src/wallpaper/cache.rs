//! Hardware-accelerated 1080p MP4 transcode cache for >1080p video wallpapers on Windows.
//!
//! Uses WinRT `Windows.Media.Transcoding.MediaTranscoder` (100% safe Rust, zero external tools)
//! to downscale >1080p wallpapers on the GPU (NVENC/QSV/VCE), stripping audio while preserving
//! aspect ratio and frame rate. Cached files live in `%LOCALAPPDATA%\Ciel\wallpaper-cache\` under
//! a content-fingerprinted key with a bounded LRU disk cap.

use super::Appearance;
use rune::Waker;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows::{
    Media::{
        MediaProperties::{MediaEncodingProfile, VideoEncodingQuality},
        Transcoding::MediaTranscoder,
    },
    Storage::StorageFile,
    core::HSTRING,
};

const PROFILE_VERSION: &str = "v1-1080p-h264-noaudio";
const MAX_LONG_SIDE: u32 = 1920;
const MAX_SHORT_SIDE: u32 = 1080;
const MAX_CACHE_FILES: usize = 6;
const MAX_CACHE_BYTES: u64 = 512 * 1024 * 1024;
const BITRATE_HIGH_FPS: u32 = 18_000_000;
const BITRATE_STD_FPS: u32 = 12_000_000;

/// Returns aspect-ratio-preserving even 1080p bounds if the source exceeds 1080p; `None` if the
/// source already fits within 1920×1080 (landscape) or 1080×1920 (portrait).
pub(super) fn target_size(src_w: u32, src_h: u32) -> Option<(u32, u32)> {
    if src_w < 4 || src_h < 4 {
        return None;
    }
    if src_w.max(src_h) <= MAX_LONG_SIDE && src_w.min(src_h) <= MAX_SHORT_SIDE {
        return None;
    }
    let (cap_w, cap_h) = if src_w >= src_h {
        (MAX_LONG_SIDE, MAX_SHORT_SIDE)
    } else {
        (MAX_SHORT_SIDE, MAX_LONG_SIDE)
    };
    let scale = (f64::from(cap_w) / f64::from(src_w)).min(f64::from(cap_h) / f64::from(src_h));
    if scale >= 0.99 {
        return None;
    }
    let even = |v: f64, max: u32| ((v.round() as u32) & !1).clamp(2, (max & !1).max(2));
    let out_w = even(f64::from(src_w) * scale, src_w);
    let out_h = even(f64::from(src_h) * scale, src_h);
    (out_w < src_w || out_h < src_h).then_some((out_w, out_h))
}

/// Strips Windows extended-length UNC prefix (`\\?\`) which WinRT `StorageFile` APIs reject.
fn winrt_path(path: &Path) -> HSTRING {
    let raw = path.to_string_lossy();
    let stripped = raw
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| raw.strip_prefix(r"\\?\").map(str::to_owned))
        .unwrap_or_else(|| raw.into_owned());
    HSTRING::from(stripped)
}

pub(super) fn cache_dir() -> io::Result<PathBuf> {
    Ok(Appearance::file()?.with_file_name("wallpaper-cache"))
}

fn cache_key(source: &Path) -> io::Result<String> {
    let meta = fs::metadata(source)?;
    let len = meta.len();
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0u128, |d| d.as_nanos());
    let canonical = fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());
    let mut hasher = Sha256::new();
    hasher.update(PROFILE_VERSION.as_bytes());
    hasher.update([0]);
    hasher.update(canonical.to_string_lossy().as_bytes());
    hasher.update([0]);
    hasher.update(len.to_le_bytes());
    hasher.update(modified.to_le_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for byte in &digest[..16] {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

pub(super) fn cache_path_in(dir: &Path, source: &Path) -> io::Result<PathBuf> {
    Ok(dir.join(format!("{}.mp4", cache_key(source)?)))
}

/// Fast synchronous check for an existing cached 1080p file matching `source`.
pub(super) fn lookup(source: &Path) -> Option<PathBuf> {
    let dir = cache_dir().ok()?;
    let target = cache_path_in(&dir, source).ok()?;
    let meta = fs::metadata(&target).ok()?;
    (meta.is_file() && meta.len() > 0).then_some(target)
}

/// Enforces `MAX_CACHE_FILES` and `MAX_CACHE_BYTES` in `dir`, keeping `keep` and removing oldest
/// cached `.mp4` files as well as stale `.tmp.mp4` artifacts.
pub(super) fn prune_dir(dir: &Path, keep: &Path, max_files: usize, max_bytes: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    let mut cached: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        if name.ends_with(".tmp.mp4") {
            if now
                .duration_since(modified)
                .unwrap_or_default()
                > Duration::from_secs(3600)
            {
                let _ = fs::remove_file(&path);
            }
            continue;
        }
        if !name.ends_with(".mp4") {
            continue;
        }
        cached.push((path, meta.len(), modified));
    }
    // Sort pinned target first, then newest first so we keep recent files and evict from the tail.
    cached.sort_by(|a, b| {
        let a_pin = a.0 == keep;
        let b_pin = b.0 == keep;
        b_pin.cmp(&a_pin).then_with(|| b.2.cmp(&a.2))
    });
    let mut kept_files = 0usize;
    let mut kept_bytes = 0u64;
    for (path, len, _) in cached {
        let pinned = path == keep;
        if pinned || (kept_files < max_files && kept_bytes.saturating_add(len) <= max_bytes) {
            kept_files += 1;
            kept_bytes = kept_bytes.saturating_add(len);
        } else {
            let _ = fs::remove_file(path);
        }
    }
}

fn transcode_to_file(
    source: &Path,
    dir: &Path,
    target: &Path,
    out_w: u32,
    out_h: u32,
    fps: Option<f64>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("wallpaper");
    let tmp_name = format!("{stem}.{}.tmp.mp4", std::process::id());
    let tmp_path = dir.join(&tmp_name);
    fs::File::create(&tmp_path).map_err(|e| e.to_string())?;

    let run = (|| -> windows::core::Result<()> {
        let src_file = StorageFile::GetFileFromPathAsync(&winrt_path(source))?.join()?;
        let dst_file = StorageFile::GetFileFromPathAsync(&winrt_path(&tmp_path))?.join()?;

        let profile = MediaEncodingProfile::CreateMp4(VideoEncodingQuality::HD1080p)?;
        profile.SetAudio(None)?;
        let video = profile.Video()?;
        video.SetWidth(out_w)?;
        video.SetHeight(out_h)?;
        let rate = fps.filter(|f| f.is_finite() && *f >= 10.0 && *f <= 120.0);
        if let Some(fps) = rate {
            let clamped = fps.min(60.0);
            let frame_rate = video.FrameRate()?;
            frame_rate.SetNumerator((clamped * 1000.0).round() as u32)?;
            frame_rate.SetDenominator(1000)?;
        }
        let bitrate = if rate.is_some_and(|f| f > 35.0) {
            BITRATE_HIGH_FPS
        } else {
            BITRATE_STD_FPS
        };
        video.SetBitrate(bitrate)?;

        let transcoder = MediaTranscoder::new()?;
        transcoder.SetHardwareAccelerationEnabled(true)?;
        let prepared = transcoder
            .PrepareFileTranscodeAsync(&src_file, &dst_file, &profile)?
            .join()?;
        if !prepared.CanTranscode()? {
            let reason = prepared.FailureReason()?;
            return Err(windows::core::Error::new(
                windows::core::HRESULT(-1),
                format!("transcode unsupported: {reason:?}"),
            ));
        }
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        prepared.TranscodeAsync()?.join()?;
        Ok(())
    })();

    if let Err(err) = run {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.to_string());
    }
    if cancel.load(Ordering::Relaxed) {
        let _ = fs::remove_file(&tmp_path);
        return Err("cancelled".into());
    }
    let meta = fs::metadata(&tmp_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        e.to_string()
    })?;
    if meta.len() == 0 {
        let _ = fs::remove_file(&tmp_path);
        return Err("empty transcode output".into());
    }
    if target.exists() {
        let _ = fs::remove_file(target);
    }
    fs::rename(&tmp_path, target).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        e.to_string()
    })?;
    prune_dir(dir, target, MAX_CACHE_FILES, MAX_CACHE_BYTES);
    Ok(())
}

pub(super) enum Outcome {
    Ready { source: PathBuf, cached: PathBuf },
    NotNeeded,
    Failed(PathBuf),
}

struct Job {
    source: PathBuf,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Outcome>,
}

#[derive(Default)]
pub(super) struct VideoCache {
    job: Option<Job>,
    failed: HashSet<PathBuf>,
}

impl VideoCache {
    pub fn active(&self) -> bool {
        self.job.is_some()
    }

    pub fn cancel(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn request(&mut self, source: &Path, wake: &Waker) {
        if cfg!(test) || rune::is_headless() {
            return;
        }
        if self.failed.contains(source) {
            return;
        }
        if self.job.as_ref().is_some_and(|j| j.source == source) {
            return;
        }
        self.cancel();
        let Ok(dir) = cache_dir() else { return };
        let Ok(target) = cache_path_in(&dir, source) else {
            return;
        };
        let src = source.to_path_buf();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = cancel.clone();
        let wake = wake.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new()
            .name("ciel-wallpaper-cache".into())
            .spawn(move || {
                let outcome = work(&src, &dir, &target, &cancel_worker);
                if tx.send(outcome).is_ok() {
                    wake();
                }
            });
        if spawned.is_ok() {
            self.job = Some(Job {
                source: source.to_path_buf(),
                cancel,
                rx,
            });
        }
    }

    pub fn poll(&mut self) -> Option<Outcome> {
        let outcome = match self.job.as_ref()?.rx.try_recv() {
            Ok(outcome) => outcome,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                let source = self.job.take().unwrap().source;
                Outcome::Failed(source)
            }
        };
        self.job = None;
        if let Outcome::Failed(ref path) = outcome {
            self.failed.insert(path.clone());
        }
        Some(outcome)
    }
}

fn work(source: &Path, dir: &Path, target: &Path, cancel: &AtomicBool) -> Outcome {
    if target.is_file() && fs::metadata(target).is_ok_and(|m| m.len() > 0) {
        return Outcome::Ready {
            source: source.to_path_buf(),
            cached: target.to_path_buf(),
        };
    }
    let Ok(info) = rune::probe_media(source.to_path_buf()) else {
        return Outcome::Failed(source.to_path_buf());
    };
    let Some((src_w, src_h)) = info.natural_size else {
        return Outcome::NotNeeded;
    };
    let Some((out_w, out_h)) = target_size(src_w, src_h) else {
        return Outcome::NotNeeded;
    };
    let fps = info
        .frame_duration
        .filter(|d| d.is_finite() && *d > 1e-4)
        .map(|d| 1.0 / d);
    match transcode_to_file(source, dir, target, out_w, out_h, fps, cancel) {
        Ok(()) => Outcome::Ready {
            source: source.to_path_buf(),
            cached: target.to_path_buf(),
        },
        Err(err) => {
            if !cancel.load(Ordering::Relaxed) {
                eprintln!("ciel: wallpaper 1080p hardware cache failed: {err}");
            }
            Outcome::Failed(source.to_path_buf())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_size_downscales_only_above_1080p_preserving_aspect_and_even_alignment() {
        assert_eq!(target_size(1920, 1080), None);
        assert_eq!(target_size(1080, 1920), None);
        assert_eq!(target_size(1280, 720), None);
        assert_eq!(target_size(3840, 2160), Some((1920, 1080)));
        assert_eq!(target_size(2160, 3840), Some((1080, 1920)));
        assert_eq!(target_size(3840, 2158), Some((1920, 1078)));
        assert_eq!(target_size(3440, 1440), Some((1920, 804)));
    }

    #[test]
    fn cache_key_is_deterministic_and_sensitive_to_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("clip.mp4");
        fs::write(&file, b"first-version").unwrap();
        let k1 = cache_path_in(dir.path(), &file).unwrap();
        let k2 = cache_path_in(dir.path(), &file).unwrap();
        assert_eq!(k1, k2);
        fs::write(&file, b"second-version-longer").unwrap();
        let k3 = cache_path_in(dir.path(), &file).unwrap();
        assert_ne!(k1, k3);
    }

    #[test]
    fn prune_dir_enforces_file_and_byte_caps_while_preserving_active_target() {
        let dir = tempfile::tempdir().unwrap();
        let keep = dir.path().join("keep.mp4");
        fs::write(&keep, vec![1u8; 64]).unwrap();
        let mut others = Vec::new();
        for i in 0..4 {
            let p = dir.path().join(format!("old-{i}.mp4"));
            fs::write(&p, vec![2u8; 64]).unwrap();
            others.push(p);
        }
        prune_dir(dir.path(), &keep, 2, 128);
        assert!(keep.exists());
        let remaining = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .count();
        assert!(remaining <= 2);
    }
}
