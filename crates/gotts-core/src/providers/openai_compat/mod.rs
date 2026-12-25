//! OpenAI-compatible adapter — `POST {base_url}/audio/speech` (`docs/03-providers.md`
//! §5.4).
//!
//! Any server that implements OpenAI's speech endpoint (openai-edge-tts, Kokoro-FastAPI,
//! Speaches, LM Studio gateways…) works here: base URL, optional key, free-text model
//! and voice, and `pcm`/`wav`/`mp3` output. GoTTS never installs or manages the server.
//! `speed` is sent only when the user turned on "Send speed" in the card (`cfg.speed` is
//! `Some`) — many local servers reject unknown request fields.

use async_trait::async_trait;
use reqwest::StatusCode;

use crate::audio::ChunkEncoding;
use crate::error::ProviderError;
use crate::providers::speech::{self, build_body};
use crate::providers::{
    Caps, ChunkRequest, ChunkSink, ModelOption, ProviderConfig, ProviderContext,
    ProviderDescriptor, SynthEvent, Tier, TtsProvider, Voice,
};

pub const ID: &str = "openai_compat";
pub const DEFAULT_VOICE: &str = "alloy";

/// A user-configured OpenAI-compatible speech server.
pub struct OpenAiCompatProvider;

impl OpenAiCompatProvider {
    pub fn new() -> Self {
        Self
    }

    /// `pcm` | `wav` | `mp3` from settings, lowercased; anything else is a config error.
    fn requested_format(cfg: &ProviderConfig) -> Result<String, ProviderError> {
        let format = cfg
            .format
            .as_deref()
            .map(|f| f.trim().to_ascii_lowercase())
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| "pcm".to_string());
        match format.as_str() {
            "pcm" | "wav" | "mp3" => Ok(format),
            other => Err(ProviderError::Config(format!(
                "Format “{other}” is not supported — choose pcm, wav or mp3."
            ))),
        }
    }

    fn configured_voice(cfg: &ProviderConfig) -> String {
        cfg.voice
            .as_deref()
            .map(str::trim)
            .filter(|voice| !voice.is_empty())
            .unwrap_or(DEFAULT_VOICE)
            .to_string()
    }
}

impl Default for OpenAiCompatProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl TtsProvider for OpenAiCompatProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: ID.into(),
            name: "OpenAI-compatible".into(),
            tier: Tier::Byok,
            // The key is optional (local servers usually have none), so the provider is
            // usable without one. `accepts_key` still lets the card store a key.
            needs_key: false,
            caps: Caps {
                streaming: false,
                speed: true,
                max_chars: 4000,
                ..Caps::none()
            },
            note: "Any server that implements OpenAI's /audio/speech (Speaches, \
                   Kokoro-FastAPI, openai-edge-tts, LM Studio gateways…). GoTTS does not \
                   install or manage local servers."
                .into(),
            docs_url: None,
        }
    }

    fn accepts_key(&self) -> bool {
        true
    }

    fn default_voice(&self) -> &str {
        DEFAULT_VOICE
    }

    fn preferred_voice(&self, cfg: &ProviderConfig) -> String {
        Self::configured_voice(cfg)
    }

    fn models(&self) -> Vec<ModelOption> {
        // Model is free text — there is no list to pick from.
        Vec::new()
    }

    fn voices_are_bundled(&self) -> bool {
        // The "catalog" is the single voice typed in the card — derived from settings
        // on every call, so there is nothing to cache or expire.
        true
    }

    async fn voices(&self, ctx: &ProviderContext) -> Result<Vec<Voice>, ProviderError> {
        let voice = Self::configured_voice(&ctx.provider_cfg);
        Ok(vec![Voice {
            id: voice.clone(),
            name: voice,
            lang: None,
            gender: None,
            tags: vec!["custom".into()],
        }])
    }

    async fn synthesize(
        &self,
        ctx: &ProviderContext,
        req: ChunkRequest<'_>,
        sink: &dyn ChunkSink,
    ) -> Result<ChunkEncoding, ProviderError> {
        let base_url = ctx
            .provider_cfg
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .ok_or_else(|| ProviderError::Config("Set the Base URL in Providers first.".into()))?;
        let model = ctx
            .provider_cfg
            .model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .ok_or_else(|| ProviderError::Config("Set the Model in Providers first.".into()))?;
        let format = Self::requested_format(&ctx.provider_cfg)?;
        let voice = if req.voice_id.trim().is_empty() {
            Self::configured_voice(&ctx.provider_cfg)
        } else {
            req.voice_id.trim().to_string()
        };

        // "Send speed" is off unless the card turned it on (`docs/03` §5.4).
        let speed = ctx
            .provider_cfg
            .speed
            .map(|fallback| req.speed.unwrap_or(fallback));

        let url = format!("{}/audio/speech", base_url.trim_end_matches('/'));
        let body = build_body(model, req.text, &voice, &format, speed);
        let key = ctx
            .api_key
            .as_ref()
            .filter(|key| !key.is_empty())
            .map(|key| key.expose());
        let response = speech::post_speech(ctx, &url, key, &body).await?;

        if response.status().is_success() {
            let (encoding, bytes) = speech::finish_audio(response, Some(&format)).await?;
            sink.emit(SynthEvent::Meta { encoding });
            sink.emit(SynthEvent::Audio { bytes });
            return Ok(encoding);
        }

        let status = response.status().as_u16();
        let retry_after = crate::providers::http::retry_after_ms(&response);
        let body = crate::providers::http::read_error_body(response).await;
        Err(map_status(status, body, retry_after, &format))
    }
}

/// Same status mapping as the shared table, plus the one speech-endpoint rule: a 400 or
/// 404 whose body mentions `voice` means the voice id is unknown to this server.
fn map_status(
    status: u16,
    body: String,
    retry_after: Option<u64>,
    requested_format: &str,
) -> ProviderError {
    let lower = body.to_ascii_lowercase();
    if (status == 400 || status == 404) && lower.contains("voice") {
        return ProviderError::InvalidVoice(body);
    }
    // Some servers don't know `response_format=wav` — tell the user which one failed.
    if status == 400 && lower.contains("response_format") && lower.contains("mp3") {
        return ProviderError::Config(format!(
            "This server rejected response_format “{requested_format}”. Try “pcm” in Providers."
        ));
    }
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
    crate::providers::http::map_status(code, &body, retry_after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::Secret;
    use crate::providers::http as http_util;
    use crate::providers::http::mock::{self, Reply};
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

    impl CollectSink {
        fn encoding(&self) -> Option<ChunkEncoding> {
            self.events
                .lock()
                .unwrap()
                .iter()
                .find_map(|event| match event {
                    SynthEvent::Meta { encoding } => Some(*encoding),
                    _ => None,
                })
        }

        fn audio(&self) -> Vec<u8> {
            self.events
                .lock()
                .unwrap()
                .iter()
                .filter_map(|event| match event {
                    SynthEvent::Audio { bytes } => Some(bytes.to_vec()),
                    _ => None,
                })
                .flatten()
                .collect()
        }
    }

    fn context(
        base_url: Option<&str>,
        model: Option<&str>,
        voice: Option<&str>,
        format: Option<&str>,
        speed: Option<f32>,
        key: Option<&str>,
    ) -> ProviderContext {
        ProviderContext {
            http: http_util::build_client(&ProxySettings {
                mode: ProxyMode::Off,
                url: None,
            })
            .unwrap(),
            api_key: key.map(Secret::new),
            provider_cfg: ProviderConfig {
                model: model.map(str::to_string),
                base_url: base_url.map(str::to_string),
                format: format.map(str::to_string),
                voice: voice.map(str::to_string),
                speed,
            },
            proxy_url: None,
        }
    }

    fn request<'a>(text: &'a str, voice: &'a str, speed: Option<f32>) -> ChunkRequest<'a> {
        ChunkRequest {
            text,
            voice_id: voice,
            style: None,
            speed,
            pitch_hz: None,
        }
    }

    #[test]
    fn descriptor_allows_keyless_use_but_still_accepts_a_key() {
        let adapter = OpenAiCompatProvider::new();
        let d = adapter.descriptor();
        assert_eq!(d.id, "openai_compat");
        assert_eq!(d.tier, Tier::Byok);
        assert!(!d.needs_key);
        assert!(adapter.accepts_key());
        assert!(!d.caps.streaming);
        assert!(d.caps.speed);
        assert!(!d.caps.style_prompt);
        assert_eq!(d.caps.max_chars, 4000);
    }

    #[tokio::test]
    async fn voices_are_the_single_configured_voice() {
        let adapter = OpenAiCompatProvider::new();
        let ctx = context(None, None, Some("nova"), None, None, None);
        let voices = adapter.voices(&ctx).await.unwrap();
        assert_eq!(voices.len(), 1);
        assert_eq!(voices[0].id, "nova");
        assert_eq!(voices[0].tags, vec!["custom".to_string()]);

        let ctx = context(None, None, None, None, None, None);
        assert_eq!(adapter.voices(&ctx).await.unwrap()[0].id, "alloy");
        assert_eq!(adapter.preferred_voice(&ctx.provider_cfg), "alloy");
        assert_eq!(
            adapter.preferred_voice(&ProviderConfig {
                voice: Some("nova".into()),
                ..ProviderConfig::default()
            }),
            "nova"
        );
    }

    #[tokio::test]
    async fn synthesize_works_without_a_key_against_a_local_server() {
        let (server, handle) = mock::spawn(vec![Reply::audio("audio/pcm", vec![5u8; 100])], 1);
        let adapter = OpenAiCompatProvider::new();
        let sink = CollectSink::default();
        let base = format!("{}/v1/", server.url); // trailing slash is trimmed
        let ctx = context(
            Some(&base),
            Some("kokoro"),
            Some("af_bella"),
            Some("pcm"),
            None,
            None,
        );

        let encoding = adapter
            .synthesize(&ctx, request("Hello local.", "af_bella", Some(1.5)), &sink)
            .await
            .unwrap();
        handle.await.unwrap();

        assert_eq!(
            encoding,
            ChunkEncoding::Pcm16 {
                sample_rate: 24_000,
                channels: 1
            }
        );
        assert_eq!(sink.encoding(), Some(encoding));
        assert_eq!(sink.audio().len(), 100);

        let requests = server.requests();
        let req = &requests[0];
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1/audio/speech");
        assert_eq!(
            req.header("authorization"),
            None,
            "keyless server gets no header"
        );
        let body = req.json();
        assert_eq!(body["model"], "kokoro");
        assert_eq!(body["input"], "Hello local.");
        assert_eq!(body["voice"], "af_bella");
        assert_eq!(body["response_format"], "pcm");
        assert!(
            body.get("speed").is_none(),
            "speed is only sent when the card enabled it"
        );
    }

    #[tokio::test]
    async fn speed_is_sent_when_enabled_and_the_key_is_attached_when_set() {
        let (server, handle) = mock::spawn(vec![Reply::audio("audio/pcm", vec![1u8; 8])], 1);
        let adapter = OpenAiCompatProvider::new();
        let sink = CollectSink::default();
        let ctx = context(
            Some(&format!("{}/v1", server.url)),
            Some("tts-1"),
            Some("alloy"),
            Some("pcm"),
            Some(1.0),
            Some("sk-local-secret"),
        );
        adapter
            .synthesize(&ctx, request("hi", "alloy", Some(1.75)), &sink)
            .await
            .unwrap();
        handle.await.unwrap();
        let req = &server.requests()[0];
        assert_eq!(req.header("authorization"), Some("Bearer sk-local-secret"));
        assert_eq!(req.json()["speed"], 1.75);

        // No composer speed → the card's value is the fallback.
        let (server, handle) = mock::spawn(vec![Reply::audio("audio/pcm", vec![1u8; 8])], 1);
        let ctx = context(
            Some(&format!("{}/v1", server.url)),
            Some("tts-1"),
            Some("alloy"),
            Some("pcm"),
            Some(1.0),
            None,
        );
        adapter
            .synthesize(&ctx, request("hi", "alloy", None), &sink)
            .await
            .unwrap();
        handle.await.unwrap();
        assert_eq!(server.requests()[0].json()["speed"], 1.0);
    }

    #[tokio::test]
    async fn mp3_and_wav_formats_are_honoured() {
        let (server, handle) = mock::spawn(vec![Reply::audio("audio/mpeg", vec![0xFFu8; 64])], 1);
        let adapter = OpenAiCompatProvider::new();
        let sink = CollectSink::default();
        let ctx = context(
            Some(&format!("{}/v1", server.url)),
            Some("tts-1"),
            Some("alloy"),
            Some("mp3"),
            None,
            None,
        );
        let encoding = adapter
            .synthesize(&ctx, request("hi", "alloy", None), &sink)
            .await
            .unwrap();
        handle.await.unwrap();
        assert_eq!(encoding, ChunkEncoding::Mp3);
        assert_eq!(server.requests()[0].json()["response_format"], "mp3");
        assert_eq!(sink.audio().len(), 64);
    }

    #[tokio::test]
    async fn server_errors_are_mapped_for_voice_and_status() {
        let adapter = OpenAiCompatProvider::new();
        let sink = CollectSink::default();

        // 404 + "voice" → InvalidVoice
        let (server, handle) = mock::spawn(vec![Reply::text(404, "voice not found")], 1);
        let ctx = context(
            Some(&format!("{}/v1", server.url)),
            Some("m"),
            Some("alloy"),
            Some("pcm"),
            None,
            None,
        );
        let err = adapter
            .synthesize(&ctx, request("hi", "ghost", None), &sink)
            .await
            .unwrap_err();
        handle.await.unwrap();
        assert!(matches!(err, ProviderError::InvalidVoice(_)), "{err:?}");

        // 500 → Upstream
        let (server, handle) = mock::spawn(vec![Reply::text(500, "boom")], 1);
        let ctx = context(
            Some(&format!("{}/v1", server.url)),
            Some("m"),
            Some("alloy"),
            Some("pcm"),
            None,
            None,
        );
        let err = adapter
            .synthesize(&ctx, request("hi", "alloy", None), &sink)
            .await
            .unwrap_err();
        handle.await.unwrap();
        assert!(
            matches!(err, ProviderError::Upstream { status: 500, .. }),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn missing_base_url_or_model_is_a_config_error() {
        let adapter = OpenAiCompatProvider::new();
        let sink = CollectSink::default();
        let err = adapter
            .synthesize(
                &context(None, Some("m"), None, None, None, None),
                request("hi", "alloy", None),
                &sink,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, ProviderError::Config(_)), "{err:?}");
        let err = adapter
            .synthesize(
                &context(Some("http://127.0.0.1:9/v1"), None, None, None, None, None),
                request("hi", "alloy", None),
                &sink,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, ProviderError::Config(_)), "{err:?}");
    }

    #[test]
    fn unknown_format_is_a_config_error() {
        let err = OpenAiCompatProvider::requested_format(&ProviderConfig {
            format: Some("ogg".into()),
            ..ProviderConfig::default()
        })
        .unwrap_err();
        assert!(matches!(err, ProviderError::Config(_)), "{err:?}");
        assert_eq!(
            OpenAiCompatProvider::requested_format(&ProviderConfig::default()).unwrap(),
            "pcm"
        );
    }
}
