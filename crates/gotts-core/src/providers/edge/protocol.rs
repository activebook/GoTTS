//! The Microsoft Edge "Read Aloud" WebSocket protocol, as pure functions
//! (`docs/03-providers.md` §5.1).
//!
//! Everything here is testable without a socket: URL building, headers, SSML, frame
//! encoding and frame decoding. The adapter in `mod.rs` owns the I/O.
//!
//! The wire details below were verified against the live service (2026-12) and against
//! `edge-tts` 7.4.2 — see the `as-built` notes in `docs/03-providers.md` §5.1.

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::error::ProviderError;
use crate::providers::http::truncate_detail;
use crate::providers::{Boundary, BoundaryKind};

pub use super::token::{
    TRUSTED_CLIENT_TOKEN, adjust_clock_skew_from_server_date, now_unix_seconds, sec_ms_gec_token,
};

/// `Sec-MS-GEC-Version`. The `2-` prefix is required since the v2 token; a `1-` version
/// with a v1 token is rejected with `HTTP 403`. Bump the Chromium build here when
/// Microsoft starts refusing it.
pub const SEC_MS_GEC_VERSION: &str = "2-143.0.3650.75";
pub const CHROMIUM_MAJOR: &str = "143";
pub const ORIGIN: &str = "chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold";
/// Same UA as the reference client (major version only, `Edg` included).
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0";
pub const ACCEPT_LANGUAGE: &str = "en-US,en;q=0.9";
pub const HOST: &str = "speech.platform.bing.com";
pub const WSS_URL: &str =
    "wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1";
pub const VOICES_URL: &str =
    "https://speech.platform.bing.com/consumer/speech/synthesize/readaloud/voices/list";
/// 24 kHz, 48 kbps, mono MP3 — the format Edge streams.
pub const OUTPUT_FORMAT: &str = "audio-24khz-48kbitrate-mono-mp3";

/// `Sec-CH-UA` for the voices request.
pub fn sec_ch_ua() -> String {
    format!(
        "\" Not;A Brand\";v=\"99\", \"Microsoft Edge\";v=\"{CHROMIUM_MAJOR}\", \"Chromium\";v=\"{CHROMIUM_MAJOR}\""
    )
}

/// Full WebSocket URL for one synthesis connection.
pub fn connection_url(now_unix_seconds: i64, connection_id: &str) -> String {
    format!(
        "{WSS_URL}?TrustedClientToken={TRUSTED_CLIENT_TOKEN}&Sec-MS-GEC={}&Sec-MS-GEC-Version={SEC_MS_GEC_VERSION}&ConnectionId={connection_id}",
        sec_ms_gec_token(now_unix_seconds)
    )
}

/// `voices/list` URL.
pub fn voices_url(now_unix_seconds: i64) -> String {
    format!(
        "{VOICES_URL}?trustedclienttoken={TRUSTED_CLIENT_TOKEN}&Sec-MS-GEC={}&Sec-MS-GEC-Version={SEC_MS_GEC_VERSION}",
        sec_ms_gec_token(now_unix_seconds)
    )
}

/// A 32-character lowercase hex id (`ConnectionId` / `X-RequestId`).
pub fn connect_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// A 32-character uppercase hex `muid` cookie value, sent on every request.
pub fn muid() -> String {
    uuid::Uuid::new_v4().simple().to_string().to_uppercase()
}

/// Edge's `X-Timestamp` format (always UTC, no trailing `Z`).
pub fn timestamp(now: DateTime<Utc>) -> String {
    now.format("%a %b %d %Y %H:%M:%S GMT+0000 (Coordinated Universal Time)")
        .to_string()
}

/// First text frame: audio format + boundary options.
///
/// The JSON body is followed by `\r\n`, exactly like the reference client.
pub fn speech_config_frame(now: DateTime<Utc>) -> String {
    format!(
        "X-Timestamp:{}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n{}\r\n",
        timestamp(now),
        speech_config_body()
    )
}

/// `speech.config` body. Both boundary types are enabled, so the service sends
/// `audio.metadata` frames we can turn into word timings.
fn speech_config_body() -> String {
    format!(
        "{{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\
         \"sentenceBoundaryEnabled\":\"true\",\"wordBoundaryEnabled\":\"true\"}},\
         \"outputFormat\":\"{OUTPUT_FORMAT}\"}}}}}}}}"
    )
}

/// Second text frame: the SSML for this chunk.
///
/// The trailing `Z` on `X-Timestamp` is deliberate — the reference client sends it and
/// comments it as an Edge bug. The service accepts both forms.
pub fn ssml_frame(request_id: &str, now: DateTime<Utc>, ssml: &str) -> String {
    format!(
        "X-RequestId:{request_id}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{}Z\r\nPath:ssml\r\n\r\n{ssml}",
        timestamp(now)
    )
}

/// SSML for one chunk. The text is XML-escaped; angle-bracket *tags* the user typed are
/// escaped too, so they are spoken literally rather than interpreted.
pub fn build_ssml(text: &str, voice_id: &str, speed: Option<f32>, pitch_hz: Option<i32>) -> String {
    let rate = rate_percent(speed);
    let pitch = pitch_hz.unwrap_or(0);
    format!(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='{}'>\
         <voice name='{}'>\
         <prosody pitch='{}Hz' rate='{}%' volume='+0%'>{}</prosody>\
         </voice></speak>",
        escape_xml(locale_from_voice(voice_id)),
        escape_xml(voice_id),
        signed(pitch),
        signed(rate),
        escape_xml(text)
    )
}

/// `speed` (0.75–2.0 in the UI) → Edge's prosody rate percentage.
pub fn rate_percent(speed: Option<f32>) -> i32 {
    let speed = speed.unwrap_or(1.0).clamp(0.5, 2.0);
    ((speed - 1.0) * 100.0).round() as i32
}

/// `en-US-AriaNeural` → `en-US`; anything unexpected falls back to `en-US`.
///
/// The reference client hardcodes `en-US` and it works for every voice (verified with
/// `zh-CN-XiaoxiaoNeural`); deriving the locale is also accepted by the service.
pub fn locale_from_voice(voice_id: &str) -> &str {
    if let Some((lang, rest)) = voice_id.split_once('-')
        && lang.len() == 2
        && lang.chars().all(|c| c.is_ascii_alphabetic())
        && let Some((region, _)) = rest.split_once('-')
        && (2..=4).contains(&region.len())
        && region
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return &voice_id[..lang.len() + 1 + region.len()];
    }
    "en-US"
}

/// Escape the five XML entities. Required — unescaped text breaks the SSML frame.
pub fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

fn signed(value: i32) -> String {
    if value >= 0 {
        format!("+{value}")
    } else {
        value.to_string()
    }
}

/// A decoded text frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextFrame {
    /// `Path:audio.metadata` — JSON body with word/sentence boundaries.
    Metadata(String),
    /// `Path:turn.end` — this request is finished.
    TurnEnd,
    /// `Path:turn.start` / `Path:response` — service chatter, ignored.
    Info,
    Unknown(String),
}

/// Decode a text frame into its `Path` and body.
pub fn parse_text_frame(raw: &str) -> TextFrame {
    let (headers, body) = split_frame(raw);
    match header_value(headers, "Path").as_deref() {
        Some("audio.metadata") => TextFrame::Metadata(body.to_string()),
        Some("turn.end") => TextFrame::TurnEnd,
        Some("turn.start" | "response") => TextFrame::Info,
        other => TextFrame::Unknown(other.unwrap_or_default().to_string()),
    }
}

/// Split a binary audio frame: 2-byte big-endian header length, ASCII headers, payload.
pub fn parse_audio_frame(bytes: &[u8]) -> Option<(&str, &[u8])> {
    if bytes.len() < 2 {
        return None;
    }
    let header_len = usize::from(u16::from_be_bytes([bytes[0], bytes[1]]));
    let start = 2usize.checked_add(header_len)?;
    if bytes.len() < start {
        return None;
    }
    let headers = std::str::from_utf8(&bytes[2..start]).ok()?;
    Some((headers, &bytes[start..]))
}

/// What a binary frame turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFrameKind {
    /// MP3 payload to forward.
    Audio,
    /// The end-of-stream marker (no content type, no payload) — skip.
    Empty,
    /// Something we do not understand; the reason is safe to log.
    Unexpected(&'static str),
}

/// Classify a binary frame.
///
/// The service ends a turn with a header-only frame (sometimes without `Path`), so a
/// missing `Path`/`Content-Type` is tolerated as long as there is no payload.
pub fn classify_audio_frame(headers: &str, payload: &[u8]) -> AudioFrameKind {
    let path = header_value(headers, "Path").unwrap_or_default();
    if !path.is_empty() && !path.eq_ignore_ascii_case("audio") {
        return AudioFrameKind::Unexpected("binary frame is not audio");
    }

    let content_type = header_value(headers, "Content-Type").unwrap_or_default();
    if !content_type.is_empty() && !content_type.to_ascii_lowercase().starts_with("audio/") {
        return AudioFrameKind::Unexpected("binary frame has an unexpected content type");
    }

    if payload.is_empty() {
        AudioFrameKind::Empty
    } else {
        AudioFrameKind::Audio
    }
}

/// Header lookup, case-insensitive, `Key:Value` per line.
pub fn header_value(headers: &str, name: &str) -> Option<String> {
    headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.trim().eq_ignore_ascii_case(name) {
            Some(value.trim().to_string())
        } else {
            None
        }
    })
}

fn split_frame(raw: &str) -> (&str, &str) {
    if let Some((headers, body)) = raw.split_once("\r\n\r\n") {
        return (headers, body);
    }
    if let Some((headers, body)) = raw.split_once("\n\n") {
        return (headers, body);
    }
    (raw, "")
}

/// Parse an `audio.metadata` body into boundaries (offsets are 100 ns ticks).
pub fn parse_metadata(json: &str) -> Vec<Boundary> {
    let Ok(value) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = value.get("Metadata").and_then(Value::as_array) else {
        return Vec::new();
    };
    items.iter().filter_map(parse_boundary).collect()
}

fn parse_boundary(item: &Value) -> Option<Boundary> {
    let kind = match item.get("Type").and_then(Value::as_str)? {
        "WordBoundary" => BoundaryKind::Word,
        "SentenceBoundary" => BoundaryKind::Sentence,
        _ => return None,
    };
    let data = item.get("Data")?;
    let offset = data.get("Offset").and_then(Value::as_u64)?;
    let duration = data.get("Duration").and_then(Value::as_u64).unwrap_or(0);
    let text = data
        .get("text")
        .and_then(|text| text.get("Text"))
        .and_then(Value::as_str)
        .unwrap_or_default();

    Some(Boundary {
        text: text.to_string(),
        offset_ms: offset / 10_000,
        duration_ms: duration / 10_000,
        kind,
    })
}

/// Map a WebSocket close frame to an adapter error.
///
/// A rejected voice arrives as `1007 Unsupported voice <id>` with no audio — that is
/// [`ProviderError::InvalidVoice`], not a retryable failure. Every other close is treated
/// as a connection-level failure so the engine may retry.
pub fn close_error(code: u16, reason: &str) -> ProviderError {
    let detail = truncate_detail(reason);
    if detail.to_ascii_lowercase().contains("voice") {
        ProviderError::InvalidVoice(detail)
    } else {
        ProviderError::Network(format!("Edge closed the connection ({code}): {detail}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, 0).unwrap()
    }

    #[test]
    fn urls_carry_the_v2_token_and_version() {
        let url = connection_url(1_767_038_400, "abc123");
        assert!(url.starts_with("wss://speech.platform.bing.com/"));
        assert!(url.contains("TrustedClientToken=6A5AA1D4EAFF4E9FB37E23D68491D6F4"));
        assert!(url.contains("Sec-MS-GEC=DFFBBCA0941EB724-6E0BE01F"));
        assert!(url.contains("Sec-MS-GEC-Version=2-143.0.3650.75"));
        assert!(url.ends_with("ConnectionId=abc123"));

        let voices = voices_url(1_767_038_400);
        assert!(voices.starts_with("https://speech.platform.bing.com/"));
        assert!(voices.contains("trustedclienttoken="));
        assert!(voices.contains("Sec-MS-GEC-Version=2-143.0.3650.75"));
    }

    #[test]
    fn ids_are_hex_of_the_expected_shape() {
        let id = connect_id();
        assert_eq!(id.len(), 32);
        assert!(
            id.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );

        let first = muid();
        assert_eq!(first.len(), 32);
        assert!(
            first
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
        );
        assert_ne!(muid(), first, "a fresh id per request");
    }

    #[test]
    fn ssml_escapes_text_and_maps_prosody() {
        let ssml = build_ssml(
            "Fish & chips <sigh> \"quoted\"",
            "en-US-AriaNeural",
            Some(1.5),
            None,
        );
        assert!(ssml.contains("xml:lang='en-US'"));
        assert!(ssml.contains("<voice name='en-US-AriaNeural'>"));
        assert!(ssml.contains("rate='+50%'"));
        assert!(ssml.contains("pitch='+0Hz'"));
        assert!(ssml.contains("volume='+0%'"));
        assert!(ssml.contains("Fish &amp; chips &lt;sigh&gt; &quot;quoted&quot;"));
        assert!(!ssml.contains("<sigh>"), "user tags must not become markup");
    }

    #[test]
    fn speed_maps_to_rate_percentages() {
        assert_eq!(rate_percent(None), 0);
        assert_eq!(rate_percent(Some(1.0)), 0);
        assert_eq!(rate_percent(Some(1.5)), 50);
        assert_eq!(rate_percent(Some(0.75)), -25);
        assert_eq!(rate_percent(Some(2.0)), 100);
        assert_eq!(rate_percent(Some(9.0)), 100, "clamped");
        assert_eq!(rate_percent(Some(0.1)), -50, "clamped");
    }

    #[test]
    fn pitch_is_signed_and_locale_is_derived() {
        let ssml = build_ssml("hi", "en-GB-SoniaNeural", None, Some(-10));
        assert!(ssml.contains("pitch='-10Hz'"));
        assert!(ssml.contains("xml:lang='en-GB'"));
        let ssml = build_ssml("hi", "zh-CN-XiaoxiaoNeural", None, Some(20));
        assert!(ssml.contains("pitch='+20Hz'"));
        assert!(ssml.contains("xml:lang='zh-CN'"));
    }

    #[test]
    fn locale_falls_back_for_odd_voice_ids() {
        assert_eq!(locale_from_voice("en-US-AriaNeural"), "en-US");
        assert_eq!(locale_from_voice("zh-CN-XiaoxiaoNeural"), "zh-CN");
        assert_eq!(locale_from_voice("en-GB-SoniaNeural"), "en-GB");
        assert_eq!(locale_from_voice("Kore"), "en-US");
        assert_eq!(locale_from_voice("weird"), "en-US");
    }

    #[test]
    fn frames_match_the_reference_client() {
        let now = at(1_767_038_400);
        let config = speech_config_frame(now);
        assert!(config.starts_with("X-Timestamp:"));
        assert!(config.contains("\r\nPath:speech.config\r\n\r\n"));
        assert!(config.contains("\"outputFormat\":\"audio-24khz-48kbitrate-mono-mp3\""));
        assert!(config.contains("\"wordBoundaryEnabled\":\"true\""));
        assert!(config.contains("\"sentenceBoundaryEnabled\":\"true\""));
        assert!(
            config.ends_with("\r\n"),
            "the reference client terminates the body with CRLF"
        );

        let ssml = ssml_frame("deadbeef", now, "<speak/>");
        assert!(ssml.starts_with("X-RequestId:deadbeef\r\n"));
        assert!(ssml.contains("Content-Type:application/ssml+xml"));
        assert!(
            ssml.contains("GMT+0000 (Coordinated Universal Time)Z\r\n"),
            "the trailing Z is what Edge's own client sends"
        );
        assert!(ssml.ends_with("\r\n\r\n<speak/>"));
    }

    #[test]
    fn text_frames_are_classified() {
        assert_eq!(
            parse_text_frame("Path:audio.metadata\r\n\r\n{\"Metadata\":[]}"),
            TextFrame::Metadata("{\"Metadata\":[]}".into())
        );
        assert_eq!(
            parse_text_frame("X-RequestId:1\r\nPath:turn.end\r\n\r\n"),
            TextFrame::TurnEnd
        );
        assert_eq!(
            parse_text_frame("Path:turn.start\r\n\r\n{\"context\":{}}"),
            TextFrame::Info
        );
        assert_eq!(
            parse_text_frame("Path:response\r\n\r\n{\"audio\":{\"type\":\"inline\"}}"),
            TextFrame::Info,
            "service chatter is not an error"
        );
        assert_eq!(
            parse_text_frame("Path:something.else\r\n\r\n"),
            TextFrame::Unknown("something.else".into())
        );
    }

    #[test]
    fn audio_frames_split_headers_from_payload() {
        let headers = "X-RequestId:1\r\nPath:audio\r\nContent-Type:audio/mpeg\r\n";
        let mut frame = (headers.len() as u16).to_be_bytes().to_vec();
        frame.extend_from_slice(headers.as_bytes());
        frame.extend_from_slice(b"\xFF\xFB\x90\x00");

        let (parsed_headers, payload) = parse_audio_frame(&frame).unwrap();
        assert_eq!(parsed_headers, headers);
        assert_eq!(payload, b"\xFF\xFB\x90\x00");
        assert_eq!(
            header_value(parsed_headers, "Path").as_deref(),
            Some("audio")
        );

        assert!(parse_audio_frame(&[0, 200]).is_none(), "truncated header");
        assert!(parse_audio_frame(&[0]).is_none());
    }

    #[test]
    fn audio_frames_are_classified_tolerantly() {
        let audio = "Path:audio\r\nContent-Type:audio/mpeg\r\n";
        assert_eq!(
            classify_audio_frame(audio, b"\xFF\xF3"),
            AudioFrameKind::Audio
        );

        // End-of-stream marker: no content type, no payload (sometimes no Path either).
        assert_eq!(
            classify_audio_frame("Path:audio\r\n", b""),
            AudioFrameKind::Empty
        );
        assert_eq!(
            classify_audio_frame("X-RequestId:1\r\n", b""),
            AudioFrameKind::Empty
        );

        assert!(matches!(
            classify_audio_frame("Path:audio\r\nContent-Type:text/plain\r\n", b"x"),
            AudioFrameKind::Unexpected(_)
        ));
        assert!(matches!(
            classify_audio_frame("Path:something\r\n", b"x"),
            AudioFrameKind::Unexpected(_)
        ));
    }

    #[test]
    fn metadata_offsets_become_milliseconds() {
        let json = r#"{"Metadata":[
            {"Type":"WordBoundary","Data":{"Offset":10000000,"Duration":5000000,
             "text":{"Text":"Hello","Length":5,"BoundaryType":"WordBoundary"}}},
            {"Type":"SentenceBoundary","Data":{"Offset":20000000,"Duration":1000000,
             "text":{"Text":"Hello there.","Length":12,"BoundaryType":"SentenceBoundary"}}},
            {"Type":"SomethingElse","Data":{"Offset":1,"Duration":1}}
        ]}"#;
        let boundaries = parse_metadata(json);
        assert_eq!(boundaries.len(), 2);
        assert_eq!(boundaries[0].kind, BoundaryKind::Word);
        assert_eq!(boundaries[0].text, "Hello");
        assert_eq!(boundaries[0].offset_ms, 1000);
        assert_eq!(boundaries[0].duration_ms, 500);
        assert_eq!(boundaries[1].kind, BoundaryKind::Sentence);
        assert_eq!(boundaries[1].offset_ms, 2000);

        assert!(parse_metadata("not json").is_empty());
        assert!(parse_metadata("{}").is_empty());
    }

    #[test]
    fn a_voice_rejection_is_not_retryable() {
        // Observed live: close code 1007 with this reason.
        let err = close_error(1007, "Unsupported voice en-US-DoesNotExistNeural");
        assert!(matches!(err, ProviderError::InvalidVoice(_)));
        assert!(!err.is_retryable());

        let other = close_error(1006, "");
        assert!(matches!(other, ProviderError::Network(_)));
        assert!(other.is_retryable());
    }
}
