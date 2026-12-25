//! Duration + waveform peaks (`docs/05-algorithms.md` §5).
//!
//! Two paths, one output shape:
//! - **WAV** — header parse, then a streaming pass over the PCM (bounded memory, no decode).
//! - **anything else (MP3)** — `symphonia` decode, twice: once to count frames, once to
//!   bucket them. Counting first keeps memory bounded *and* makes the buckets exact.
//!
//! Peaks are always [`PEAK_BARS`] values in `0..=100`, normalized to the loudest bucket, so
//! the same clip always renders the same waveform.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::default::{get_codecs, get_probe};

use crate::audio::wav::{WavInfo, pcm16_duration_ms, read_wav_info};
use crate::error::AppError;

/// Number of waveform bars stored per clip.
pub const PEAK_BARS: usize = 96;

/// What [`analyze_file`] reports about a finished clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u16,
    /// `None` only when the container gave us no usable frame count.
    pub duration_ms: Option<u64>,
    /// True when duration came from a container estimate rather than decoded frames.
    pub duration_estimated: bool,
    /// `None` when no peaks could be computed.
    pub peaks: Option<Vec<u8>>,
}

/// Streaming RMS bucketer.
///
/// Bucket `b` covers frames `[b*N/B, (b+1)*N/B)` for a known total `N`; buckets that end up
/// with no frames stay at 0 (a clip shorter than 96 frames).
pub struct PeakAccumulator {
    bounds: Vec<usize>,
    sums: Vec<f64>,
    counts: Vec<u64>,
    frame: usize,
    bucket: usize,
}

impl PeakAccumulator {
    pub fn new(total_frames: usize) -> Self {
        let bounds = (0..PEAK_BARS)
            .map(|b| ((b + 1) * total_frames) / PEAK_BARS)
            .collect();
        Self {
            bounds,
            sums: vec![0.0; PEAK_BARS],
            counts: vec![0; PEAK_BARS],
            frame: 0,
            bucket: 0,
        }
    }

    /// Feed one mono sample in `-1.0..=1.0`.
    pub fn push(&mut self, mono: f32) {
        while self.bucket + 1 < PEAK_BARS && self.frame >= self.bounds[self.bucket] {
            self.bucket += 1;
        }
        if self.frame < self.bounds[self.bucket] {
            let sample = f64::from(mono);
            self.sums[self.bucket] += sample * sample;
            self.counts[self.bucket] += 1;
        }
        self.frame += 1;
    }

    /// Normalize to the loudest bucket and round to `0..=100`.
    pub fn finish(self) -> Vec<u8> {
        let rms: Vec<f64> = (0..PEAK_BARS)
            .map(|b| {
                if self.counts[b] == 0 {
                    0.0
                } else {
                    (self.sums[b] / self.counts[b] as f64).sqrt()
                }
            })
            .collect();
        let max = rms.iter().copied().fold(0.0_f64, f64::max);
        if max <= 0.0 {
            return vec![0u8; PEAK_BARS];
        }
        rms.iter()
            .map(|r| {
                let scaled = (100.0 * r / max).round();
                scaled.clamp(0.0, 100.0) as u8
            })
            .collect()
    }
}

/// Peaks for PCM already in memory (16-bit little-endian, `channels` interleaved).
pub fn peaks_from_pcm16(pcm: &[u8], channels: u16) -> Vec<u8> {
    let channels = usize::from(channels.max(1));
    let frame_bytes = channels * 2;
    let frames = pcm.len() / frame_bytes;
    let mut acc = PeakAccumulator::new(frames);

    for frame in pcm.chunks_exact(frame_bytes) {
        let mut sum = 0f32;
        for c in 0..channels {
            let o = c * 2;
            sum += f32::from(i16::from_le_bytes([frame[o], frame[o + 1]])) / 32_768.0;
        }
        acc.push(sum / channels as f32);
    }
    acc.finish()
}

/// Inspect a finished clip: duration, format and [`PEAK_BARS`] peaks.
///
/// Blocking — call it from `spawn_blocking`.
pub fn analyze_file(path: &Path) -> Result<AudioInfo, AppError> {
    let mut file = File::open(path)?;
    if let Some(info) = read_wav_info(&mut file) {
        return analyze_wav(file, info);
    }
    drop(file);
    analyze_decoded(path)
}

fn analyze_wav(mut file: File, info: WavInfo) -> Result<AudioInfo, AppError> {
    file.seek(SeekFrom::Start(info.data_offset))?;

    let channels = usize::from(info.channels);
    let frame_bytes = channels * 2;
    let total_frames = usize::try_from(info.data_len / frame_bytes as u64).unwrap_or(usize::MAX);
    let mut acc = PeakAccumulator::new(total_frames);

    let mut buf = vec![0u8; 64 * 1024];
    let mut carry: Vec<u8> = Vec::new();
    let mut remaining = info.data_len;

    while remaining > 0 {
        let want = usize::try_from(remaining.min(buf.len() as u64)).unwrap_or(buf.len());
        let read = file.read(&mut buf[..want])?;
        if read == 0 {
            break;
        }
        remaining -= read as u64;
        carry.extend_from_slice(&buf[..read]);

        let frames = carry.len() / frame_bytes;
        for frame in carry.chunks_exact(frame_bytes) {
            let mut sum = 0f32;
            for c in 0..channels {
                let o = c * 2;
                sum += f32::from(i16::from_le_bytes([frame[o], frame[o + 1]])) / 32_768.0;
            }
            acc.push(sum / channels as f32);
        }
        carry.drain(..frames * frame_bytes);
    }

    Ok(AudioInfo {
        sample_rate: info.sample_rate,
        channels: info.channels,
        duration_ms: Some(pcm16_duration_ms(
            info.data_len,
            info.sample_rate,
            info.channels,
        )),
        duration_estimated: false,
        peaks: Some(acc.finish()),
    })
}

struct DecodedStats {
    sample_rate: u32,
    channels: u16,
    frames: u64,
}

/// Decode every audio packet of `path`, handing interleaved `f32` samples to `on_audio`.
fn decode_with<F>(path: &Path, mut on_audio: F) -> Result<DecodedStats, AppError>
where
    F: FnMut(&[f32], usize),
{
    let file = File::open(path)?;
    let stream = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let mut format = get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|err| AppError::local(format!("audio probe failed: {err}")))?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| AppError::local("no audio track in this file"))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| AppError::local("no audio codec parameters"))?;

    let mut stats = DecodedStats {
        sample_rate: params.sample_rate.unwrap_or(0),
        channels: u16::try_from(params.channels.as_ref().map_or(0, |c| c.count())).unwrap_or(0),
        frames: 0,
    };

    let mut decoder = get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|err| AppError::local(format!("no decoder for this audio: {err}")))?;

    let mut interleaved: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(err) => {
                tracing::warn!(path = %path.display(), %err, "stopping decode after a read error");
                break;
            }
        };
        if packet.track_id != track_id {
            continue;
        }

        let Ok(buffer) = decoder.decode(&packet) else {
            tracing::warn!(path = %path.display(), "stopping decode after a bad packet");
            break;
        };

        let spec = buffer.spec();
        stats.sample_rate = spec.rate();
        stats.channels = u16::try_from(spec.channels().count()).unwrap_or(0);

        interleaved.clear();
        buffer.copy_to_vec_interleaved::<f32>(&mut interleaved);

        let channels = usize::from(stats.channels).max(1);
        stats.frames += (interleaved.len() / channels) as u64;
        on_audio(&interleaved, channels);
    }

    Ok(stats)
}

fn analyze_decoded(path: &Path) -> Result<AudioInfo, AppError> {
    // Pass 1: frame count (no sample storage). Pass 2: bucket with exact boundaries.
    let stats = decode_with(path, |_, _| {})?;

    let mut acc = PeakAccumulator::new(usize::try_from(stats.frames).unwrap_or(usize::MAX));
    decode_with(path, |samples, channels| {
        for frame in samples.chunks(channels.max(1)) {
            let mono = frame.iter().sum::<f32>() / frame.len().max(1) as f32;
            acc.push(mono);
        }
    })?;

    let duration_ms = if stats.sample_rate > 0 {
        Some(stats.frames.saturating_mul(1000) / u64::from(stats.sample_rate))
    } else {
        None
    };

    Ok(AudioInfo {
        sample_rate: stats.sample_rate,
        channels: stats.channels,
        duration_ms,
        duration_estimated: false,
        peaks: Some(acc.finish()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Assembler, ChunkEncoding};

    /// A sine whose period is a whole number of frames. When `period_frames` equals the
    /// bucket size, every bucket covers exactly one period and the RMS is identical — which
    /// is what makes the peak assertions exact instead of approximate.
    fn tone(frames: usize, amplitude: f32, period_frames: usize) -> Vec<u8> {
        (0..frames)
            .flat_map(|i| {
                let phase =
                    std::f32::consts::TAU * (i % period_frames) as f32 / period_frames as f32;
                let pcm = ((phase.sin() * amplitude) * 32_767.0) as i16;
                pcm.to_le_bytes()
            })
            .collect()
    }

    #[test]
    fn peaks_are_always_96_values_in_range() {
        let peaks = peaks_from_pcm16(&tone(24_000, 0.9, 250), 1);
        assert_eq!(peaks.len(), PEAK_BARS);
        assert!(peaks.iter().all(|p| *p <= 100));
        assert_eq!(*peaks.iter().max().unwrap(), 100);
    }

    #[test]
    fn a_steady_tone_is_flat() {
        let peaks = peaks_from_pcm16(&tone(9_600, 0.5, 100), 1);
        assert!(peaks.iter().all(|p| *p == 100), "{peaks:?}");
    }

    #[test]
    fn a_loud_half_then_silence_shows_up() {
        let mut pcm = tone(4_800, 0.9, 100);
        pcm.extend(tone(4_800, 0.0, 100));
        let peaks = peaks_from_pcm16(&pcm, 1);

        assert_eq!(peaks.len(), PEAK_BARS);
        assert!(peaks[..48].iter().all(|p| *p == 100), "{peaks:?}");
        assert!(peaks[48..].iter().all(|p| *p == 0), "{peaks:?}");
    }

    #[test]
    fn empty_audio_is_all_zero() {
        assert_eq!(peaks_from_pcm16(&[], 1), vec![0u8; PEAK_BARS]);
        assert_eq!(peaks_from_pcm16(&[0u8; 64], 2), vec![0u8; PEAK_BARS]);
    }

    #[test]
    fn clips_shorter_than_the_bar_count_do_not_panic() {
        let peaks = peaks_from_pcm16(&tone(10, 1.0, 10), 1);
        assert_eq!(peaks.len(), PEAK_BARS);
        assert!(peaks.iter().all(|p| *p <= 100));
    }

    #[test]
    fn stereo_is_mixed_to_mono() {
        let mut pcm = Vec::new();
        for i in 0..2_400i32 {
            let left = (i % 1000) as i16;
            pcm.extend_from_slice(&left.to_le_bytes());
            pcm.extend_from_slice(&left.to_le_bytes());
        }
        let peaks = peaks_from_pcm16(&pcm, 2);
        assert_eq!(peaks.len(), PEAK_BARS);
        assert_eq!(*peaks.iter().max().unwrap(), 100);
    }

    #[test]
    fn analyzes_a_written_wav_clip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.wav");

        let mut asm = Assembler::create(
            &path,
            ChunkEncoding::Pcm16 {
                sample_rate: 24_000,
                channels: 1,
            },
        )
        .unwrap();
        asm.push(&tone(12_000, 0.8, 250)).unwrap();
        asm.push(&tone(12_000, 0.0, 250)).unwrap();
        asm.finalize().unwrap();

        let info = analyze_file(&path).unwrap();
        assert_eq!(info.sample_rate, 24_000);
        assert_eq!(info.channels, 1);
        assert_eq!(info.duration_ms, Some(1000));
        assert!(!info.duration_estimated);
        let peaks = info.peaks.unwrap();
        assert_eq!(peaks.len(), PEAK_BARS);
        assert!(peaks[..48].iter().all(|p| *p == 100));
        assert!(peaks[48..].iter().all(|p| *p == 0));
    }

    #[test]
    fn a_non_audio_file_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("not-audio.mp3");
        std::fs::write(&path, b"this is definitely not an mp3 stream").unwrap();

        let err = analyze_file(&path).unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Io);
    }

    #[test]
    fn a_missing_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(analyze_file(&dir.path().join("nope.wav")).is_err());
    }
}
