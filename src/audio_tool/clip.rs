use anyhow::{Context, Result, ensure};
use hound::{SampleFormat, WavSpec, WavWriter};
use rune::{AudioClip, AudioTrim};
use rune_audio::{AudioSource, StreamDecoder};
use serde::Deserialize;
use std::{
    fs::File,
    io::{self, Cursor, Read, Seek, SeekFrom},
    ops::Range,
    path::{Path, PathBuf},
};

pub(super) const DEFAULT_SECONDS: f64 = 30.;
pub(super) const MAX_SECONDS: f64 = 60.;
const MAX_COMPRESSED_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub path: PathBuf,
    #[serde(default)]
    start_seconds: f64,
    duration_seconds: Option<f64>,
}

impl Request {
    fn frames(&self, rate: u32, total: Option<u64>) -> Result<Range<u64>> {
        let start = (self.start_seconds * f64::from(rate)).round() as u64;
        let length =
            (self.duration_seconds.unwrap_or(DEFAULT_SECONDS) * f64::from(rate)).round() as u64;
        let end = start.checked_add(length).context("Invalid clip range")?;
        let end = total.map_or(end, |frames| frames.min(end));
        ensure!(start < end, "No samples in the requested interval");
        Ok(start..end)
    }
}

struct Source {
    file: File,
    len: u64,
}
impl AudioSource for Source {
    type Error = io::Error;

    fn read_at(&mut self, offset: u64, dst: &mut [u8]) -> io::Result<usize> {
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read(dst)
    }

    fn len(&self) -> Option<u64> {
        Some(self.len)
    }
}

pub(super) fn read(path: &Path, request: &Request) -> Result<Vec<u8>> {
    ensure!(
        request.start_seconds >= 0.,
        "start_seconds must be non-negative"
    );
    let duration = request.duration_seconds.unwrap_or(DEFAULT_SECONDS);
    ensure!(
        duration > 0. && duration <= MAX_SECONDS,
        "duration_seconds must be positive and at most {MAX_SECONDS}"
    );
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .context("Missing audio file extension")?
        .to_ascii_lowercase();
    let file = File::open(path).context("Cannot open audio file")?;
    let len = file.metadata()?.len();
    let mut output = Vec::new();
    match extension.as_str() {
        "wav" | "wave" | "aiff" | "aif" | "aifc" | "flac" => {
            let mut decoder = StreamDecoder::open(Source { file, len })?;
            let info = decoder.info();
            let range = request.frames(info.sample_rate, info.total_frames)?;
            if decoder.can_seek() {
                decoder.seek(range.start)?;
            }
            let mut wav = Wave::new(&mut output, info.sample_rate, info.channels, &range)?;
            let mut chunk = Vec::new();
            while decoder.position() < range.end {
                let position = decoder.position();
                let frames = decoder.next_chunk(&mut chunk)?;
                if frames == 0 {
                    break;
                }
                let from = range.start.saturating_sub(position);
                if from < frames as u64 {
                    let to = (range.end - position).min(frames as u64);
                    wav.push(&chunk, from..to)?;
                }
            }
            wav.finish()?;
        }
        "mp3" | "m4a" | "aac" | "ogg" | "oga" | "opus" | "weba" | "webm" => {
            // Rune's compressed AudioClip decoder has its own decoded PCM limit.
            ensure!(
                len <= MAX_COMPRESSED_BYTES,
                "Compressed file exceeds 64 MiB. Extract a shorter clip first."
            );
            let mut bytes = Vec::with_capacity(len as usize);
            file.take(MAX_COMPRESSED_BYTES + 1)
                .read_to_end(&mut bytes)?;
            ensure!(
                bytes.len() as u64 <= MAX_COMPRESSED_BYTES,
                "Compressed file exceeds 64 MiB"
            );
            let clip = AudioClip::decode_with_hint(bytes, Some(&extension), AudioTrim::Auto)
                .context("Cannot decode audio. Try a shorter WAV clip.")?;
            let range = request.frames(clip.sample_rate(), Some(clip.total_frames()))?;
            let mut wav = Wave::new(&mut output, clip.sample_rate(), clip.channels(), &range)?;
            wav.push(clip.samples(), range)?;
            wav.finish()?;
        }
        _ => anyhow::bail!("Unsupported audio file extension"),
    }
    Ok(output)
}

struct Wave<'a> {
    channels: usize,
    writer: WavWriter<Cursor<&'a mut Vec<u8>>>,
}

impl<'a> Wave<'a> {
    fn new(output: &'a mut Vec<u8>, rate: u32, channels: u16, range: &Range<u64>) -> Result<Self> {
        let spec = WavSpec {
            channels: if channels > 2 { 1 } else { channels },
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let bytes = (range.end - range.start) * u64::from(spec.channels) * 2 + 44;
        ensure!(
            bytes <= 50 * 1024 * 1024,
            "Clip exceeds the 50 MiB Codex audio limit. Request a shorter duration."
        );
        output.reserve(bytes as usize);
        Ok(Self {
            channels: usize::from(channels),
            writer: WavWriter::new(Cursor::new(output), spec)?,
        })
    }

    fn push(&mut self, samples: &[f32], range: Range<u64>) -> Result<()> {
        let samples =
            &samples[range.start as usize * self.channels..range.end as usize * self.channels];
        let mut write = |value: f32| self.writer.write_sample((value * 32768.).round() as i16);
        if self.channels <= 2 {
            for &sample in samples {
                write(sample)?;
            }
        } else {
            for frame in samples.chunks_exact(self.channels) {
                write(frame.iter().sum::<f32>() / self.channels as f32)?;
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<()> {
        ensure!(
            self.writer.duration() > 0,
            "No samples in the requested interval"
        );
        self.writer.finalize()?;
        Ok(())
    }
}
