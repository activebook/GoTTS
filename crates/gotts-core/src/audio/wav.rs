//! WAV header writing/parsing (`docs/05-algorithms.md` §4.2).
//!
//! We only ever write canonical 16-bit PCM WAV: 44-byte header, no extra chunks. The parser
//! is more forgiving (it walks the chunk list) because v1 clips may carry `LIST` chunks.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// Size of the header [`wav_header`] writes.
pub const WAV_HEADER_LEN: usize = 44;

/// Canonical RIFF/WAVE header for `data_len` bytes of signed 16-bit PCM.
pub fn wav_header(sample_rate: u32, channels: u16, data_len: u32) -> [u8; WAV_HEADER_LEN] {
    let block_align = channels.saturating_mul(2);
    let byte_rate = sample_rate.saturating_mul(u32::from(block_align));

    let mut h = [0u8; WAV_HEADER_LEN];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&data_len.saturating_add(36).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    h[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    h[32..34].copy_from_slice(&block_align.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes()); // bits per sample
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_len.to_le_bytes());
    h
}

/// Duration of `data_len` bytes of 16-bit PCM, in milliseconds.
pub fn pcm16_duration_ms(data_len: u64, sample_rate: u32, channels: u16) -> u64 {
    let frame_bytes = u64::from(channels.max(1)) * 2;
    let frames = data_len / frame_bytes;
    frames.saturating_mul(1000) / u64::from(sample_rate.max(1))
}

/// Where the PCM data of a WAV file starts, and what it contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WavInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    /// Byte offset of the `data` chunk body.
    pub data_offset: u64,
    /// Bytes of PCM in the `data` chunk (clamped to what the file actually holds).
    pub data_len: u64,
}

/// Parse a header from an in-memory prefix. Returns `None` for anything that is not
/// 16-bit PCM WAV.
pub fn parse_wav_header(bytes: &[u8]) -> Option<WavInfo> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }

    let mut offset = 12usize;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;

    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().ok()?) as usize;
        let body = offset + 8;

        if id == b"fmt " {
            if body + 16 > bytes.len() {
                return None;
            }
            let tag = u16::from_le_bytes([bytes[body], bytes[body + 1]]);
            let channels = u16::from_le_bytes([bytes[body + 2], bytes[body + 3]]);
            let rate = u32::from_le_bytes(bytes[body + 4..body + 8].try_into().ok()?);
            let bits = u16::from_le_bytes([bytes[body + 14], bytes[body + 15]]);
            fmt = Some((tag, channels, rate, bits));
        } else if id == b"data" {
            let (tag, channels, rate, bits) = fmt?;
            if tag != 1 || bits != 16 || channels == 0 || rate == 0 {
                return None;
            }
            let available = bytes.len().saturating_sub(body);
            return Some(WavInfo {
                sample_rate: rate,
                channels,
                bits_per_sample: bits,
                data_offset: body as u64,
                data_len: size.min(available) as u64,
            });
        }

        offset = body.checked_add(size)?.checked_add(size & 1)?;
    }
    None
}

/// Same as [`parse_wav_header`], but walking the chunk list in the file so a long `LIST`
/// chunk before `data` does not have to fit in memory.
pub fn read_wav_info(file: &mut File) -> Option<WavInfo> {
    let mut riff = [0u8; 12];
    file.read_exact(&mut riff).ok()?;
    if &riff[0..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return None;
    }

    let file_len = file.metadata().ok()?.len();
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut offset = 12u64;

    loop {
        let mut header = [0u8; 8];
        file.read_exact(&mut header).ok()?;
        let id = [header[0], header[1], header[2], header[3]];
        let size = u64::from(u32::from_le_bytes([
            header[4], header[5], header[6], header[7],
        ]));
        let body = offset + 8;

        if &id == b"fmt " {
            let mut b = [0u8; 16];
            file.read_exact(&mut b).ok()?;
            let tag = u16::from_le_bytes([b[0], b[1]]);
            let channels = u16::from_le_bytes([b[2], b[3]]);
            let rate = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
            let bits = u16::from_le_bytes([b[14], b[15]]);
            fmt = Some((tag, channels, rate, bits));

            let consumed = 16u64;
            let mut skip = size.saturating_sub(consumed);
            if size % 2 == 1 {
                skip += 1;
            }
            file.seek(SeekFrom::Current(i64::try_from(skip).ok()?))
                .ok()?;
        } else if &id == b"data" {
            let (tag, channels, rate, bits) = fmt?;
            if tag != 1 || bits != 16 || channels == 0 || rate == 0 {
                return None;
            }
            return Some(WavInfo {
                sample_rate: rate,
                channels,
                bits_per_sample: bits,
                data_offset: body,
                data_len: size.min(file_len.saturating_sub(body)),
            });
        } else {
            let skip = size + (size % 2);
            file.seek(SeekFrom::Current(i64::try_from(skip).ok()?))
                .ok()?;
        }

        offset = body + size + (size % 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_round_trips() {
        // A bare header carries no PCM, so the parser clamps `data_len` to what is present.
        let header = wav_header(24_000, 1, 96_000);
        let info = parse_wav_header(&header).unwrap();
        assert_eq!(info.sample_rate, 24_000);
        assert_eq!(info.channels, 1);
        assert_eq!(info.bits_per_sample, 16);
        assert_eq!(info.data_offset, WAV_HEADER_LEN as u64);
        assert_eq!(info.data_len, 0);

        // With the payload present, the declared length is honoured.
        let mut file = header.to_vec();
        file.extend_from_slice(&[0u8; 96_000]);
        let info = parse_wav_header(&file).unwrap();
        assert_eq!(info.data_len, 96_000);
        assert_eq!(info.data_offset, WAV_HEADER_LEN as u64);
    }

    #[test]
    fn a_truncated_payload_is_clamped_not_trusted() {
        let mut file = wav_header(24_000, 1, 96_000).to_vec();
        file.extend_from_slice(&[0u8; 100]);
        let info = parse_wav_header(&file).unwrap();
        assert_eq!(
            info.data_len, 100,
            "a lying header must not make us read past EOF"
        );
    }

    #[test]
    fn duration_is_frames_over_rate() {
        // 1 second of 24 kHz mono s16le = 48 000 bytes.
        assert_eq!(pcm16_duration_ms(48_000, 24_000, 1), 1000);
        // 1 second of 24 kHz stereo = 96 000 bytes.
        assert_eq!(pcm16_duration_ms(96_000, 24_000, 2), 1000);
        assert_eq!(pcm16_duration_ms(0, 24_000, 1), 0);
    }

    #[test]
    fn rejects_non_wav_bytes() {
        assert!(parse_wav_header(b"not a wav file at all").is_none());
        assert!(parse_wav_header(&[0u8; 4]).is_none());
    }

    #[test]
    fn walks_past_unknown_chunks() {
        // Rebuild a header by hand with a LIST chunk between `fmt ` and `data`.
        let mut custom = Vec::new();
        custom.extend_from_slice(b"RIFF");
        custom.extend_from_slice(&0u32.to_le_bytes());
        custom.extend_from_slice(b"WAVE");
        custom.extend_from_slice(b"fmt ");
        custom.extend_from_slice(&16u32.to_le_bytes());
        custom.extend_from_slice(&1u16.to_le_bytes());
        custom.extend_from_slice(&1u16.to_le_bytes());
        custom.extend_from_slice(&16_000u32.to_le_bytes());
        custom.extend_from_slice(&32_000u32.to_le_bytes());
        custom.extend_from_slice(&2u16.to_le_bytes());
        custom.extend_from_slice(&16u16.to_le_bytes());
        custom.extend_from_slice(b"LIST");
        custom.extend_from_slice(&5u32.to_le_bytes());
        custom.extend_from_slice(b"abcde");
        custom.push(0); // padding
        custom.extend_from_slice(b"data");
        custom.extend_from_slice(&4u32.to_le_bytes());
        custom.extend_from_slice(&[1, 2, 3, 4]);

        let info = parse_wav_header(&custom).unwrap();
        assert_eq!(info.sample_rate, 16_000);
        assert_eq!(info.data_len, 4);
        assert_eq!(info.data_offset as usize, custom.len() - 4);
    }
}
