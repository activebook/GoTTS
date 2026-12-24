//! Server-sent-event parsing and audio extraction for the Gemini Interactions API
//! (`docs/03-providers.md` §5.2).
//!
//! The API's exact event shape is only documented loosely, so this module is deliberately
//! tolerant: an event counts as audio when `delta.type == "audio"` **or** its `mime_type`
//! starts with `audio/`, and a response that carries no deltas falls back to the last
//! `model_output` audio block.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use serde_json::Value;

/// Incremental SSE reader: feed response bytes, get JSON events.
#[derive(Debug, Default)]
pub struct SseParser {
    buffer: String,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed a chunk of the response body and return every complete event it contained.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Value> {
        self.buffer.push_str(&String::from_utf8_lossy(bytes));

        let mut events = Vec::new();
        while let Some((end, separator_len)) = split_event(&self.buffer) {
            let raw: String = self.buffer.drain(..end + separator_len).collect();
            events.extend(parse_event(&raw));
        }
        events
    }

    /// Flush a trailing event that was never terminated by a blank line.
    pub fn finish(&mut self) -> Vec<Value> {
        let raw = std::mem::take(&mut self.buffer);
        parse_event(&raw).into_iter().collect()
    }
}

/// `(end of event data, separator length)` for the first complete event.
fn split_event(buffer: &str) -> Option<(usize, usize)> {
    let lf = buffer.find("\n\n").map(|index| (index, 2));
    let crlf = buffer.find("\r\n\r\n").map(|index| (index, 4));
    match (lf, crlf) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Join the `data:` lines of one event and parse them as JSON.
fn parse_event(raw: &str) -> Option<Value> {
    let mut data = String::new();
    for line in raw.lines() {
        if line.starts_with(':') {
            continue;
        }
        let Some(rest) = line.strip_prefix("data:") else {
            continue;
        };
        data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
    }

    let trimmed = data.trim();
    if trimmed.is_empty() || trimmed == "[DONE]" {
        return None;
    }
    serde_json::from_str(trimmed).ok()
}

/// Base64 audio carried by a `step.delta` event.
pub fn delta_audio(event: &Value) -> Option<Vec<u8>> {
    let delta = event.get("delta")?;
    let is_audio = delta.get("type").and_then(Value::as_str) == Some("audio")
        || delta
            .get("mime_type")
            .and_then(Value::as_str)
            .is_some_and(|mime| mime.starts_with("audio/"));
    if !is_audio {
        return None;
    }
    decode_base64(delta.get("data")?.as_str()?)
}

/// Base64 audio from the **last** `model_output` audio block (unary or final step).
pub fn model_output_audio(event: &Value) -> Option<Vec<u8>> {
    let steps = event.get("steps")?.as_array()?;
    let mut found = None;
    for step in steps {
        if step.get("type").and_then(Value::as_str) != Some("model_output") {
            continue;
        }
        let Some(content) = step.get("content").and_then(Value::as_array) else {
            continue;
        };
        for part in content {
            if part.get("type").and_then(Value::as_str) != Some("audio") {
                continue;
            }
            if let Some(bytes) = part
                .get("data")
                .and_then(Value::as_str)
                .and_then(decode_base64)
            {
                found = Some(bytes);
            }
        }
    }
    found
}

/// Decode base64 in any of the four common alphabets/paddings.
fn decode_base64(data: &str) -> Option<Vec<u8>> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return None;
    }
    [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
        .into_iter()
        .find_map(|engine| engine.decode(trimmed).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_several_events_from_one_chunk() {
        let mut parser = SseParser::new();
        let body = "data: {\"event_type\":\"step.delta\",\"delta\":{\"type\":\"text\"}}\n\n\
                    data: {\"event_type\":\"step.delta\",\"delta\":{\"type\":\"audio\",\"data\":\"AAEC\"}}\n\n";
        let events = parser.push(body.as_bytes());
        assert_eq!(events.len(), 2);
        assert_eq!(events[1]["delta"]["type"], "audio");
        assert!(parser.finish().is_empty(), "nothing left in the buffer");
    }

    #[test]
    fn handles_crlf_comments_and_done() {
        let mut parser = SseParser::new();
        let body = ": keep-alive\r\n\r\n\
                    event: step.delta\r\n\
                    data: {\"delta\":{\"type\":\"audio\",\"data\":\"AAEC\"}}\r\n\r\n\
                    data: [DONE]\r\n\r\n";
        let events = parser.push(body.as_bytes());
        assert_eq!(events.len(), 1, "comments and [DONE] are not events");
        assert_eq!(delta_audio(&events[0]).unwrap(), vec![0, 1, 2]);
    }

    #[test]
    fn reassembles_events_split_across_chunks() {
        let mut parser = SseParser::new();
        assert!(
            parser
                .push(b"data: {\"delta\":{\"type\":\"audio\",\"da")
                .is_empty()
        );
        assert!(parser.push(b"ta\":\"AAEC\"}}").is_empty());
        let events = parser.push(b"\n\n");
        assert_eq!(events.len(), 1);
        assert_eq!(delta_audio(&events[0]).unwrap(), vec![0, 1, 2]);
    }

    #[test]
    fn flushes_an_unterminated_trailing_event() {
        let mut parser = SseParser::new();
        assert!(
            parser
                .push(b"data: {\"delta\":{\"type\":\"audio\",\"data\":\"AAEC\"}}")
                .is_empty()
        );
        let events = parser.finish();
        assert_eq!(events.len(), 1);
        assert!(parser.finish().is_empty(), "the buffer is drained");
    }

    #[test]
    fn multi_line_data_is_joined() {
        let mut parser = SseParser::new();
        let events =
            parser.push(b"data: {\"delta\":\ndata: {\"type\":\"audio\",\"data\":\"AAEC\"}}\n\n");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["delta"]["type"], "audio");
    }

    #[test]
    fn delta_audio_accepts_type_or_mime_type() {
        let by_type = json!({"delta": {"type": "audio", "data": "AAEC"}});
        assert_eq!(delta_audio(&by_type).unwrap(), vec![0, 1, 2]);

        let by_mime = json!({"delta": {"mime_type": "audio/l16", "data": "AAEC"}});
        assert_eq!(delta_audio(&by_mime).unwrap(), vec![0, 1, 2]);

        let text = json!({"delta": {"type": "text", "text": "hello"}});
        assert!(delta_audio(&text).is_none());

        let no_data = json!({"delta": {"type": "audio"}});
        assert!(delta_audio(&no_data).is_none());

        let no_delta = json!({"event_type": "step.delta"});
        assert!(delta_audio(&no_delta).is_none());
    }

    #[test]
    fn model_output_audio_takes_the_last_block() {
        let event = json!({
            "steps": [
                {"type": "model_output", "content": [
                    {"type": "audio", "data": "AAEC"},
                    {"type": "text", "text": "ignored"}
                ]},
                {"type": "something_else", "content": [{"type": "audio", "data": "////"}]},
                {"type": "model_output", "content": [{"type": "audio", "data": "BAUG"}]}
            ]
        });
        assert_eq!(model_output_audio(&event).unwrap(), vec![4, 5, 6]);

        assert!(model_output_audio(&json!({"steps": []})).is_none());
        assert!(model_output_audio(&json!({})).is_none());
        assert!(model_output_audio(&json!({"steps": [{"type": "model_output"}]})).is_none());
    }

    #[test]
    fn base64_variants_are_accepted() {
        // Unpadded and URL-safe payloads both appear in the wild.
        assert_eq!(decode_base64("AAEC").unwrap(), vec![0, 1, 2]);
        assert_eq!(decode_base64("AAE").unwrap(), vec![0, 1]);
        assert_eq!(decode_base64("-_8").unwrap(), vec![251, 255]);
        assert_eq!(decode_base64("  AAEC  ").unwrap(), vec![0, 1, 2]);
        assert!(decode_base64("").is_none());
        assert!(decode_base64("not base64 !!").is_none());
    }
}
