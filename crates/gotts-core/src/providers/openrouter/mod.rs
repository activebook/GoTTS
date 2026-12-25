//! OpenRouter adapter — BYOK, `POST /api/v1/audio/speech`, one pinned free model at a
//! time (`docs/03-providers.md` §5.3).
//!
//! OpenRouter has no fixed voice catalog: each speech model declares its own
//! `supported_voices`, and which models are free rotates. The adapter therefore reads
//! the pinned model's voices from the discovery cache (`discovery.rs`) and sends
//! `response_format: "pcm"`; the response's `Content-Type` decides whether the bytes are
//! raw PCM, a RIFF/WAVE container to strip, or MP3.

pub mod discovery;

use async_trait::async_trait;
use reqwest::StatusCode;

use crate::audio::ChunkEncoding;
use crate::error::ProviderError;
use crate::providers::speech::{self, build_body};
use crate::providers::{
    Caps, ChunkRequest, ChunkSink, ModelOption, ProviderConfig, ProviderContext,
    ProviderDescriptor, SynthEvent, Tier, TtsProvider, Voice,
};

pub use discovery::{
    FreeModel, FreeModelsResult, OpenRouterCache, OpenRouterCacheStore, PinnedInfo, PinnedState,
    SharedOpenRouterCache,
};

pub const ID: &str = "openrouter";
/// Speech endpoint (`docs/03` §5.3).
pub const SPEECH_URL: &str = "https://openrouter.ai/api/v1/audio/speech";

/// OpenRouter — one key, many models; free models are discovered, not hardcoded.
pub struct OpenRouterProvider {
    cache: SharedOpenRouterCache,
    /// Overridable in tests to point at a loopback mock server.
    endpoint: String,
}

impl OpenRouterProvider {
    pub fn new(cache: SharedOpenRouterCache) -> Self {
        Self {
            cache,
            endpoint: SPEECH_URL.to_string(),
        }
    }

    #[cfg(test)]
    fn with_endpoint(cache: SharedOpenRouterCache, endpoint: impl Into<String>) -> Self {
        Self {
            cache,
            endpoint: endpoint.into(),
        }
    }

    pub fn cache(&self) -> &SharedOpenRouterCache {
        &self.cache
    }

    /// Voices of the pinned model, straight from the discovery cache. Empty when nothing
    /// is pinned or the pin is not in the cache (the picker falls back to the free list).
    fn pinned_voices(&self, cfg: &ProviderConfig) -> Vec<Voice> {
        let Some(model_id) = cfg
            .model
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        else {
            return Vec::new();
        };
        let Some(cache) = self.cache.load() else {
            return Vec::new();
        };
        let Some(model) = cache.free.iter().find(|model| model.id == model_id) else {
            return Vec::new();
        };
        model
            .voices
            .iter()
            .map(|voice| Voice {
                id: voice.clone(),
                name: voice.clone(),
                lang: guess_lang(voice),
                gender: None,
                tags: vec!["free".to_string(), model.id.clone()],
            })
            .collect()
    }
}

/// Best-effort locale from a voice id (`en-US-News` → `en-US`), `None` when the id is
/// just a name (`alloy`, `nadine`).
fn guess_lang(voice_id: &str) -> Option<String> {
    let mut parts = voice_id.split(['-', '_']);
    let lang = parts.next()?;
    let region = parts.next()?;
    let is_lang = lang.len() == 2 && lang.chars().all(|c| c.is_ascii_lowercase());
    let is_region = region.len() == 2 && region.chars().all(|c| c.is_ascii_uppercase());
    if is_lang && is_region {
        Some(format!("{lang}-{region}"))
    } else {
        None
    }
}

#[async_trait]
impl TtsProvider for OpenRouterProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: ID.into(),
            name: "OpenRouter".into(),
            tier: Tier::Byok,
            needs_key: true,
            caps: Caps {
                // Non-streaming JSON/audio response; whole clip arrives in one body.
                streaming: false,
                // Speed is forwarded best-effort: a model that rejects the field is
                // remembered and the request retried without it.
                speed: true,
                max_chars: 4000,
                ..Caps::none()
            },
            note: "One key for many models. The Top 5 free TTS models are discovered live — \
                   free models rotate, so pin one below."
                .into(),
            docs_url: Some("https://openrouter.ai/settings/keys".into()),
        }
    }

    fn default_voice(&self) -> &str {
        // No static default: the voices belong to whichever model is pinned.
        ""
    }

    fn preferred_voice(&self, cfg: &ProviderConfig) -> String {
        self.pinned_voices(cfg)
            .into_iter()
            .next()
            .map(|voice| voice.id)
            .unwrap_or_default()
    }

    fn voices_ttl_ms(&self) -> i64 {
        discovery::TTL_MS
    }

    fn models(&self) -> Vec<ModelOption> {
        // Model choice is the Top-5 free panel, not a static select.
        Vec::new()
    }

    async fn voices(&self, ctx: &ProviderContext) -> Result<Vec<Voice>, ProviderError> {
        Ok(self.pinned_voices(&ctx.provider_cfg))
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
            .ok_or_else(|| {
                ProviderError::Config("Pick a free OpenRouter model in Providers first.".into())
            })?;
        let voice = req.voice_id.trim();
        if voice.is_empty() {
            return Err(ProviderError::InvalidVoice("no voice selected".into()));
        }

        let speed = req.speed.filter(|_| speech::speed_supported(model));
        let body = build_body(model, req.text, voice, "pcm", speed);
        let response = speech::post_speech(ctx, &self.endpoint, Some(key.expose()), &body).await?;
        if response.status().is_success() {
            let (encoding, bytes) = speech::finish_audio(response, Some("pcm")).await?;
            sink.emit(SynthEvent::Meta { encoding });
            sink.emit(SynthEvent::Audio { bytes });
            return Ok(encoding);
        }
        let status = response.status().as_u16();
        let retry_after = crate::providers::http::retry_after_ms(&response);
        let error_body = crate::providers::http::read_error_body(response).await;

        // Some models reject the `speed` field outright. Drop it, remember, retry once.
        if status == 400 && speed.is_some() && speech::body_rejects_speed(&error_body) {
            tracing::info!(
                model,
                "OpenRouter model rejected speed; retrying without it"
            );
            speech::remember_speed_unsupported(model);
            let retry_body = build_body(model, req.text, voice, "pcm", None);
            let retry =
                speech::post_speech(ctx, &self.endpoint, Some(key.expose()), &retry_body).await?;
            if retry.status().is_success() {
                let (encoding, bytes) = speech::finish_audio(retry, Some("pcm")).await?;
                sink.emit(SynthEvent::Meta { encoding });
                sink.emit(SynthEvent::Audio { bytes });
                return Ok(encoding);
            }
            let retry_status = retry.status().as_u16();
            let retry_after = crate::providers::http::retry_after_ms(&retry);
            let retry_body = crate::providers::http::read_error_body(retry).await;
            return Err(map_speech_status(retry_status, retry_body, retry_after));
        }

        Err(map_speech_status(status, error_body, retry_after))
    }
}

/// Status → adapter error with the OpenRouter-specific rules (`docs/03` §5.3):
/// a 400 mentioning `voice` is an invalid voice; a 400/404 saying the model does not
/// exist means the free list rotated (the user should Refresh in Providers); 402 is
/// out of credits; 429 honors `Retry-After`.
pub(crate) fn map_speech_status(
    status: u16,
    body: String,
    retry_after: Option<u64>,
) -> ProviderError {
    let lower = body.to_ascii_lowercase();
    if status == 400 || status == 404 {
        if lower.contains("voice") {
            return ProviderError::InvalidVoice(body);
        }
        let model_missing = lower.contains("does not exist")
            || lower.contains("not found")
            || (lower.contains("model") && lower.contains("invalid"));
        if model_missing {
            return ProviderError::Unsupported(
                "the free model list may have changed — Refresh in Providers.".into(),
            );
        }
    }
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
    crate::providers::http::map_status(code, &body, retry_after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::Secret;
    use crate::providers::http::mock::{self, Reply};
    use crate::providers::http::{self as http_util};
    use crate::settings::{ProxyMode, ProxySettings};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_MODEL: AtomicU64 = AtomicU64::new(0);

    /// Every test gets its own model id so the global speed-support memo never leaks.
    fn unique_model(prefix: &str) -> String {
        format!("{prefix}-{}", NEXT_MODEL.fetch_add(1, Ordering::SeqCst))
    }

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

        fn meta_precedes_audio(&self) -> bool {
            matches!(
                self.events.lock().unwrap().first(),
                Some(SynthEvent::Meta { .. })
            )
        }
    }

    fn store() -> SharedOpenRouterCache {
        std::sync::Arc::new(OpenRouterCacheStore::with_base_url(
            std::env::temp_dir().join(format!(
                "gotts-or-test-{}.json",
                NEXT_MODEL.fetch_add(1, Ordering::SeqCst)
            )),
            "http://127.0.0.1:9/models",
        ))
    }

    fn cache_with(model: &str, voices: &[&str]) -> OpenRouterCache {
        OpenRouterCache {
            fetched_at: 1,
            free: vec![FreeModel {
                id: model.into(),
                name: format!("Model {model}"),
                created: 10,
                voices: voices.iter().map(|v| v.to_string()).collect(),
            }],
            top5: vec![model.into()],
        }
    }

    fn context(model: Option<&str>, key: Option<&str>, base_url: Option<&str>) -> ProviderContext {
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
                ..ProviderConfig::default()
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
    fn descriptor_declares_the_documented_capabilities() {
        let adapter = OpenRouterProvider::new(store());
        let d = adapter.descriptor();
        assert_eq!(d.id, "openrouter");
        assert_eq!(d.tier, Tier::Byok);
        assert!(d.needs_key);
        assert!(!d.caps.streaming);
        assert!(d.caps.speed);
        assert!(!d.caps.style_prompt);
        assert!(!d.caps.pitch);
        assert!(!d.caps.word_timings);
        assert_eq!(d.caps.max_chars, 4000);
        assert!(d.docs_url.is_some());
    }

    #[tokio::test]
    async fn voices_come_from_the_pinned_model_in_the_cache() {
        let cache = store();
        let model = unique_model("acme/voices");
        cache.seed_memory(cache_with(&model, &["en-US-News", "nadine", "gamma-two"]));
        let adapter = OpenRouterProvider::new(cache);

        let voices = adapter
            .voices(&context(Some(&model), None, None))
            .await
            .unwrap();
        let ids: Vec<&str> = voices.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, vec!["en-US-News", "nadine", "gamma-two"]);
        assert_eq!(voices[0].lang.as_deref(), Some("en-US"));
        assert_eq!(voices[1].lang, None);
        assert_eq!(voices[0].tags[0], "free");
        assert_eq!(voices[0].tags[1], model);
        assert_eq!(
            adapter.preferred_voice(&ProviderConfig {
                model: Some(model.clone()),
                ..ProviderConfig::default()
            }),
            "en-US-News"
        );
    }

    #[tokio::test]
    async fn voices_are_empty_without_a_pin_or_when_the_pin_is_missing() {
        let cache = store();
        cache.seed_memory(cache_with("acme/present", &["a"]));
        let adapter = OpenRouterProvider::new(cache);
        assert!(
            adapter
                .voices(&context(None, None, None))
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            adapter
                .voices(&context(Some("acme/gone"), None, None))
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(adapter.preferred_voice(&ProviderConfig::default()), "");
    }

    #[tokio::test]
    async fn synthesize_posts_to_audio_speech_and_emits_meta_then_audio() {
        let model = unique_model("acme/speak");
        let (server, handle) = mock::spawn(
            vec![Reply::audio(
                "audio/pcm;rate=24000;channels=1",
                vec![7u8; 640],
            )],
            1,
        );
        let adapter =
            OpenRouterProvider::with_endpoint(store(), format!("{}/audio/speech", server.url));
        let sink = CollectSink::default();
        let ctx = context(Some(&model), Some("sk-or-test"), None);

        let encoding = adapter
            .synthesize(&ctx, request("Hello there.", "aurora", Some(1.25)), &sink)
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
        assert!(sink.meta_precedes_audio());
        assert_eq!(sink.audio().len(), 640);

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        let req = &requests[0];
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/audio/speech");
        assert_eq!(req.header("authorization"), Some("Bearer sk-or-test"));
        let body = req.json();
        assert_eq!(body["model"], model.as_str());
        assert_eq!(body["input"], "Hello there.");
        assert_eq!(body["voice"], "aurora");
        assert_eq!(body["response_format"], "pcm");
        assert_eq!(body["speed"], 1.25);
    }

    #[tokio::test]
    async fn wav_content_type_is_stripped_before_it_reaches_the_sink() {
        let model = unique_model("acme/wav");
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&0u32.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&16_000u32.to_le_bytes());
        wav.extend_from_slice(&32_000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&4u32.to_le_bytes());
        wav.extend_from_slice(&[1, 2, 3, 4]);
        let (server, handle) = mock::spawn(vec![Reply::audio("audio/wav", wav)], 1);
        let adapter =
            OpenRouterProvider::with_endpoint(store(), format!("{}/audio/speech", server.url));
        let sink = CollectSink::default();

        let encoding = adapter
            .synthesize(
                &context(Some(&model), Some("k"), None),
                request("hi", "v", None),
                &sink,
            )
            .await
            .unwrap();
        handle.await.unwrap();
        assert_eq!(
            encoding,
            ChunkEncoding::Pcm16 {
                sample_rate: 16_000,
                channels: 1
            }
        );
        assert_eq!(sink.audio(), vec![1, 2, 3, 4]);
    }

    #[tokio::test]
    async fn speed_rejection_retries_once_without_speed_and_is_remembered() {
        let model = unique_model("acme/nospeed");
        let (server, handle) = mock::spawn(
            vec![
                Reply::text(
                    400,
                    "{\"error\":{\"message\":\"speed is not supported for this model\"}}",
                ),
                Reply::audio("audio/pcm", vec![9u8; 32]),
            ],
            2,
        );
        let adapter =
            OpenRouterProvider::with_endpoint(store(), format!("{}/audio/speech", server.url));
        let sink = CollectSink::default();
        let ctx = context(Some(&model), Some("k"), None);
        adapter
            .synthesize(&ctx, request("hello", "v", Some(1.5)), &sink)
            .await
            .unwrap();
        handle.await.unwrap();

        let requests = server.requests();
        assert_eq!(requests.len(), 2, "one retry");
        assert_eq!(requests[0].json()["speed"], 1.5);
        assert!(requests[1].json().get("speed").is_none());
        assert_eq!(sink.audio().len(), 32);
        assert!(!speech::speed_supported(&model), "the model is remembered");
        speech::forget_speed_unsupported(&model);
    }

    #[tokio::test]
    async fn speed_is_not_sent_at_all_once_a_model_is_known_to_reject_it() {
        let model = unique_model("acme/known-nospeed");
        speech::remember_speed_unsupported(&model);
        let (server, handle) = mock::spawn(vec![Reply::audio("audio/pcm", vec![1u8; 8])], 1);
        let adapter =
            OpenRouterProvider::with_endpoint(store(), format!("{}/audio/speech", server.url));
        let sink = CollectSink::default();
        adapter
            .synthesize(
                &context(Some(&model), Some("k"), None),
                request("hi", "v", Some(2.0)),
                &sink,
            )
            .await
            .unwrap();
        handle.await.unwrap();
        assert!(server.requests()[0].json().get("speed").is_none());
        speech::forget_speed_unsupported(&model);
    }

    #[tokio::test]
    async fn missing_model_error_points_the_user_at_refresh() {
        let model = unique_model("acme/rotated");
        let (server, handle) = mock::spawn(
            vec![Reply::json(
                400,
                &serde_json::json!({"error": {"message": "Model acme/rotated does not exist"}}),
            )],
            1,
        );
        let adapter =
            OpenRouterProvider::with_endpoint(store(), format!("{}/audio/speech", server.url));
        let sink = CollectSink::default();
        let err = adapter
            .synthesize(
                &context(Some(&model), Some("k"), None),
                request("hi", "v", None),
                &sink,
            )
            .await
            .unwrap_err();
        handle.await.unwrap();
        match err {
            ProviderError::Unsupported(what) => {
                assert!(what.contains("may have changed"), "{what}");
                assert!(what.contains("Refresh in Providers"), "{what}");
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn status_rules_cover_voice_quota_rate_limit_and_bad_key() {
        // 400 mentioning voice → InvalidVoice
        let (server, handle) = mock::spawn(vec![Reply::text(400, "Invalid voice: nope")], 1);
        let adapter =
            OpenRouterProvider::with_endpoint(store(), format!("{}/audio/speech", server.url));
        let sink = CollectSink::default();
        let err = adapter
            .synthesize(
                &context(Some("m1"), Some("k"), None),
                request("hi", "nope", None),
                &sink,
            )
            .await
            .unwrap_err();
        handle.await.unwrap();
        assert!(matches!(err, ProviderError::InvalidVoice(_)), "{err:?}");

        // 402 → Quota
        let (server, handle) = mock::spawn(vec![Reply::text(402, "Insufficient credits")], 1);
        let adapter =
            OpenRouterProvider::with_endpoint(store(), format!("{}/audio/speech", server.url));
        let err = adapter
            .synthesize(
                &context(Some("m2"), Some("k"), None),
                request("hi", "v", None),
                &sink,
            )
            .await
            .unwrap_err();
        handle.await.unwrap();
        assert!(matches!(err, ProviderError::Quota), "{err:?}");

        // 429 → RateLimited
        let (server, handle) = mock::spawn(vec![Reply::text(429, "slow down")], 1);
        let adapter =
            OpenRouterProvider::with_endpoint(store(), format!("{}/audio/speech", server.url));
        let err = adapter
            .synthesize(
                &context(Some("m3"), Some("k"), None),
                request("hi", "v", None),
                &sink,
            )
            .await
            .unwrap_err();
        handle.await.unwrap();
        assert!(
            matches!(
                err,
                ProviderError::RateLimited {
                    retry_after_ms: None
                }
            ),
            "{err:?}"
        );

        // 401 → Auth
        let (server, handle) = mock::spawn(vec![Reply::text(401, "bad key")], 1);
        let adapter =
            OpenRouterProvider::with_endpoint(store(), format!("{}/audio/speech", server.url));
        let err = adapter
            .synthesize(
                &context(Some("m4"), Some("k"), None),
                request("hi", "v", None),
                &sink,
            )
            .await
            .unwrap_err();
        handle.await.unwrap();
        assert!(matches!(err, ProviderError::Auth), "{err:?}");
    }

    #[tokio::test]
    async fn missing_key_pin_and_voice_are_rejected_before_any_request() {
        let (server, _handle) = mock::spawn(vec![Reply::text(500, "unused")], 0);
        let adapter =
            OpenRouterProvider::with_endpoint(store(), format!("{}/audio/speech", server.url));
        let sink = CollectSink::default();

        let err = adapter
            .synthesize(
                &context(Some("m"), None, None),
                request("hi", "v", None),
                &sink,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, ProviderError::MissingKey), "{err:?}");

        let err = adapter
            .synthesize(
                &context(None, Some("k"), None),
                request("hi", "v", None),
                &sink,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, ProviderError::Config(_)), "{err:?}");

        let err = adapter
            .synthesize(
                &context(Some("m"), Some("k"), None),
                request("hi", "  ", None),
                &sink,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, ProviderError::InvalidVoice(_)), "{err:?}");
        assert!(server.requests().is_empty());
    }

    #[test]
    fn guess_lang_reads_locale_prefixes_only() {
        assert_eq!(guess_lang("en-US-News").as_deref(), Some("en-US"));
        assert_eq!(guess_lang("pt_BR").as_deref(), Some("pt-BR"));
        assert_eq!(guess_lang("alloy"), None);
        assert_eq!(guess_lang("af_bella"), None);
        assert_eq!(guess_lang("en-paul"), None);
    }
}
