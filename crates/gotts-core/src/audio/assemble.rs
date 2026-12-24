//! Streaming clip assembly (`docs/05-algorithms.md` §4).
//!
//! One [`Assembler`] per job: create → `push` per chunk → `finalize`. It writes to the
//! caller's `.part` file; the engine renames it into `clips/` only after `finalize`
//! succeeds, so a crash can never leave a half-written clip in the library.

use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::audio::ChunkEncoding;
use crate::audio::wav::{WAV_HEADER_LEN, pcm16_duration_ms, wav_header};
use crate::error::AppError;

/// What a finished `.part` file contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Assembled {
    /// Size of the finished file in bytes.
    pub bytes: u64,
    /// `"wav"` or `"mp3"`.
    pub ext: &'static str,
    /// Known without decoding for PCM; `None` for MP3 (the engine probes it).
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    /// Known without decoding for PCM; `None` for MP3.
    pub duration_ms: Option<u64>,
}

#[derive(Debug)]
enum Inner {
    Pcm16 {
        sample_rate: u32,
        channels: u16,
        file: File,
        data_len: u64,
    },
    Mp3 {
        file: File,
        data_len: u64,
        chunks: usize,
    },
}

/// Append-only writer for one clip.
#[derive(Debug)]
pub struct Assembler {
    path: PathBuf,
    inner: Inner,
}

impl Assembler {
    /// Create (or truncate) `path` and prepare it for `encoding`.
    ///
    /// PCM writes a placeholder header that [`Assembler::finalize`] patches with the real
    /// length — the data length is only known when the last chunk arrives.
    pub fn create(path: impl AsRef<Path>, encoding: ChunkEncoding) -> Result<Self, AppError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&path)?;

        let inner = match encoding {
            ChunkEncoding::Pcm16 {
                sample_rate,
                channels,
            } => {
                if sample_rate == 0 || channels == 0 {
                    return Err(AppError::empty_audio().with_detail(format!(
                        "invalid pcm format {sample_rate} Hz / {channels} ch"
                    )));
                }
                file.write_all(&[0u8; WAV_HEADER_LEN])?;
                Inner::Pcm16 {
                    sample_rate,
                    channels,
                    file,
                    data_len: 0,
                }
            }
            ChunkEncoding::Mp3 => Inner::Mp3 {
                file,
                data_len: 0,
                chunks: 0,
            },
        };

        Ok(Self { path, inner })
    }

    /// Append one chunk's bytes.
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), AppError> {
        match &mut self.inner {
            Inner::Pcm16 { file, data_len, .. } => {
                file.write_all(bytes)?;
                *data_len += bytes.len() as u64;
            }
            Inner::Mp3 {
                file,
                data_len,
                chunks,
            } => {
                // Edge never sends ID3, but a future provider might; a second ID3 tag in the
                // middle of a stream would be decoded as silence by some players.
                let payload = if *chunks > 0 { skip_id3(bytes) } else { bytes };
                file.write_all(payload)?;
                *data_len += payload.len() as u64;
                *chunks += 1;
            }
        }
        Ok(())
    }

    /// Audio bytes written so far (the WAV header placeholder is not counted).
    ///
    /// Pass this value back to [`Assembler::rewind_to`] to discard a failed attempt.
    pub fn data_len(&self) -> u64 {
        match &self.inner {
            Inner::Pcm16 { data_len, .. } | Inner::Mp3 { data_len, .. } => *data_len,
        }
    }

    /// Discard everything written after `mark` bytes.
    ///
    /// The engine retries a chunk on its own (`docs/05-algorithms.md` §9); without this the
    /// bytes a failed attempt already streamed would be duplicated in the clip.
    pub fn rewind_to(&mut self, mark: u64) -> Result<(), AppError> {
        let mark = mark.min(self.data_len());
        match &mut self.inner {
            Inner::Pcm16 { file, data_len, .. } => {
                file.set_len(WAV_HEADER_LEN as u64 + mark)?;
                file.seek(SeekFrom::End(0))?;
                *data_len = mark;
            }
            Inner::Mp3 {
                file,
                data_len,
                chunks,
            } => {
                file.set_len(mark)?;
                file.seek(SeekFrom::End(0))?;
                *data_len = mark;
                if mark == 0 {
                    // Nothing is left, so the next push is the first chunk again.
                    *chunks = 0;
                }
            }
        }
        Ok(())
    }

    /// Flush, patch the WAV header and report what was written.
    pub fn finalize(self) -> Result<Assembled, AppError> {
        let Self { path, inner } = self;
        match inner {
            Inner::Pcm16 {
                sample_rate,
                channels,
                mut file,
                data_len,
            } => {
                if data_len == 0 {
                    return Err(AppError::empty_audio().with_detail(format!("{}", path.display())));
                }
                let len32 = u32::try_from(data_len).map_err(|_| {
                    AppError::io(format!("{} is larger than 4 GiB", path.display()))
                })?;
                file.seek(SeekFrom::Start(0))?;
                file.write_all(&wav_header(sample_rate, channels, len32))?;
                file.sync_all()?;
                Ok(Assembled {
                    bytes: data_len + WAV_HEADER_LEN as u64,
                    ext: "wav",
                    sample_rate: Some(sample_rate),
                    channels: Some(channels),
                    duration_ms: Some(pcm16_duration_ms(data_len, sample_rate, channels)),
                })
            }
            Inner::Mp3 { file, data_len, .. } => {
                if data_len == 0 {
                    return Err(AppError::empty_audio().with_detail(format!("{}", path.display())));
                }
                file.sync_all()?;
                Ok(Assembled {
                    bytes: data_len,
                    ext: "mp3",
                    sample_rate: None,
                    channels: None,
                    duration_ms: None,
                })
            }
        }
    }

    /// Path this assembler writes to (for error messages and cleanup).
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Drop a leading ID3v2 tag; returns the remaining bytes.
fn skip_id3(bytes: &[u8]) -> &[u8] {
    if bytes.len() < 10 || &bytes[0..3] != b"ID3" {
        return bytes;
    }
    // Synchsafe integer: 7 usable bits per byte.
    let size = (usize::from(bytes[6] & 0x7F) << 21)
        | (usize::from(bytes[7] & 0x7F) << 14)
        | (usize::from(bytes[8] & 0x7F) << 7)
        | usize::from(bytes[9] & 0x7F);
    let end = 10 + size;
    if end >= bytes.len() {
        &[]
    } else {
        &bytes[end..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(frames: usize) -> Vec<u8> {
        (0..frames)
            .flat_map(|i| {
                let sample = i16::try_from((i % 1000) as i32 - 500).unwrap();
                sample.to_le_bytes()
            })
            .collect()
    }

    #[test]
    fn pcm_becomes_a_playable_wav() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.part");
        let encoding = ChunkEncoding::Pcm16 {
            sample_rate: 24_000,
            channels: 1,
        };

        let mut asm = Assembler::create(&path, encoding).unwrap();
        asm.push(&pcm(12_000)).unwrap(); // 0.5 s
        asm.push(&pcm(12_000)).unwrap();
        let assembled = asm.finalize().unwrap();

        assert_eq!(assembled.ext, "wav");
        assert_eq!(assembled.duration_ms, Some(1000));
        assert_eq!(assembled.bytes, 48_000 + WAV_HEADER_LEN as u64);

        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(
            u32::from_le_bytes(bytes[40..44].try_into().unwrap()),
            48_000,
            "data length must be patched in"
        );
        assert_eq!(bytes.len(), assembled.bytes as usize);
    }

    #[test]
    fn mp3_chunks_are_concatenated_verbatim() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.part");

        let mut asm = Assembler::create(&path, ChunkEncoding::Mp3).unwrap();
        asm.push(b"\xFF\xFB\x90\x00first").unwrap();
        asm.push(b"\xFF\xFB\x90\x00second").unwrap();
        let assembled = asm.finalize().unwrap();

        assert_eq!(assembled.ext, "mp3");
        assert_eq!(
            assembled.duration_ms, None,
            "MP3 duration needs a decode pass"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"\xFF\xFB\x90\x00first\xFF\xFB\x90\x00second".to_vec()
        );
    }

    #[test]
    fn a_second_id3_tag_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.part");

        // ID3v2 header with a 4-byte tag body, then real audio.
        let tagged = [
            b'I', b'D', b'3', 0x04, 0x00, 0x00, 0, 0, 0, 4, b't', b'e', b's', b't', 0xFF, 0xFB,
        ];

        let mut asm = Assembler::create(&path, ChunkEncoding::Mp3).unwrap();
        asm.push(b"\xFF\xFBfirst").unwrap();
        asm.push(&tagged).unwrap();
        asm.finalize().unwrap();

        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"\xFF\xFBfirst\xFF\xFB".to_vec()
        );
    }

    #[test]
    fn empty_output_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.part");
        let asm = Assembler::create(
            &path,
            ChunkEncoding::Pcm16 {
                sample_rate: 24_000,
                channels: 1,
            },
        )
        .unwrap();
        let err = asm.finalize().unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Upstream);
    }

    #[test]
    fn invalid_pcm_format_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let err = Assembler::create(
            dir.path().join("clip.part"),
            ChunkEncoding::Pcm16 {
                sample_rate: 0,
                channels: 1,
            },
        )
        .unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Upstream);
    }

    #[test]
    fn rewind_discards_a_failed_attempt_of_a_pcm_chunk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.part");
        let encoding = ChunkEncoding::Pcm16 {
            sample_rate: 24_000,
            channels: 1,
        };

        let mut asm = Assembler::create(&path, encoding).unwrap();
        asm.push(&pcm(100)).unwrap();
        let mark = asm.data_len();
        assert_eq!(mark, 200);

        // A chunk that fails half-way through…
        asm.push(&pcm(1_000)).unwrap();
        assert_eq!(asm.data_len(), 2_200);
        // …is retried from the mark.
        asm.rewind_to(mark).unwrap();
        assert_eq!(asm.data_len(), mark);
        asm.push(&pcm(50)).unwrap();

        let assembled = asm.finalize().unwrap();
        assert_eq!(assembled.bytes, 300 + WAV_HEADER_LEN as u64);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), assembled.bytes as usize);
        assert_eq!(
            u32::from_le_bytes(bytes[40..44].try_into().unwrap()),
            300,
            "the header must describe what survived the rewind"
        );
    }

    #[test]
    fn rewind_to_zero_restarts_an_mp3_stream() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.part");

        let mut asm = Assembler::create(&path, ChunkEncoding::Mp3).unwrap();
        asm.push(b"partial").unwrap();
        asm.rewind_to(0).unwrap();
        assert_eq!(asm.data_len(), 0);

        // `chunks` was reset, so this push is treated as the first one (no ID3 skipping).
        let tagged = [
            b'I', b'D', b'3', 0x04, 0x00, 0x00, 0, 0, 0, 4, b't', b'e', b's', b't', 0xFF, 0xFB,
        ];
        asm.push(&tagged).unwrap();
        let assembled = asm.finalize().unwrap();
        assert_eq!(assembled.bytes, tagged.len() as u64);
        assert_eq!(std::fs::read(&path).unwrap(), tagged.to_vec());
    }

    #[test]
    fn rewind_never_grows_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.part");
        let mut asm = Assembler::create(&path, ChunkEncoding::Mp3).unwrap();
        asm.push(b"abc").unwrap();

        asm.rewind_to(999).unwrap();
        assert_eq!(asm.data_len(), 3, "a mark beyond the end is clamped");
        assert_eq!(std::fs::read(&path).unwrap(), b"abc".to_vec());
    }
}
