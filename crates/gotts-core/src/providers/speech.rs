//! Shared helpers for OpenAI-style `POST …/audio/speech` endpoints
//! (`docs/03-providers.md` §5.3–§5.4).
//!
//! Both the OpenRouter adapter and the OpenAI-compatible adapter return audio as
//! *whatever the server says it is*: the `Content-Type` decides the encoding, not the
//! `response_format` we asked for. A `audio/pcm` response carries `rate=`/`channels=`
//! parameters (defaults 24 kHz mono); an `audio/wav` response is RIFF-wrapped 16-bit
//! PCM that must be stripped before the engine can assemble it; `audio/mpeg` is MP3.

use std::sync::LazyLock;

use bytes::Bytes;
use reqwest::header::HeaderMap;
use serde_json::{Value, json};

use crate::audio::ChunkEncoding;
use crate::error::ProviderError;
use crate::providers::http;

/// OpenRouter's generation metadata header (logged only, never stored).
pub const GENERATION_ID_HEADER: &str = "x-generation-id";

/// Default PCM layout when the server omits `rate=`/`channels=` (OpenAI convention).
pub const DEFAULT_PCM_RATE: u32 = 24_000;
pub const DEFAULT_PCM_CHANNELS: u16 = 1;

/// Request body for an OpenAI-style speech endpoint. `speed` is omitted when `None` so
/// servers that reject unknown fields never see it.
pub fn build_body(
    model: &str,
    input: &str,
    voice: &str,
    format: &str,
    speed: Option<f32>,
) -> Value {
    let mut body = json!({
        "model": model,
        "input": input,
        "voice": voice,
        "response_format": format,
    });
    if let Some(speed) = speed {
        // f32 → f64 widens 1.23 to 1.2300000190734863; round again in f64 so the JSON
        // carries the number the user picked.
        let rounded = (f64::from(normalize_speed(speed)) * 100.0).round() / 100.0;
        body["speed"] = json!(rounded);
    }
    body
}

/// Clamp to the documented `0.25..=4.0` OpenAI range and round to 2 decimals so the
/// JSON does not carry `1.2000000476837158`.
pub fn normalize_speed(speed: f32) -> f32 {
    let clamped = speed.clamp(0.25, 4.0);
    (clamped * 100.0).round() / 100.0
}

/// Split a `Content-Type` header into `(mime, params)` — parameters lowercased, trimmed
/// and unquoted. `audio/pcm;rate=24000;channels=1` is the shape OpenRouter sends.
pub fn parse_content_type(value: &str) -> (String, Vec<(String, String)>) {
    let mut parts = value.split(';');
    let mime = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
    let params = parts
        .filter_map(|part| {
            let (key, val) = part.split_once('=')?;
            Some((
                key.trim().to_ascii_lowercase(),
                val.trim().trim_matches('"').to_ascii_lowercase(),
            ))
        })
        .collect();
    (mime, params)
}

fn param<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// The `Content-Type` header of a response, if it is valid UTF-8.
pub fn content_type(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
}

/// Turn a 2xx speech response into `(encoding, payload)` the engine can consume.
///
/// `fallback_format` (`"pcm"` | `"wav"` | `"mp3"`) is used only when the server sends no
/// useful `Content-Type` (missing or `application/octet-stream`). Any other unknown type
/// is an upstream error — a 200 with an HTML error page must not become a "clip".
pub fn decode_audio(
    headers: &HeaderMap,
    fallback_format: Option<&str>,
    body: Bytes,
) -> Result<(ChunkEncoding, Bytes), ProviderError> {
    let (mime, params) = match content_type(headers) {
        Some(value) => parse_content_type(value),
        None => (String::new(), Vec::new()),
    };
    match mime.as_str() {
        "audio/pcm" | "audio/l16" => {
            let rate = param(&params, "rate")
                .and_then(|raw| raw.parse::<u32>().ok())
                .filter(|rate| *rate > 0)
                .unwrap_or(DEFAULT_PCM_RATE);
            let channels = param(&params, "channels")
                .and_then(|raw| raw.parse::<u16>().ok())
                .filter(|channels| *channels > 0)
                .unwrap_or(DEFAULT_PCM_CHANNELS);
            Ok((
                ChunkEncoding::Pcm16 {
                    sample_rate: rate,
                    channels,
                },
                body,
            ))
        }
        "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/vnd.wave" => strip_wav(&body),
        "audio/mpeg" | "audio/mp3" => Ok((ChunkEncoding::Mp3, body)),
        "" | "application/octet-stream" | "binary/octet-stream" => match fallback_format {
            Some("mp3") => Ok((ChunkEncoding::Mp3, body)),
            Some("wav") => strip_wav(&body),
            _ => Ok((
                ChunkEncoding::Pcm16 {
                    sample_rate: DEFAULT_PCM_RATE,
                    channels: DEFAULT_PCM_CHANNELS,
                },
                body,
            )),
        },
        other => Err(ProviderError::Upstream {
            status: 200,
            body: format!("unexpected audio content type “{other}”"),
        }),
    }
}

/// Strip a RIFF/WAVE container down to its 16-bit PCM `data` payload.
///
/// Walks the chunk list (handling the odd-byte pad and the streaming `0xFFFFFFFF` size),
/// reads `fmt ` for channels/rate and requires PCM format tag 1 with 16-bit samples —
/// the only layout the engine's assembler writes into a WAV.
pub fn strip_wav(bytes: &[u8]) -> Result<(ChunkEncoding, Bytes), ProviderError> {
    let bad = |what: &str| ProviderError::Upstream {
        status: 200,
        body: format!("WAV response is invalid: {what}"),
    };
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad("missing RIFF/WAVE header"));
    }
    let mut pos = 12usize;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<(usize, usize)> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let body = pos + 8;
        if id == b"fmt " && size >= 16 && body + 16 <= bytes.len() {
            let audio_format = u16::from_le_bytes([bytes[body], bytes[body + 1]]);
            let channels = u16::from_le_bytes([bytes[body + 2], bytes[body + 3]]);
            let rate = u32::from_le_bytes([
                bytes[body + 4],
                bytes[body + 5],
                bytes[body + 6],
                bytes[body + 7],
            ]);
            let bits = u16::from_le_bytes([bytes[body + 14], bytes[body + 15]]);
            fmt = Some((audio_format, channels, rate, bits));
        } else if id == b"data" {
            let end = if size == 0 || size == u32::MAX as usize || body + size > bytes.len() {
                bytes.len()
            } else {
                body + size
            };
            data = Some((body, end));
            break;
        }
        if size == u32::MAX as usize {
            break;
        }
        pos = body + size + (size & 1);
    }
    let (audio_format, channels, rate, bits) = fmt.ok_or_else(|| bad("no fmt chunk"))?;
    if audio_format != 1 || bits != 16 {
        return Err(ProviderError::Upstream {
            status: 200,
            body: format!("WAV response is not 16-bit PCM (format {audio_format}, {bits}-bit)"),
        });
    }
    if channels == 0 || rate == 0 {
        return Err(bad("zero channels or sample rate"));
    }
    let (start, end) = data.ok_or_else(|| bad("no data chunk"))?;
    Ok((
        ChunkEncoding::Pcm16 {
            sample_rate: rate,
            channels,
        },
        Bytes::copy_from_slice(&bytes[start..end]),
    ))
}

/// One `POST` to a speech endpoint with the JSON headers both adapters share.
pub async fn post_speech(
    ctx: &crate::providers::ProviderContext,
    url: &str,
    key: Option<&str>,
    body: &Value,
) -> Result<reqwest::Response, ProviderError> {
    let mut request = ctx
        .http
        .post(url)
        .header("content-type", "application/json")
        .header("accept", "audio/*, application/json")
        .header("x-title", "GoTTS")
        .json(body);
    if let Some(key) = key.filter(|key| !key.trim().is_empty()) {
        request = request.bearer_auth(key.trim());
    }
    request
        .send()
        .await
        .map_err(|err| http::network_error(&err))
}

/// Read a 2xx speech response into `(encoding, payload)`.
///
/// `fallback_format` is the `response_format` we asked for — used only when the server
/// sends no useful `Content-Type`. `X-Generation-Id` (OpenRouter) is logged at debug
/// level and never stored.
pub async fn finish_audio(
    response: reqwest::Response,
    fallback_format: Option<&str>,
) -> Result<(ChunkEncoding, Bytes), ProviderError> {
    if let Some(id) = response
        .headers()
        .get(GENERATION_ID_HEADER)
        .and_then(|value| value.to_str().ok())
    {
        tracing::debug!(generation_id = %id, "speech response");
    }
    let headers = response.headers().clone();
    let bytes = response
        .bytes()
        .await
        .map_err(|err| http::network_error(&err))?;
    decode_audio(&headers, fallback_format, bytes)
}

// ── speed support memo ─────────────────────────────────────────────────────────

/// Models that answered 400 to a request that carried `speed` (`docs/03` §5.3).
/// Process-local and intentionally not persisted: it is a hint to stop sending the field.
static SPEED_REJECTED: LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    LazyLock::new(|| std::sync::Mutex::new(std::collections::HashSet::new()));

pub fn speed_supported(model: &str) -> bool {
    !SPEED_REJECTED.lock().unwrap().contains(model)
}

pub fn remember_speed_unsupported(model: &str) {
    SPEED_REJECTED.lock().unwrap().insert(model.to_string());
}

#[cfg(test)]
pub(crate) fn forget_speed_unsupported(model: &str) {
    SPEED_REJECTED.lock().unwrap().remove(model);
}

/// Whether a 400 body is complaining about the `speed` field (so a retry without it is
/// worth one attempt).
pub fn body_rejects_speed(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    lower.contains("speed")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(content_type: Option<&str>) -> HeaderMap {
        let mut map = HeaderMap::new();
        if let Some(value) = content_type {
            map.insert("content-type", value.parse().unwrap());
        }
        map
    }

    fn wav_bytes(rate: u32, channels: u16, bits: u16, samples: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * u32::from(channels) * u32::from(bits) / 8).to_le_bytes());
        out.extend_from_slice(&(channels * bits / 8).to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(samples.len() as u32).to_le_bytes());
        out.extend_from_slice(samples);
        out
    }

    #[test]
    fn pcm_content_type_parameters_set_rate_and_channels() {
        let (encoding, body) = decode_audio(
            &headers(Some("audio/pcm;rate=24000;channels=1")),
            Some("pcm"),
            Bytes::from_static(b"abcd"),
        )
        .unwrap();
        assert_eq!(
            encoding,
            ChunkEncoding::Pcm16 {
                sample_rate: 24_000,
                channels: 1
            }
        );
        assert_eq!(&body[..], b"abcd");
    }

    #[test]
    fn pcm_parameters_override_defaults_and_bad_values_fall_back() {
        let (encoding, _) = decode_audio(
            &headers(Some("audio/pcm;rate=16000;channels=2")),
            None,
            Bytes::new(),
        )
        .unwrap();
        assert_eq!(
            encoding,
            ChunkEncoding::Pcm16 {
                sample_rate: 16_000,
                channels: 2
            }
        );
        let (encoding, _) = decode_audio(&headers(Some("audio/pcm")), None, Bytes::new()).unwrap();
        assert_eq!(
            encoding,
            ChunkEncoding::Pcm16 {
                sample_rate: 24_000,
                channels: 1
            }
        );
    }

    #[test]
    fn wav_responses_are_stripped_to_pcm() {
        let samples = vec![1u8, 2, 3, 4, 5, 6, 7, 8];
        let wav = wav_bytes(16_000, 1, 16, &samples);
        let (encoding, body) =
            decode_audio(&headers(Some("audio/wav")), None, Bytes::from(wav)).unwrap();
        assert_eq!(
            encoding,
            ChunkEncoding::Pcm16 {
                sample_rate: 16_000,
                channels: 1
            }
        );
        assert_eq!(&body[..], &samples[..]);
    }

    #[test]
    fn wav_with_extra_chunks_and_odd_padding_is_parsed() {
        // LIST chunk with an odd size (padded to even), then fmt, then data.
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"LIST");
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(b"abc\0"); // 3 bytes + pad
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&48_000u32.to_le_bytes());
        out.extend_from_slice(&192_000u32.to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&[9, 9, 9, 9]);
        let (encoding, body) = strip_wav(&out).unwrap();
        assert_eq!(
            encoding,
            ChunkEncoding::Pcm16 {
                sample_rate: 48_000,
                channels: 2
            }
        );
        assert_eq!(&body[..], &[9, 9, 9, 9]);
    }

    #[test]
    fn wav_rejects_non_pcm_and_garbage() {
        let mut bad = wav_bytes(24_000, 1, 8, &[0; 8]);
        let err = strip_wav(&bad).unwrap_err();
        assert!(matches!(err, ProviderError::Upstream { .. }));
        bad.truncate(10);
        assert!(strip_wav(&bad).is_err());
        assert!(strip_wav(b"not a wav at all").is_err());
    }

    #[test]
    fn mp3_and_unknown_types() {
        let (encoding, _) = decode_audio(&headers(Some("audio/mpeg")), None, Bytes::new()).unwrap();
        assert_eq!(encoding, ChunkEncoding::Mp3);
        let err = decode_audio(
            &headers(Some("text/html; charset=utf-8")),
            Some("pcm"),
            Bytes::from_static(b"<html>oops</html>"),
        )
        .unwrap_err();
        assert!(matches!(err, ProviderError::Upstream { status: 200, .. }));
    }

    #[test]
    fn missing_content_type_falls_back_to_the_requested_format() {
        let (encoding, _) = decode_audio(&headers(None), Some("mp3"), Bytes::new()).unwrap();
        assert_eq!(encoding, ChunkEncoding::Mp3);
        let (encoding, _) = decode_audio(
            &headers(Some("application/octet-stream")),
            Some("pcm"),
            Bytes::new(),
        )
        .unwrap();
        assert_eq!(
            encoding,
            ChunkEncoding::Pcm16 {
                sample_rate: 24_000,
                channels: 1
            }
        );
    }

    #[test]
    fn body_omits_speed_when_none_and_clamps_when_some() {
        let body = build_body("m", "hello", "aria", "pcm", None);
        assert!(body.get("speed").is_none());
        assert_eq!(body["input"], "hello");
        assert_eq!(body["response_format"], "pcm");
        let body = build_body("m", "hello", "aria", "pcm", Some(1.234));
        assert_eq!(body["speed"], 1.23);
        assert_eq!(normalize_speed(9.0), 4.0);
    }
}
