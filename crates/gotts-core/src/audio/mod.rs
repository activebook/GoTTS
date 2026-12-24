//! Audio assembly and inspection (`docs/05-algorithms.md` §4, §5).
//!
//! Rules:
//! - We never re-encode. PCM gets a hand-written 44-byte WAV header; MP3 frames are
//!   concatenated as they arrive (`docs/01-product-ux.md` ADR-013).
//! - No ffmpeg, no encoder crate — `symphonia` is decode-only, used for duration and peaks.

pub mod assemble;
pub mod peaks;
pub mod wav;

pub use assemble::{Assembled, Assembler};
pub use peaks::{AudioInfo, PEAK_BARS, PeakAccumulator, analyze_file};
pub use wav::{WAV_HEADER_LEN, WavInfo, parse_wav_header, pcm16_duration_ms, wav_header};

/// What a provider streams per chunk. The first chunk's encoding wins for the whole job
/// (`docs/05-algorithms.md` §4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkEncoding {
    /// Signed 16-bit little-endian PCM — the assembler wraps it in a WAV header.
    Pcm16 { sample_rate: u32, channels: u16 },
    /// MP3 frames — concatenated byte-for-byte.
    Mp3,
}

impl ChunkEncoding {
    /// File extension for a clip of this encoding.
    pub const fn ext(self) -> &'static str {
        match self {
            Self::Pcm16 { .. } => "wav",
            Self::Mp3 => "mp3",
        }
    }

    /// MIME type used for the `asset:` URL.
    pub const fn mime(self) -> &'static str {
        match self {
            Self::Pcm16 { .. } => "audio/wav",
            Self::Mp3 => "audio/mpeg",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_drives_extension_and_mime() {
        let pcm = ChunkEncoding::Pcm16 {
            sample_rate: 24_000,
            channels: 1,
        };
        assert_eq!(pcm.ext(), "wav");
        assert_eq!(pcm.mime(), "audio/wav");
        assert_eq!(ChunkEncoding::Mp3.ext(), "mp3");
        assert_eq!(ChunkEncoding::Mp3.mime(), "audio/mpeg");
    }
}
