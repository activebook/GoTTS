//! Google Gemini TTS adapter — BYOK, Interactions API, headerless PCM
//! (`docs/03-providers.md` §5.2).
//!
//! Only the Interactions API with the 3.8 TTS models is supported (ADR-008). Style
//! instructions travel in `annotations[].speech_metadata.style` and never inside the
//! transcript text.

mod sse;

use std::sync::OnceLock;

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use specta::Type;

use crate::audio::ChunkEncoding;
use crate::error::ProviderError;
use crate::providers::http;
use crate::providers::{
    Caps, ChunkRequest, ChunkSink, ModelOption, ProviderContext, ProviderDescriptor, SynthEvent,
    Tier, TtsProvider, Voice,
};

const VOICES_MANIFEST: &str = include_str!("../../../manifests/gemini_voices.json");
const MODELS_MANIFEST: &str = include_str!("../../../manifests/gemini_models.json");
const ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta/interactions";
/// `audio/l16` at 24 kHz mono — what we always request, so the bytes are headerless PCM.
const SAMPLE_RATE: u32 = 24_000;

/// One selectable Gemini model.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GeminiModel {
    pub id: String,
    pub name: String,
    pub note: String,
}

#[derive(Debug, Deserialize)]
struct VoicesManifest {
    voices: Vec<ManifestVoice>,
}

#[derive(Debug, Deserialize)]
struct ManifestVoice {
    id: String,
    #[serde(default)]
    tag: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ModelsManifest {
    default: String,
    models: Vec<GeminiModel>,
}

fn models_manifest() -> &'static ModelsManifest {
    static MANIFEST: OnceLock<ModelsManifest> = OnceLock::new();
    MANIFEST.get_or_init(|| {
        serde_json::from_str(MODELS_MANIFEST).expect("bundled gemini_models.json is valid")
    })
}

fn voices_manifest() -> &'static VoicesManifest {
    static MANIFEST: OnceLock<VoicesManifest> = OnceLock::new();
    MANIFEST.get_or_init(|| {
        serde_json::from_str(VOICES_MANIFEST).expect("bundled gemini_voices.json is valid")
    })
}

/// The models the UI may offer, in manifest order.
pub fn models() -> Vec<GeminiModel> {
    models_manifest().models.clone()
}

/// The model used when settings carry none.
pub fn default_model() -> String {
    models_manifest().default.clone()
}

/// Google Gemini TTS — bring your own AI Studio key.
pub struct GeminiProvider;

impl GeminiProvider {
    pub const ID: &'static str = "gemini";
    pub const DEFAULT_VOICE: &'static str = "Kore";

    pub fn new() -> Self {
        Self
    }
}

impl Default for GeminiProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl TtsProvider for GeminiProvider {
    fn default_voice(&self) -> &str {
        Self::DEFAULT_VOICE
    }

    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: Self::ID.into(),
            name: "Google Gemini".into(),
            tier: Tier::Byok,
            needs_key: true,
            caps: Caps {
                streaming: true,
                style_prompt: true,
                max_chars: 4000,
                ..Caps::none()
            },
            note: "Needs a free AI Studio key. Google may use free-tier prompts and audio to \
                   improve its products, and rate limits are strict."
                .into(),
            docs_url: Some("https://aistudio.google.com/welcome".into()),
        }
    }

    async fn voices(&self, _ctx: &ProviderContext) -> Result<Vec<Voice>, ProviderError> {
        // Prebuilt manifest — the voice library endpoint is a P5 extra.
        Ok(voices_manifest()
            .voices
            .iter()
            .map(|voice| Voice {
                id: voice.id.clone(),
                name: voice.id.clone(),
                lang: None,
                gender: None,
                tags: voice.tag.clone().into_iter().collect(),
            })
            .collect())
    }

    /// The list is compiled into the binary, so a cache file could only ever shadow a newer
    /// manifest (`docs/03-providers.md` §6).
    fn voices_are_bundled(&self) -> bool {
        true
    }

    fn models(&self) -> Vec<ModelOption> {
        models()
            .into_iter()
            .map(|model| ModelOption {
                id: model.id,
                name: model.name,
                note: model.note,
            })
            .collect()
    }

    async fn synthesize(
        &self,
        ctx: &ProviderContext,
        req: ChunkRequest<'_>,
        sink: &dyn ChunkSink,
    ) -> Result<ChunkEncoding, ProviderError> {
        let key = ctx
            .api_key
            .as_ref()
            .filter(|key| !key.is_empty())
            .ok_or(ProviderError::MissingKey)?;

        let model = ctx
            .provider_cfg
            .model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .map(str::to_string)
            .unwrap_or_else(default_model);

        let encoding = ChunkEncoding::Pcm16 {
            sample_rate: SAMPLE_RATE,
            channels: 1,
        };
        // The engine builds its assembler from this, so it must come before any audio.
        sink.emit(SynthEvent::Meta { encoding });

        let response = ctx
            .http
            .post(ENDPOINT)
            .header("x-goog-api-key", key.expose())
            .header("content-type", "application/json")
            .header("accept", "text/event-stream")
            .json(&build_body(&model, &req))
            .send()
            .await
            .map_err(|err| http::network_error(&err))?;

        if !response.status().is_success() {
            let status = response.status().as_u16();
            let retry_after = http::retry_after_ms(&response);
            let body = http::read_error_body(response).await;
            return Err(map_status(status, body, retry_after));
        }

        let is_sse = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.to_ascii_lowercase().contains("text/event-stream"));

        let mut emitted = 0u64;
        let mut fallback: Option<Vec<u8>> = None;

        if is_sse {
            let mut parser = sse::SseParser::new();
            let mut stream = response.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|err| http::network_error(&err))?;
                for event in parser.push(&chunk) {
                    if let Some(bytes) = sse::delta_audio(&event) {
                        emitted += bytes.len() as u64;
                        sink.emit(SynthEvent::Audio {
                            bytes: Bytes::from(bytes),
                        });
                    }
                    if let Some(bytes) = sse::model_output_audio(&event) {
                        fallback = Some(bytes);
                    }
                }
            }
            for event in parser.finish() {
                if let Some(bytes) = sse::delta_audio(&event) {
                    emitted += bytes.len() as u64;
                    sink.emit(SynthEvent::Audio {
                        bytes: Bytes::from(bytes),
                    });
                }
                if let Some(bytes) = sse::model_output_audio(&event) {
                    fallback = Some(bytes);
                }
            }
        } else {
            // Unary response (or a proxy that buffered the stream): one JSON document.
            let body = response
                .text()
                .await
                .map_err(|err| http::network_error(&err))?;
            let value: Value =
                serde_json::from_str(&body).map_err(|err| ProviderError::Upstream {
                    status: 200,
                    body: format!("Gemini response is not JSON: {err}"),
                })?;
            fallback = sse::model_output_audio(&value);
        }

        // Deltas win; the final block is only used when the server sent no deltas at all.
        if emitted == 0
            && let Some(bytes) = fallback
        {
            sink.emit(SynthEvent::Audio {
                bytes: Bytes::from(bytes),
            });
        }

        Ok(encoding)
    }
}

/// The Interactions API request body.
///
/// `style` is an annotation, never part of `text` — the text is a verbatim transcript.
fn build_body(model: &str, req: &ChunkRequest<'_>) -> Value {
    let mut text = json!({ "type": "text", "text": req.text });
    if let Some(style) = req.style.map(str::trim).filter(|style| !style.is_empty()) {
        text["annotations"] = json!([{ "type": "speech_metadata", "style": style }]);
    }

    json!({
        "model": model,
        "input": [{ "type": "user_input", "content": [text] }],
        "response_format": {
            "type": "audio",
            "mime_type": "audio/l16",
            "sample_rate": SAMPLE_RATE
        },
        "generation_config": { "speech_config": [{ "voice": req.voice_id }] },
        "stream": true
    })
}

/// Status → adapter error, with the one Gemini-specific rule: a 400 that mentions a voice
/// means the voice id is wrong, not that the request was malformed.
fn map_status(status: u16, body: String, retry_after: Option<u64>) -> ProviderError {
    if status == 400 && body.to_ascii_lowercase().contains("voice") {
        return ProviderError::InvalidVoice(body);
    }
    ProviderError::from_status(status, body, retry_after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::ProviderConfig;
    use crate::settings::{ProxyMode, ProxySettings};
    use std::sync::Mutex;

    #[derive(Default)]
    struct CollectSink {
        events: Mutex<Vec<SynthEvent>>,
    }

    impl ChunkSink for CollectSink {
        fn emit(&self, event: SynthEvent) {
            self.events.lock().unwrap().push(event);
        }
    }

    fn context(api_key: Option<&str>) -> ProviderContext {
        ProviderContext {
            http: http::build_client(&ProxySettings {
                mode: ProxyMode::Off,
                url: None,
            })
            .unwrap(),
            api_key: api_key.map(crate::providers::Secret::new),
            provider_cfg: ProviderConfig::default(),
            proxy_url: None,
        }
    }

    #[test]
    fn descriptor_matches_the_documented_capabilities() {
        let descriptor = GeminiProvider::new().descriptor();
        assert_eq!(descriptor.id, "gemini");
        assert_eq!(descriptor.tier, Tier::Byok);
        assert!(descriptor.needs_key);
        assert!(descriptor.caps.streaming);
        assert!(descriptor.caps.style_prompt);
        assert!(!descriptor.caps.speed);
        assert!(!descriptor.caps.pitch);
        assert!(!descriptor.caps.word_timings);
        assert_eq!(descriptor.caps.max_chars, 4000);
    }

    #[test]
    fn the_manifests_parse() {
        let models = models();
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gemini-3.8-flash-tts");
        assert_eq!(default_model(), "gemini-3.8-flash-tts");
        assert!(
            models
                .iter()
                .all(|model| !model.id.is_empty() && !model.name.is_empty()),
            "every model needs an id and a label"
        );

        let voices = voices_manifest();
        assert_eq!(voices.voices.len(), 30);
        assert!(voices.voices.iter().any(|voice| voice.id == "Kore"));
        assert!(
            voices
                .voices
                .iter()
                .all(|voice| !voice.id.is_empty() && voice.tag.is_some()),
            "every bundled voice has an id and a style tag"
        );
    }

    #[tokio::test]
    async fn voices_come_from_the_manifest() {
        let voices = GeminiProvider::new().voices(&context(None)).await.unwrap();
        assert_eq!(voices.len(), 30);
        let kore = voices.iter().find(|voice| voice.id == "Kore").unwrap();
        assert_eq!(kore.name, "Kore");
        assert_eq!(kore.lang, None, "prebuilt voices are multilingual");
        assert_eq!(kore.tags, ["Firm"]);
    }

    #[tokio::test]
    async fn a_missing_key_fails_before_any_request() {
        let sink = CollectSink::default();
        let err = GeminiProvider::new()
            .synthesize(
                &context(None),
                ChunkRequest {
                    text: "Hello from GoTTS.",
                    voice_id: "Kore",
                    style: None,
                    speed: None,
                    pitch_hz: None,
                },
                &sink,
            )
            .await
            .unwrap_err();

        assert!(matches!(err, ProviderError::MissingKey));
        assert!(!err.is_retryable());
        assert!(
            sink.events.lock().unwrap().is_empty(),
            "no events, no network"
        );
    }

    #[test]
    fn style_travels_as_an_annotation_not_as_text() {
        let body = build_body(
            "gemini-3.8-flash-tts",
            &ChunkRequest {
                text: "Have a wonderful day!",
                voice_id: "Kore",
                style: Some("cheerful and friendly"),
                speed: None,
                pitch_hz: None,
            },
        );

        assert_eq!(body["model"], "gemini-3.8-flash-tts");
        assert_eq!(body["stream"], true);
        assert_eq!(body["response_format"]["mime_type"], "audio/l16");
        assert_eq!(body["response_format"]["sample_rate"], 24_000);
        assert_eq!(
            body["generation_config"]["speech_config"][0]["voice"],
            "Kore"
        );

        let part = &body["input"][0]["content"][0];
        assert_eq!(part["type"], "text");
        assert_eq!(part["text"], "Have a wonderful day!");
        assert_eq!(part["annotations"][0]["type"], "speech_metadata");
        assert_eq!(part["annotations"][0]["style"], "cheerful and friendly");
    }

    #[test]
    fn an_empty_style_omits_the_annotations() {
        for style in [None, Some(""), Some("   ")] {
            let body = build_body(
                "gemini-3.8-flash-lite-tts",
                &ChunkRequest {
                    text: "Hi.",
                    voice_id: "Puck",
                    style,
                    speed: None,
                    pitch_hz: None,
                },
            );
            let part = &body["input"][0]["content"][0];
            assert!(
                part.get("annotations").is_none(),
                "no empty style annotation for {style:?}"
            );
            assert_eq!(part["text"], "Hi.");
        }
    }

    #[test]
    fn a_400_about_a_voice_is_an_invalid_voice() {
        let err = map_status(400, "Invalid voice: Nope".into(), None);
        assert!(matches!(err, ProviderError::InvalidVoice(_)));
        assert!(!err.is_retryable());

        assert!(matches!(
            map_status(400, "malformed request".into(), None),
            ProviderError::Upstream { status: 400, .. }
        ));
        assert!(matches!(
            map_status(401, String::new(), None),
            ProviderError::Auth
        ));
        assert!(matches!(
            map_status(429, String::new(), Some(2000)),
            ProviderError::RateLimited {
                retry_after_ms: Some(2000)
            }
        ));
    }
}
