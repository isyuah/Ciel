use super::{Cancellation, Request, files};
use std::path::Path;
use windows::{
    Media::{
        MediaProperties::{MediaEncodingProfile, VideoEncodingQuality},
        Transcoding::MediaTranscoder,
    },
    Storage::StorageFile,
    core::HSTRING,
};

const MAX_LONG_SIDE: u32 = 1920;
const MAX_SHORT_SIDE: u32 = 1080;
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

pub(super) fn run(request: &Request) -> Result<bool, String> {
    let Request {
        source,
        target,
        cancel,
        ..
    } = request;
    if files::lookup(target) {
        return Ok(true);
    }
    let info = rune::probe_media(source.to_path_buf()).map_err(|e| e.to_string())?;
    let Some((out_w, out_h)) = info.natural_size.and_then(|(w, h)| target_size(w, h)) else {
        return Ok(false);
    };
    let fps = info
        .frame_duration
        .filter(|d| d.is_finite() && *d > 1e-4)
        .map(|d| 1.0 / d);
    let dir = target.parent().unwrap();
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = tempfile::Builder::new()
        .suffix(".tmp.mp4")
        .tempfile_in(dir)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    encode(source, &tmp, out_w, out_h, fps, cancel).map_err(|e| e.to_string())?;
    if cancel.cancelled()
        || files::cache_path_in(dir, source).map_err(|e| e.to_string())? != *target
    {
        return Ok(false);
    }
    files::publish(tmp, target).map_err(|e| e.to_string())?;
    Ok(true)
}

fn encode(
    source: &Path,
    tmp_path: &Path,
    out_w: u32,
    out_h: u32,
    fps: Option<f64>,
    cancel: &Cancellation,
) -> windows::core::Result<()> {
    let src_file = StorageFile::GetFileFromPathAsync(&winrt_path(source))?.join()?;
    let dst_file = StorageFile::GetFileFromPathAsync(&winrt_path(tmp_path))?.join()?;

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
    let preparing = transcoder.PrepareFileTranscodeAsync(&src_file, &dst_file, &profile)?;
    let running = preparing.clone();
    cancel.watch(move || running.Cancel());
    let prepared = preparing.join();
    cancel.finish();
    let prepared = prepared?;
    if !prepared.CanTranscode()? {
        let reason = prepared.FailureReason()?;
        return Err(windows::core::Error::new(
            windows::core::HRESULT(-1),
            format!("transcode unsupported: {reason:?}"),
        ));
    }
    if cancel.cancelled() {
        return Ok(());
    }
    let action = prepared.TranscodeAsync()?;
    let running = action.clone();
    cancel.watch(move || running.Cancel());
    let result = action.join();
    cancel.finish();
    result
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
}
