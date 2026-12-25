//! The application service (`docs/02-architecture.md` §4).
//!
//! [`AppService`] owns every long-lived piece of state — paths, database, settings,
//! secrets, provider registry, voice cache and the single job slot — and exposes the
//! operations the shell turns into IPC commands. The shell stays a wiring layer: no
//! policy, no provider knowledge, no file layout.
//!
//! Blocking work (SQLite, keychain, file I/O) is moved onto `spawn_blocking` **here**, so
//! a command never has to know which calls block (`docs/02` §7).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use base64::Engine as _;
use serde::Serialize;
use specta::Type;

use crate::audio::ChunkEncoding;
use crate::engine::{Job, JobManager, JobSink, Pacer, SynthArgs};
use crate::error::{AppError, ErrorCode, ProviderError};
use crate::now_ms;
use crate::paths::AppPaths;
use crate::providers::http;
use crate::providers::openrouter;
use crate::providers::openrouter::discovery::{
    self, FreeModelsResult, OpenRouterCache, SharedOpenRouterCache, TOP_N,
};
use crate::providers::{
    Caps, ChunkRequest, ChunkSink, ModelOption, ProviderConfig, ProviderContext, ProviderRegistry,
    Secret, SynthEvent, Tier, TtsProvider,
};
use crate::secrets::SecretStore;
use crate::settings::{ActiveVoice, OpenRouterSettings, Settings, SettingsPatch, SettingsStore};
use crate::store::{Clip, ClipPage, ClipQuery, Db, LibraryStats, Preset, PresetInput};
use crate::text;
use crate::voices::{VoiceList, VoicesCache};

/// Text spoken by a connection test. Short on purpose: it must cost next to nothing.
const TEST_TEXT: &str = "GoTTS is ready.";
/// A connection test that takes longer than this is a failure, not a slow network.
const TEST_TIMEOUT: Duration = Duration::from_secs(30);
/// `.part` files older than this are leftovers from a crash (`docs/05` §15).
const TMP_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// A voice preview is one short sentence — if it takes longer than this, give up
/// (`docs/05` §14).
const PREVIEW_TIMEOUT: Duration = Duration::from_secs(12);

// ── DTOs ───────────────────────────────────────────────────────────────────────

/// A provider card: the static descriptor plus the live state the UI needs.
///
/// Flat on purpose — `#[serde(flatten)]` is not worth the `specta` risk for six fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatus {
    pub id: String,
    pub name: String,
    pub tier: Tier,
    pub needs_key: bool,
    pub caps: Caps,
    pub note: String,
    pub docs_url: Option<String>,
    /// A key is stored in the keychain. Never the key itself.
    pub has_key: bool,
    /// A key may be stored for this provider — always true when `needs_key`, and also
    /// true for optional-key providers such as OpenAI-compatible servers.
    pub accepts_key: bool,
    /// `None` until `test_provider` ran in this session.
    pub tested_ok: Option<bool>,
    /// Model the next generation will use, when the provider offers a choice.
    pub selected_model: Option<String>,
    /// A voice list is available without a network call (bundled or cached).
    pub voices_cached: bool,
    /// A voice id that always exists — what the UI selects when switching provider, so
    /// no view has to hardcode a provider's default.
    pub default_voice: String,
    /// Models the user may pick (the Providers card's model select). Empty = no choice.
    pub models: Vec<ModelOption>,
}

/// Outcome of `test_provider`. The command itself only fails when the provider is
/// unknown or its key is missing — a rejected request is a *result*, not an error.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    pub ok: bool,
    pub elapsed_ms: u64,
    /// Short human-readable outcome, e.g. `wav · 17280 bytes`.
    pub detail: String,
    pub error: Option<AppError>,
}

/// What `count_chunks` reports for the composer's live counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChunkCount {
    pub chunks: usize,
    pub chars: usize,
    /// Per-request character limit of the provider.
    pub limit: usize,
}

/// `preview_voice` result: a few seconds of audio, base64-encoded. Nothing is written
/// to disk and nothing enters the library (`docs/05` §14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct VoicePreview {
    pub audio_base64: String,
    /// `"mp3"` | `"wav"` — what the bytes decode as.
    pub format: String,
}

// ── service ────────────────────────────────────────────────────────────────────

struct HttpState {
    client: reqwest::Client,
    /// Proxy for adapters that cannot use `reqwest` (Edge's WebSocket).
    proxy_url: Option<String>,
}

/// Everything the app does, behind one handle.
pub struct AppService {
    pub paths: AppPaths,
    pub db: Arc<Db>,
    pub settings: Arc<SettingsStore>,
    pub secrets: SecretStore,
    pub registry: ProviderRegistry,
    pub voices: VoicesCache,
    /// Single job slot (`docs/02` §7). `Arc` so a spawned job can release it.
    pub jobs: Arc<JobManager>,
    pub pacer: Arc<Pacer>,
    http: RwLock<HttpState>,
    /// `test_provider` verdicts. Session-only by design: a key that worked yesterday may
    /// be revoked today, so this is never persisted.
    tested: Mutex<HashMap<String, bool>>,
}

impl AppService {
    /// Production wiring: OS keychain + the compiled-in adapters.
    pub fn open(paths: AppPaths, db: Db, settings: SettingsStore) -> Result<Self, AppError> {
        let registry = ProviderRegistry::new(paths.cache.clone());
        Self::new(paths, db, settings, SecretStore::keyring(), registry)
    }

    /// Full control — tests inject a memory keychain and fake adapters.
    pub fn new(
        paths: AppPaths,
        db: Db,
        settings: SettingsStore,
        secrets: SecretStore,
        registry: ProviderRegistry,
    ) -> Result<Self, AppError> {
        let proxy = settings.get().proxy;
        let client = http::build_client(&proxy)?;
        let proxy_url = http::effective_proxy_url(&proxy);
        Ok(Self {
            voices: VoicesCache::new(paths.voices.clone()),
            paths,
            db: Arc::new(db),
            settings: Arc::new(settings),
            secrets,
            registry,
            jobs: Arc::new(JobManager::new()),
            pacer: Arc::new(Pacer::new()),
            http: RwLock::new(HttpState { client, proxy_url }),
            tested: Mutex::new(HashMap::new()),
        })
    }

    // ── settings ──────────────────────────────────────────────────────────────

    pub fn settings(&self) -> Settings {
        self.settings.get()
    }

    /// Merge, validate and persist. The HTTP client is rebuilt only when the proxy
    /// changed, so a theme switch costs nothing.
    pub async fn update_settings(&self, patch: SettingsPatch) -> Result<Settings, AppError> {
        let store = Arc::clone(&self.settings);
        let before = store.get().proxy;
        let next = tokio::task::spawn_blocking(move || store.update(patch))
            .await
            .map_err(AppError::local)??;
        if next.proxy != before {
            let client = http::build_client(&next.proxy)?;
            let proxy_url = http::effective_proxy_url(&next.proxy);
            *self.http.write().unwrap() = HttpState { client, proxy_url };
        }
        Ok(next)
    }

    // ── providers ─────────────────────────────────────────────────────────────

    fn adapter(&self, provider: &str) -> Result<Arc<dyn TtsProvider>, AppError> {
        self.registry
            .get(provider)
            .ok_or_else(|| AppError::unsupported(format!("Unknown provider “{provider}”.")))
    }

    /// Non-secret per-provider configuration, resolved from `settings.json`.
    ///
    /// This match is the *only* place that knows which settings key feeds which adapter
    /// (`docs/02` §4); the UI never maps provider ids to settings itself.
    fn provider_config(&self, provider: &str) -> ProviderConfig {
        let settings = self.settings.get();
        match provider {
            "gemini" => ProviderConfig {
                model: Some(settings.providers.gemini.model),
                ..Default::default()
            },
            "openrouter" => ProviderConfig {
                model: settings.providers.openrouter.pinned_model,
                ..Default::default()
            },
            "openai_compat" => ProviderConfig {
                model: settings.providers.openai_compat.model,
                base_url: settings.providers.openai_compat.base_url,
                format: Some(settings.providers.openai_compat.format),
                voice: Some(settings.providers.openai_compat.voice),
                speed: settings.providers.openai_compat.speed,
            },
            "elevenlabs" => ProviderConfig {
                model: Some(settings.providers.elevenlabs.model),
                ..Default::default()
            },
            "cartesia" => ProviderConfig {
                model: Some(settings.providers.cartesia.model),
                ..Default::default()
            },
            _ => ProviderConfig::default(),
        }
    }

    /// One call's context. The key is read just-in-time, so removing a key takes effect
    /// on the very next request.
    fn context(
        &self,
        provider: &str,
        api_key: Option<Secret>,
        model_override: Option<String>,
    ) -> ProviderContext {
        let mut provider_cfg = self.provider_config(provider);
        if model_override.is_some() {
            provider_cfg.model = model_override;
        }
        let http = self.http.read().unwrap();
        ProviderContext {
            http: http.client.clone(),
            api_key,
            provider_cfg,
            proxy_url: http.proxy_url.clone(),
        }
    }

    /// Keychain read is blocking; it must never run on the async runtime.
    async fn api_key(&self, provider: &str) -> Option<Secret> {
        let secrets = self.secrets.clone();
        let provider = provider.to_string();
        tokio::task::spawn_blocking(move || secrets.get(&provider))
            .await
            .ok()
            .flatten()
    }

    /// Live state of one provider card.
    pub async fn status(&self, provider: &str) -> Result<ProviderStatus, AppError> {
        let adapter = self.adapter(provider)?;
        let descriptor = adapter.descriptor();
        let accepts_key = adapter.accepts_key();
        let has_key = accepts_key && self.api_key(provider).await.is_some();
        let cfg = self.provider_config(provider);
        Ok(ProviderStatus {
            tested_ok: self.tested.lock().unwrap().get(provider).copied(),
            selected_model: cfg.model.clone(),
            voices_cached: adapter.voices_are_bundled() || self.voices.cached(provider).is_some(),
            default_voice: adapter.preferred_voice(&cfg),
            models: adapter.models(),
            has_key,
            accepts_key,
            id: descriptor.id,
            name: descriptor.name,
            tier: descriptor.tier,
            needs_key: descriptor.needs_key,
            caps: descriptor.caps,
            note: descriptor.note,
            docs_url: descriptor.docs_url,
        })
    }

    /// Every provider card, in registry order.
    pub async fn list_providers(&self) -> Vec<ProviderStatus> {
        let mut out = Vec::new();
        for adapter in self.registry.all() {
            let id = adapter.descriptor().id;
            match self.status(&id).await {
                Ok(status) => out.push(status),
                Err(err) => tracing::warn!(provider = %id, error = %err, "provider status skipped"),
            }
        }
        out
    }

    pub async fn set_provider_key(
        &self,
        provider: &str,
        key: &str,
    ) -> Result<ProviderStatus, AppError> {
        let adapter = self.adapter(provider)?;
        let descriptor = adapter.descriptor();
        if !adapter.accepts_key() {
            return Err(AppError::unsupported(format!(
                "{} does not use an API key.",
                descriptor.name
            )));
        }
        let secrets = self.secrets.clone();
        let account = provider.to_string();
        let key = key.to_string();
        tokio::task::spawn_blocking(move || secrets.set(&account, &key))
            .await
            .map_err(AppError::local)??;
        // A new key has not been verified yet.
        self.tested.lock().unwrap().remove(provider);
        self.status(provider).await
    }

    pub async fn clear_provider_key(&self, provider: &str) -> Result<ProviderStatus, AppError> {
        let adapter = self.adapter(provider)?;
        let descriptor = adapter.descriptor();
        if !adapter.accepts_key() {
            return Err(AppError::unsupported(format!(
                "{} does not use an API key.",
                descriptor.name
            )));
        }
        let secrets = self.secrets.clone();
        let account = provider.to_string();
        tokio::task::spawn_blocking(move || secrets.delete(&account))
            .await
            .map_err(AppError::local)??;
        self.tested.lock().unwrap().remove(provider);
        self.status(provider).await
    }

    /// Pick the model a provider synthesizes with. Rejects ids the adapter does not list.
    pub async fn set_provider_model(
        &self,
        provider: &str,
        model: &str,
    ) -> Result<ProviderStatus, AppError> {
        let adapter = self.adapter(provider)?;
        let models = adapter.models();
        if models.is_empty() {
            return Err(AppError::unsupported(format!(
                "{} has no model to choose.",
                adapter.descriptor().name
            )));
        }
        if !models.iter().any(|option| option.id == model) {
            return Err(AppError::unsupported(format!("Unknown model “{model}”.")));
        }
        let mut providers = self.settings.get().providers;
        match provider {
            "gemini" => providers.gemini.model = model.to_string(),
            other => {
                return Err(AppError::unsupported(format!(
                    "No model setting exists for “{other}”."
                )));
            }
        }
        self.update_settings(SettingsPatch {
            providers: Some(providers),
            ..SettingsPatch::default()
        })
        .await?;
        self.status(provider).await
    }

    /// Speak [`TEST_TEXT`] once and throw the audio away.
    pub async fn test_provider(&self, provider: &str) -> Result<TestResult, AppError> {
        let adapter = self.adapter(provider)?;
        let descriptor = adapter.descriptor();
        let key = if adapter.accepts_key() {
            self.api_key(provider).await
        } else {
            None
        };
        if descriptor.needs_key && key.is_none() {
            return Err(AppError::missing_key(&descriptor.name));
        }

        let voice = self.test_voice(provider, adapter.as_ref());
        let ctx = self.context(provider, key, None);
        let sink = MemorySink::default();
        let started = Instant::now();
        let outcome = tokio::time::timeout(
            TEST_TIMEOUT,
            adapter.synthesize(
                &ctx,
                ChunkRequest {
                    text: TEST_TEXT,
                    voice_id: &voice,
                    style: None,
                    speed: None,
                    pitch_hz: None,
                },
                &sink,
            ),
        )
        .await;
        let elapsed_ms = started.elapsed().as_millis() as u64;

        let result = match outcome {
            Ok(Ok(encoding)) => TestResult {
                ok: true,
                elapsed_ms,
                detail: sink.describe(encoding),
                error: None,
            },
            Ok(Err(err)) => {
                let error = AppError::from_provider_err(&descriptor.name, err);
                tracing::warn!(provider, error = %error, "provider test failed");
                TestResult {
                    ok: false,
                    elapsed_ms,
                    detail: format!("{} rejected the test request.", descriptor.name),
                    error: Some(error),
                }
            }
            Err(_) => {
                let error = AppError::from_provider_err(
                    &descriptor.name,
                    ProviderError::Network(format!(
                        "no response within {}s",
                        TEST_TIMEOUT.as_secs()
                    )),
                );
                TestResult {
                    ok: false,
                    elapsed_ms,
                    detail: "Timed out.".to_string(),
                    error: Some(error),
                }
            }
        };
        self.tested
            .lock()
            .unwrap()
            .insert(provider.to_string(), result.ok);
        Ok(result)
    }

    /// The voice a connection test speaks with: the active one when it belongs to this
    /// provider, otherwise a voice that is known to exist.
    fn test_voice(&self, provider: &str, adapter: &dyn TtsProvider) -> String {
        let active = self.settings.get().active_voice;
        if active.provider == provider && !active.voice_id.trim().is_empty() {
            active.voice_id
        } else {
            adapter.preferred_voice(&self.provider_config(provider))
        }
    }

    // ── voices ────────────────────────────────────────────────────────────────

    /// Synthesize a short preview for the voice picker (`docs/05` §14): one chunk,
    /// collected in memory, never persisted and never counted as a job.
    pub async fn preview_voice(&self, args: SynthArgs) -> Result<VoicePreview, AppError> {
        if args.text.trim().is_empty() {
            return Err(AppError::empty_text());
        }
        let adapter = self.adapter(&args.provider)?;
        let descriptor = adapter.descriptor();
        let key = if adapter.accepts_key() {
            self.api_key(&args.provider).await
        } else {
            None
        };
        if descriptor.needs_key && key.is_none() {
            return Err(AppError::missing_key(&descriptor.name));
        }
        let model = args
            .model
            .clone()
            .or_else(|| self.provider_config(&args.provider).model);
        let ctx = self.context(&args.provider, key, model);
        let sink = PreviewSink::default();
        let outcome = tokio::time::timeout(
            PREVIEW_TIMEOUT,
            adapter.synthesize(
                &ctx,
                ChunkRequest {
                    text: args.text.trim(),
                    voice_id: &args.voice_id,
                    style: None,
                    speed: None,
                    pitch_hz: None,
                },
                &sink,
            ),
        )
        .await;
        match outcome {
            Ok(Ok(encoding)) => {
                let bytes = sink.take();
                if bytes.is_empty() {
                    return Err(AppError::empty_audio());
                }
                Ok(VoicePreview {
                    audio_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
                    format: encoding.ext().to_string(),
                })
            }
            Ok(Err(err)) => Err(AppError::from_provider_err(&descriptor.name, err)),
            Err(_) => Err(AppError::from_provider_err(
                &descriptor.name,
                ProviderError::Network(format!(
                    "preview timed out after {}s",
                    PREVIEW_TIMEOUT.as_secs()
                )),
            )),
        }
    }

    pub async fn list_voices(&self, provider: &str, refresh: bool) -> Result<VoiceList, AppError> {
        let adapter = self.adapter(provider)?;
        let key = if adapter.accepts_key() {
            self.api_key(provider).await
        } else {
            None
        };
        let ctx = self.context(provider, key, None);
        self.voices
            .list(provider, adapter.as_ref(), &ctx, refresh)
            .await
    }

    // ── openrouter discovery ──────────────────────────────────────────────────

    fn openrouter_cache(&self) -> Result<SharedOpenRouterCache, AppError> {
        self.registry
            .openrouter_cache()
            .cloned()
            .ok_or_else(|| AppError::unsupported("OpenRouter discovery is not available."))
    }

    /// Top free OpenRouter speech models (`docs/05` §8).
    ///
    /// A fresh cache (< 24 h) answers without the network unless `force_refresh`. An
    /// expired cache or a forced refresh fetches; a failed fetch serves the cached list
    /// as `stale: true` with the mapped error message, and only fails when nothing is
    /// cached at all.
    pub async fn openrouter_free_models(
        &self,
        force_refresh: bool,
    ) -> Result<FreeModelsResult, AppError> {
        let cache_store = self.openrouter_cache()?;
        let pin = self.settings.get().providers.openrouter;
        let cached = cache_store.load();
        if !force_refresh
            && let Some(cache) = &cached
            && discovery::is_cache_fresh(cache, now_ms())
        {
            return Ok(discovery::build_result(cache, false, None, &pin));
        }

        let key = self.api_key(openrouter::ID).await;
        let http = self.http.read().unwrap().client.clone();
        match discovery::fetch_free_models(&http, cache_store.models_url(), key.as_ref()).await {
            Ok(free) => {
                let top5 = free
                    .iter()
                    .take(TOP_N)
                    .map(|model| model.id.clone())
                    .collect();
                let cache = OpenRouterCache {
                    fetched_at: now_ms(),
                    free,
                    top5,
                };
                if let Err(err) = cache_store.store(&cache) {
                    tracing::warn!(error = %err, "couldn't persist openrouter_free.json");
                }
                Ok(discovery::build_result(&cache, false, None, &pin))
            }
            Err(err) => {
                let app_err = AppError::from_provider_err("OpenRouter", err);
                match cached {
                    Some(cache) => Ok(discovery::build_result(
                        &cache,
                        true,
                        Some(app_err.message),
                        &pin,
                    )),
                    None => Err(app_err),
                }
            }
        }
    }

    /// Pin a free OpenRouter model (`docs/05` §8.5). Writes `pinnedModel` /
    /// `pinnedModelName` / `pinnedAt`, makes the model's first voice the active voice,
    /// drops the cached voice list (it is derived from the pin) and returns the fresh
    /// discovery result. Only ids in the cached free list are accepted; a pin is never
    /// cleared by a refresh.
    pub async fn openrouter_pin_model(&self, model_id: &str) -> Result<FreeModelsResult, AppError> {
        let cache_store = self.openrouter_cache()?;
        let model_id = model_id.trim();
        // Ensures a snapshot exists (fetches when the cache is missing or expired).
        let snapshot = self.openrouter_free_models(false).await?;
        let Some(cache) = cache_store.load() else {
            return Err(AppError::unsupported(
                "OpenRouter free models are not loaded yet.",
            ));
        };
        let Some(model) = cache
            .free
            .iter()
            .find(|model| model.id == model_id)
            .cloned()
        else {
            return Err(AppError::unsupported(format!(
                "“{model_id}” isn’t a free OpenRouter speech model right now — Refresh the list."
            )));
        };
        let Some(first_voice) = model.voices.first().cloned() else {
            return Err(AppError::unsupported(format!(
                "“{model_id}” declares no voices."
            )));
        };

        let mut providers = self.settings.get().providers;
        providers.openrouter = OpenRouterSettings {
            pinned_model: Some(model.id.clone()),
            pinned_model_name: Some(model.name.clone()),
            pinned_at: Some(now_ms()),
        };
        self.update_settings(SettingsPatch {
            providers: Some(providers),
            active_voice: Some(ActiveVoice {
                provider: openrouter::ID.to_string(),
                model: Some(model.id.clone()),
                voice_id: first_voice.clone(),
                voice_name: Some(first_voice),
            }),
            ..SettingsPatch::default()
        })
        .await?;
        if let Err(err) = self.voices.clear(openrouter::ID) {
            tracing::warn!(error = %err, "couldn't clear the openrouter voice cache");
        }
        let pin = self.settings.get().providers.openrouter;
        Ok(discovery::build_result(
            &cache,
            snapshot.stale,
            snapshot.error,
            &pin,
        ))
    }

    // ── generation ────────────────────────────────────────────────────────────

    /// How a text would be chunked for a provider — the composer's live counter.
    pub fn count_chunks(&self, text: &str, provider: &str) -> Result<ChunkCount, AppError> {
        let adapter = self.adapter(provider)?;
        let limit = adapter.descriptor().caps.max_chars;
        let normalized = text::normalize_for_tts(text, self.settings.get().clean_markdown)?;
        Ok(ChunkCount {
            chunks: text::split_chunks(&normalized, limit).len(),
            chars: normalized.chars().count(),
            limit,
        })
    }

    /// Start a job and return immediately.
    ///
    /// Progress and exactly one terminal event (`done` / `error` / `cancelled`) arrive
    /// through `sink`. The slot is released when the job ends — including when the engine
    /// task panics, see [`JobSlot`].
    pub async fn synthesize(
        &self,
        args: SynthArgs,
        sink: Arc<dyn JobSink>,
    ) -> Result<String, AppError> {
        let adapter = self.adapter(&args.provider)?;
        let descriptor = adapter.descriptor();
        let key = if adapter.accepts_key() {
            self.api_key(&args.provider).await
        } else {
            None
        };
        if descriptor.needs_key && key.is_none() {
            return Err(AppError::missing_key(&descriptor.name));
        }

        let (job_id, token) = self.jobs.try_start()?;
        let provider_id = args.provider.clone();
        let model = args
            .model
            .clone()
            .or_else(|| self.provider_config(&provider_id).model);
        let job = Job {
            id: job_id.clone(),
            args,
            clean_markdown: self.settings.get().clean_markdown,
            provider: adapter,
            provider_name: descriptor.name.clone(),
            caps: descriptor.caps,
            ctx: self.context(&provider_id, key, model.clone()),
            paths: self.paths.clone(),
            db: Arc::clone(&self.db),
            token,
            model,
        };

        let mut slot = JobSlot {
            jobs: Arc::clone(&self.jobs),
            sink,
            id: job_id.clone(),
            finished: false,
        };
        let pacer = Arc::clone(&self.pacer);
        tokio::spawn(async move {
            match job.run(slot.sink.as_ref(), pacer.as_ref()).await {
                Ok(clip) => {
                    slot.finished = true;
                    slot.sink.done(&slot.id, &clip);
                }
                Err(err) if err.code == ErrorCode::Cancelled => {
                    slot.finished = true;
                    slot.sink.cancelled(&slot.id);
                }
                Err(err) => {
                    slot.finished = true;
                    slot.sink.error(&slot.id, &err);
                }
            }
        });
        Ok(job_id)
    }

    /// Ask the running job to stop. `false` when that job is not the active one.
    pub fn cancel_job(&self, job_id: &str) -> bool {
        self.jobs.cancel(job_id)
    }

    pub fn active_job(&self) -> Option<String> {
        self.jobs.active_id()
    }

    // ── library ───────────────────────────────────────────────────────────────

    pub async fn list_clips(&self, query: ClipQuery) -> Result<ClipPage, AppError> {
        let db = Arc::clone(&self.db);
        tokio::task::spawn_blocking(move || db.list_clips(&query.normalized()))
            .await
            .map_err(AppError::local)?
    }

    pub async fn get_clip(&self, id: &str) -> Result<Option<Clip>, AppError> {
        let db = Arc::clone(&self.db);
        let id = id.to_string();
        tokio::task::spawn_blocking(move || db.get_clip(&id))
            .await
            .map_err(AppError::local)?
    }

    /// Delete the row **and** its audio file. `false` when there was no such clip.
    pub async fn delete_clip(&self, id: &str) -> Result<bool, AppError> {
        let db = Arc::clone(&self.db);
        let paths = self.paths.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            let Some(clip) = db.delete_clip(&id)? else {
                return Ok(false);
            };
            let file = paths.clip_abs(&clip.rel_path);
            if file.exists() {
                std::fs::remove_file(&file)?;
            }
            Ok(true)
        })
        .await
        .map_err(AppError::local)?
    }

    pub async fn rename_clip(&self, id: &str, title: &str) -> Result<Option<Clip>, AppError> {
        let db = Arc::clone(&self.db);
        let id = id.to_string();
        let title = title.to_string();
        tokio::task::spawn_blocking(move || db.rename_clip(&id, &title))
            .await
            .map_err(AppError::local)?
    }

    /// Totals for the rail footer and the filter chips.
    pub async fn library_stats(&self) -> Result<LibraryStats, AppError> {
        let db = Arc::clone(&self.db);
        tokio::task::spawn_blocking(move || db.library_stats())
            .await
            .map_err(AppError::local)?
    }

    /// Delete every clip: rows first, then every file under `clips/` (best effort).
    /// Returns how many rows were removed.
    pub async fn clear_clips(&self) -> Result<i64, AppError> {
        let db = Arc::clone(&self.db);
        let dir = self.paths.clips.clone();
        tokio::task::spawn_blocking(move || {
            let removed = db.clear_clips()?;
            remove_files_in(&dir);
            Ok(removed)
        })
        .await
        .map_err(AppError::local)?
    }

    // ── presets ───────────────────────────────────────────────────────────────

    pub async fn list_presets(&self) -> Result<Vec<Preset>, AppError> {
        let db = Arc::clone(&self.db);
        tokio::task::spawn_blocking(move || db.list_presets())
            .await
            .map_err(AppError::local)?
    }

    pub async fn save_preset(&self, input: PresetInput) -> Result<Preset, AppError> {
        let db = Arc::clone(&self.db);
        tokio::task::spawn_blocking(move || db.save_preset(&input))
            .await
            .map_err(AppError::local)?
    }

    pub async fn delete_preset(&self, id: &str) -> Result<bool, AppError> {
        let db = Arc::clone(&self.db);
        let id = id.to_string();
        tokio::task::spawn_blocking(move || db.delete_preset(&id))
            .await
            .map_err(AppError::local)?
    }

    // ── maintenance ───────────────────────────────────────────────────────────

    /// Drop `.part` files left behind by a crash or a kill (`docs/05` §15).
    ///
    /// Best effort: an unreadable entry is skipped, never fatal at startup. Returns how
    /// many files were removed.
    pub fn cleanup_tmp(&self) -> usize {
        let Ok(entries) = std::fs::read_dir(&self.paths.tmp) else {
            return 0;
        };
        let now = SystemTime::now();
        let mut removed = 0;
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let age = meta
                .modified()
                .ok()
                .and_then(|modified| now.duration_since(modified).ok())
                .unwrap_or_default();
            if age < TMP_MAX_AGE {
                continue;
            }
            if std::fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
        if removed > 0 {
            tracing::info!(removed, "stale .part files removed");
        }
        removed
    }
}

/// Releases the job slot and guarantees a terminal event.
///
/// If the engine task panics, `finished` is still `false` on drop: the UI gets an error
/// instead of a progress bar that never ends, and the slot is freed either way.
struct JobSlot {
    jobs: Arc<JobManager>,
    sink: Arc<dyn JobSink>,
    id: String,
    finished: bool,
}

impl Drop for JobSlot {
    fn drop(&mut self) {
        if !self.finished {
            self.sink.error(
                &self.id,
                &AppError::local("The generation task stopped unexpectedly."),
            );
        }
        self.jobs.finish(&self.id);
    }
}

/// Collects a test synthesis in memory — nothing is written to disk.
#[derive(Default)]
struct MemorySink {
    bytes: Mutex<usize>,
    encoding: Mutex<Option<ChunkEncoding>>,
}

impl ChunkSink for MemorySink {
    fn emit(&self, event: SynthEvent) {
        match event {
            SynthEvent::Meta { encoding } => *self.encoding.lock().unwrap() = Some(encoding),
            SynthEvent::Audio { bytes } => *self.bytes.lock().unwrap() += bytes.len(),
            SynthEvent::Boundary { .. } => {}
        }
    }
}

impl MemorySink {
    fn describe(&self, encoding: ChunkEncoding) -> String {
        format!("{} · {} bytes", encoding.ext(), *self.bytes.lock().unwrap())
    }
}

/// Collects a voice preview in memory (`docs/05` §14).
#[derive(Default)]
struct PreviewSink {
    bytes: Mutex<Vec<u8>>,
}

impl ChunkSink for PreviewSink {
    fn emit(&self, event: SynthEvent) {
        if let SynthEvent::Audio { bytes } = event {
            self.bytes.lock().unwrap().extend_from_slice(&bytes);
        }
    }
}

impl PreviewSink {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.bytes.lock().unwrap())
    }
}

/// Remove every file under `dir`, then the now-empty subdirectories. Best effort: a
/// failure to unlink one file never aborts "clear all". Returns files removed.
fn remove_files_in(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            removed += remove_files_in(&path);
            let _ = std::fs::remove_dir(&path);
        } else if std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{ProviderDescriptor, Voice};
    use crate::secrets::MemoryBackend;
    use crate::settings::ProxyMode;
    use async_trait::async_trait;
    use bytes::Bytes;
    use std::sync::atomic::{AtomicU32, Ordering};
    use tokio::sync::mpsc;

    /// What a fake adapter does when asked to speak.
    #[derive(Clone, Copy)]
    enum Behaviour {
        /// Emit one second of PCM.
        Speak,
        /// Sleep, then emit — long enough for a cancel or a busy check to land first.
        Slow,
        /// Fail with a retryable network error.
        Fail,
    }

    struct Fake {
        id: &'static str,
        needs_key: bool,
        behaviour: Behaviour,
        calls: AtomicU32,
        /// Voice id the last request asked for.
        last_voice: Mutex<String>,
        last_key: Mutex<Option<String>>,
    }

    impl Fake {
        fn new(id: &'static str, needs_key: bool, behaviour: Behaviour) -> Arc<Self> {
            Arc::new(Self {
                id,
                needs_key,
                behaviour,
                calls: AtomicU32::new(0),
                last_voice: Mutex::new(String::new()),
                last_key: Mutex::new(None),
            })
        }

        fn calls(&self) -> u32 {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl TtsProvider for Fake {
        fn descriptor(&self) -> ProviderDescriptor {
            ProviderDescriptor {
                id: self.id.into(),
                name: format!("Fake {}", self.id),
                tier: if self.needs_key {
                    Tier::Byok
                } else {
                    Tier::Keyless
                },
                needs_key: self.needs_key,
                caps: Caps {
                    streaming: true,
                    max_chars: 3_000,
                    ..Caps::none()
                },
                note: String::new(),
                docs_url: None,
            }
        }

        fn default_voice(&self) -> &str {
            "default-voice"
        }

        fn models(&self) -> Vec<ModelOption> {
            if self.needs_key {
                vec![
                    ModelOption {
                        id: "fake-standard".into(),
                        name: "Fake Standard".into(),
                        note: "slower".into(),
                    },
                    ModelOption {
                        id: "fake-lite".into(),
                        name: "Fake Lite".into(),
                        note: "faster".into(),
                    },
                ]
            } else {
                Vec::new()
            }
        }

        async fn voices(&self, _ctx: &ProviderContext) -> Result<Vec<Voice>, ProviderError> {
            Ok(vec![Voice {
                id: "default-voice".into(),
                name: "Default".into(),
                lang: Some("en-US".into()),
                gender: None,
                tags: vec![],
            }])
        }

        async fn synthesize(
            &self,
            ctx: &ProviderContext,
            req: ChunkRequest<'_>,
            sink: &dyn ChunkSink,
        ) -> Result<ChunkEncoding, ProviderError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            *self.last_voice.lock().unwrap() = req.voice_id.to_string();
            *self.last_key.lock().unwrap() = ctx.api_key.as_ref().map(|k| k.expose().to_string());

            match self.behaviour {
                Behaviour::Fail => return Err(ProviderError::Network("nope".into())),
                Behaviour::Slow => tokio::time::sleep(Duration::from_secs(5)).await,
                Behaviour::Speak => {}
            }
            let encoding = ChunkEncoding::Pcm16 {
                sample_rate: 24_000,
                channels: 1,
            };
            sink.emit(SynthEvent::Meta { encoding });
            sink.emit(SynthEvent::Audio {
                bytes: Bytes::from(vec![0u8; 48_000]),
            });
            Ok(encoding)
        }
    }

    /// Sink that turns every job event into a string on a channel, so a test can await
    /// the terminal one.
    struct ChannelSink {
        tx: mpsc::UnboundedSender<String>,
    }

    impl JobSink for ChannelSink {
        fn progress(&self, progress: crate::engine::JobProgress) {
            let _ = self.tx.send(format!(
                "progress:{:?}:{}",
                progress.phase, progress.percent
            ));
        }

        fn done(&self, _job_id: &str, clip: &Clip) {
            let _ = self.tx.send(format!("done:{}", clip.id));
        }

        fn error(&self, _job_id: &str, error: &AppError) {
            let _ = self.tx.send(format!("error:{}", error.code));
        }

        fn cancelled(&self, _job_id: &str) {
            let _ = self.tx.send("cancelled".to_string());
        }
    }

    fn channel_sink() -> (Arc<ChannelSink>, mpsc::UnboundedReceiver<String>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Arc::new(ChannelSink { tx }), rx)
    }

    /// The first non-progress event, or a panic after 10 s.
    async fn terminal(mut rx: mpsc::UnboundedReceiver<String>) -> String {
        loop {
            let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .expect("no job event within 10s")
                .expect("sink channel closed");
            if !event.starts_with("progress:") {
                return event;
            }
        }
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        service: AppService,
        keyless: Arc<Fake>,
        keyed: Arc<Fake>,
    }

    fn fixture(keyed_behaviour: Behaviour) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path().join("data")).unwrap();
        let db = Db::open_in_memory().unwrap();
        let settings = SettingsStore::load(&paths.settings).unwrap();
        settings
            .update(SettingsPatch {
                proxy: Some(crate::settings::ProxySettings {
                    mode: ProxyMode::Off,
                    url: None,
                }),
                ..Default::default()
            })
            .unwrap();

        let keyless = Fake::new("fake-free", false, Behaviour::Speak);
        let keyed = Fake::new("gemini", true, keyed_behaviour);
        let registry = ProviderRegistry::from_providers(vec![
            Arc::clone(&keyless) as Arc<dyn TtsProvider>,
            Arc::clone(&keyed) as Arc<dyn TtsProvider>,
        ]);
        let secrets = SecretStore::with_backend(Arc::new(MemoryBackend::new()));

        Fixture {
            service: AppService::new(paths, db, settings, secrets, registry).unwrap(),
            _dir: dir,
            keyless,
            keyed,
        }
    }

    fn args(provider: &str) -> SynthArgs {
        SynthArgs {
            provider: provider.into(),
            model: None,
            voice_id: "voice-1".into(),
            voice_name: None,
            text: "Hello from the service.".into(),
            style: None,
            speed: None,
            preset_id: None,
        }
    }

    #[tokio::test]
    async fn a_keyless_provider_synthesizes_without_any_setup() {
        let fx = fixture(Behaviour::Speak);
        let (sink, rx) = channel_sink();

        let job_id = fx
            .service
            .synthesize(args("fake-free"), sink)
            .await
            .unwrap();
        let event = terminal(rx).await;

        assert!(event.starts_with("done:"), "{event}");
        assert_eq!(fx.keyless.calls(), 1);
        assert_eq!(*fx.keyless.last_key.lock().unwrap(), None);
        assert_eq!(fx.service.active_job(), None, "the slot is released");
        assert!(job_id.len() >= 26, "ULID job id");
        assert_eq!(
            fx.service
                .list_clips(ClipQuery::default())
                .await
                .unwrap()
                .total,
            1
        );
    }

    #[tokio::test]
    async fn a_keyed_provider_is_refused_until_a_key_is_saved() {
        let fx = fixture(Behaviour::Speak);

        let err = fx
            .service
            .synthesize(args("gemini"), channel_sink().0)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::MissingKey);
        assert_eq!(fx.keyed.calls(), 0);

        let status = fx
            .service
            .set_provider_key("gemini", "  sk-test  ")
            .await
            .unwrap();
        assert!(status.has_key);
        assert_eq!(status.tested_ok, None, "a fresh key is untested");

        let (sink, rx) = channel_sink();
        fx.service.synthesize(args("gemini"), sink).await.unwrap();
        assert!(terminal(rx).await.starts_with("done:"));
        assert_eq!(
            *fx.keyed.last_key.lock().unwrap(),
            Some("sk-test".to_string()),
            "the key is trimmed and passed to the adapter"
        );

        let status = fx.service.clear_provider_key("gemini").await.unwrap();
        assert!(!status.has_key);
        let err = fx
            .service
            .synthesize(args("gemini"), channel_sink().0)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::MissingKey);
    }

    #[tokio::test]
    async fn a_keyless_provider_refuses_key_management() {
        let fx = fixture(Behaviour::Speak);
        let err = fx
            .service
            .set_provider_key("fake-free", "sk-test")
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported);
        assert!(fx.service.clear_provider_key("fake-free").await.is_err());
    }

    #[tokio::test]
    async fn unknown_providers_are_rejected_everywhere() {
        let fx = fixture(Behaviour::Speak);
        assert_eq!(
            fx.service
                .synthesize(args("nope"), channel_sink().0)
                .await
                .unwrap_err()
                .code,
            ErrorCode::Unsupported
        );
        assert_eq!(
            fx.service.status("nope").await.unwrap_err().code,
            ErrorCode::Unsupported
        );
        assert_eq!(
            fx.service
                .list_voices("nope", false)
                .await
                .unwrap_err()
                .code,
            ErrorCode::Unsupported
        );
        assert_eq!(
            fx.service.count_chunks("hi", "nope").unwrap_err().code,
            ErrorCode::Unsupported
        );
    }

    #[tokio::test]
    async fn only_one_job_runs_at_a_time() {
        let fx = fixture(Behaviour::Slow);
        let (sink, rx) = channel_sink();
        let job_id = fx
            .service
            .synthesize(args("fake-free"), sink)
            .await
            .unwrap();

        let err = fx
            .service
            .synthesize(args("fake-free"), channel_sink().0)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Busy);
        assert_eq!(fx.service.active_job().as_deref(), Some(job_id.as_str()));

        assert!(fx.service.cancel_job(&job_id));
        assert_eq!(terminal(rx).await, "cancelled");
        assert_eq!(fx.service.active_job(), None);
    }

    #[tokio::test]
    async fn cancelling_a_job_that_is_not_running_reports_false() {
        let fx = fixture(Behaviour::Speak);
        assert!(!fx.service.cancel_job("no-such-job"));
    }

    #[tokio::test]
    async fn a_cancelled_job_leaves_no_clip_and_no_part_file() {
        let fx = fixture(Behaviour::Slow);
        let (sink, rx) = channel_sink();
        let job_id = fx
            .service
            .synthesize(args("fake-free"), sink)
            .await
            .unwrap();
        assert!(fx.service.cancel_job(&job_id));
        assert_eq!(terminal(rx).await, "cancelled");

        assert_eq!(
            fx.service
                .list_clips(ClipQuery::default())
                .await
                .unwrap()
                .total,
            0
        );
        let leftovers: Vec<_> = std::fs::read_dir(&fx.service.paths.tmp)
            .unwrap()
            .flatten()
            .collect();
        assert!(leftovers.is_empty(), "the .part file is removed");
    }

    #[tokio::test]
    async fn a_provider_error_reaches_the_sink_as_a_mapped_error() {
        let fx = fixture(Behaviour::Fail);
        // No key saved yet → refused before any request.
        assert_eq!(
            fx.service
                .synthesize(args("gemini"), channel_sink().0)
                .await
                .unwrap_err()
                .code,
            ErrorCode::MissingKey
        );
        fx.service
            .set_provider_key("gemini", "sk-test")
            .await
            .unwrap();
        let (sink, rx) = channel_sink();
        fx.service.synthesize(args("gemini"), sink).await.unwrap();

        // Three attempts, then the mapped network error.
        assert_eq!(terminal(rx).await, "error:E_NETWORK");
        assert_eq!(fx.keyed.calls(), 3, "retry::MAX_ATTEMPTS");
        assert_eq!(fx.service.active_job(), None);
    }

    #[tokio::test]
    async fn test_provider_records_a_verdict_for_the_session() {
        let fx = fixture(Behaviour::Speak);

        let before = fx.service.status("fake-free").await.unwrap();
        assert_eq!(before.tested_ok, None);
        assert!(!before.has_key);

        let result = fx.service.test_provider("fake-free").await.unwrap();
        assert!(result.ok, "{:?}", result.error);
        assert!(result.detail.starts_with("wav"), "{}", result.detail);
        assert!(result.error.is_none());
        assert_eq!(
            *fx.keyless.last_voice.lock().unwrap(),
            "default-voice",
            "the active voice belongs to another provider"
        );

        let after = fx.service.status("fake-free").await.unwrap();
        assert_eq!(after.tested_ok, Some(true));
    }

    #[tokio::test]
    async fn a_failing_test_is_a_result_not_an_error() {
        let fx = fixture(Behaviour::Fail);
        fx.service
            .set_provider_key("gemini", "sk-test")
            .await
            .unwrap();

        let result = fx.service.test_provider("gemini").await.unwrap();
        assert!(!result.ok);
        assert_eq!(result.error.unwrap().code, ErrorCode::Network);
        assert_eq!(
            fx.service.status("gemini").await.unwrap().tested_ok,
            Some(false)
        );
    }

    #[tokio::test]
    async fn testing_a_keyed_provider_without_a_key_is_an_error() {
        let fx = fixture(Behaviour::Speak);
        let err = fx.service.test_provider("gemini").await.unwrap_err();
        assert_eq!(err.code, ErrorCode::MissingKey);
        assert_eq!(fx.keyed.calls(), 0);
    }

    #[tokio::test]
    async fn saving_a_new_key_clears_the_previous_verdict() {
        let fx = fixture(Behaviour::Speak);
        fx.service.test_provider("fake-free").await.unwrap();
        assert_eq!(
            fx.service.status("fake-free").await.unwrap().tested_ok,
            Some(true)
        );
        // Only keyed providers store keys, so use the keyed fake for the reset.
        fx.service.set_provider_key("gemini", "sk-1").await.unwrap();
        fx.service.test_provider("gemini").await.unwrap();
        assert_eq!(
            fx.service.status("gemini").await.unwrap().tested_ok,
            Some(true)
        );
        fx.service.set_provider_key("gemini", "sk-2").await.unwrap();
        assert_eq!(
            fx.service.status("gemini").await.unwrap().tested_ok,
            None,
            "a new key must be re-tested"
        );
    }

    #[tokio::test]
    async fn provider_cards_list_every_adapter_in_registry_order() {
        let fx = fixture(Behaviour::Speak);
        let cards = fx.service.list_providers().await;
        let ids: Vec<&str> = cards.iter().map(|card| card.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["fake-free", "gemini"],
            "registry order is the card order"
        );
        assert!(!cards[0].has_key, "a keyless provider never reports a key");
        assert!(!cards[1].has_key);
        assert_eq!(
            cards[1].selected_model.as_deref(),
            Some("gemini-3.8-flash-tts"),
            "the model comes from settings, not from the adapter"
        );
        assert!(
            !cards[0].voices_cached,
            "nothing is cached before the first fetch"
        );

        let list = fx.service.list_voices("fake-free", false).await.unwrap();
        assert_eq!(list.voices.len(), 1);
        assert!(!list.stale);

        let cards = fx.service.list_providers().await;
        assert!(cards[0].voices_cached, "a fetched catalog is cached");
    }

    #[tokio::test]
    async fn counting_chunks_uses_the_provider_limit() {
        let fx = fixture(Behaviour::Speak);
        let short = fx.service.count_chunks("Hello.", "fake-free").unwrap();
        assert_eq!(
            short,
            ChunkCount {
                chunks: 1,
                chars: 6,
                limit: 3_000
            }
        );

        let long = "Sentence one is here. ".repeat(200);
        let counted = fx.service.count_chunks(&long, "fake-free").unwrap();
        assert!(counted.chunks > 1);
        assert_eq!(counted.limit, 3_000);

        assert_eq!(
            fx.service
                .count_chunks("   ", "fake-free")
                .unwrap_err()
                .code,
            ErrorCode::EmptyText
        );
    }

    #[tokio::test]
    async fn deleting_a_clip_removes_the_row_and_the_file() {
        let fx = fixture(Behaviour::Speak);
        let (sink, rx) = channel_sink();
        fx.service
            .synthesize(args("fake-free"), sink)
            .await
            .unwrap();
        let event = terminal(rx).await;
        let clip_id = event.trim_start_matches("done:").to_string();

        let clip = fx.service.get_clip(&clip_id).await.unwrap().unwrap();
        assert!(fx.service.paths.clip_abs(&clip.rel_path).is_file());

        assert!(fx.service.delete_clip(&clip_id).await.unwrap());
        assert!(!fx.service.paths.clip_abs(&clip.rel_path).is_file());
        assert!(fx.service.get_clip(&clip_id).await.unwrap().is_none());
        assert!(!fx.service.delete_clip(&clip_id).await.unwrap());
    }

    #[tokio::test]
    async fn renaming_a_clip_keeps_the_file() {
        let fx = fixture(Behaviour::Speak);
        let (sink, rx) = channel_sink();
        fx.service
            .synthesize(args("fake-free"), sink)
            .await
            .unwrap();
        let clip_id = terminal(rx).await.trim_start_matches("done:").to_string();

        let renamed = fx
            .service
            .rename_clip(&clip_id, "  A better title  ")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(renamed.title, "A better title");
        assert!(fx.service.rename_clip("nope", "x").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn cleanup_removes_only_stale_part_files() {
        let fx = fixture(Behaviour::Speak);
        let stale = fx.service.paths.tmp.join("stale.part");
        let fresh = fx.service.paths.tmp.join("fresh.part");
        std::fs::write(&stale, b"x").unwrap();
        std::fs::write(&fresh, b"x").unwrap();
        let old = SystemTime::now() - TMP_MAX_AGE - Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_modified(old)
            .unwrap();

        assert_eq!(fx.service.cleanup_tmp(), 1);
        assert!(!stale.exists());
        assert!(fresh.exists(), "a running job's .part is never touched");
    }

    #[tokio::test]
    async fn settings_round_trip_and_survive_a_proxy_change() {
        let fx = fixture(Behaviour::Speak);
        let next = fx
            .service
            .update_settings(SettingsPatch {
                auto_play: Some(false),
                clean_markdown: Some(false),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(!next.auto_play);
        assert!(!fx.service.settings().clean_markdown);

        // A manual proxy must be a valid URL, and rebuilding the client must not fail.
        let err = fx
            .service
            .update_settings(SettingsPatch {
                proxy: Some(crate::settings::ProxySettings {
                    mode: ProxyMode::Manual,
                    url: Some("not a url".into()),
                }),
                ..Default::default()
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported);

        let ok = fx
            .service
            .update_settings(SettingsPatch {
                proxy: Some(crate::settings::ProxySettings {
                    mode: ProxyMode::Manual,
                    url: Some("http://127.0.0.1:7890".into()),
                }),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(ok.proxy.mode, ProxyMode::Manual);
    }
    #[tokio::test]
    async fn presets_are_listed_saved_and_deleted_through_the_service() {
        let fx = fixture(Behaviour::Speak);
        let seeded = fx.service.list_presets().await.unwrap();
        assert_eq!(seeded.len(), 3, "built-ins are seeded with the schema");

        let saved = fx
            .service
            .save_preset(PresetInput {
                name: "Evening read".into(),
                style: Some("slow and warm".into()),
                speed: Some(0.9),
                ..PresetInput::default()
            })
            .await
            .unwrap();
        assert!(!saved.is_builtin);
        assert_eq!(fx.service.list_presets().await.unwrap().len(), 4);

        assert!(fx.service.delete_preset(&saved.id).await.unwrap());
        assert!(!fx.service.delete_preset(&saved.id).await.unwrap());
        assert_eq!(fx.service.list_presets().await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn choosing_a_model_validates_and_persists() {
        let fx = fixture(Behaviour::Speak);
        let card = fx
            .service
            .set_provider_model("gemini", "fake-lite")
            .await
            .unwrap();
        assert_eq!(card.selected_model.as_deref(), Some("fake-lite"));
        assert_eq!(
            fx.service.settings().providers.gemini.model,
            "fake-lite",
            "the choice is written to settings.json"
        );

        let unknown = fx
            .service
            .set_provider_model("gemini", "nope")
            .await
            .unwrap_err();
        assert_eq!(unknown.code, ErrorCode::Unsupported);
        let keyless = fx
            .service
            .set_provider_model("fake-free", "fake-lite")
            .await
            .unwrap_err();
        assert_eq!(keyless.code, ErrorCode::Unsupported);
        let missing = fx
            .service
            .set_provider_model("nope", "fake-lite")
            .await
            .unwrap_err();
        assert_eq!(missing.code, ErrorCode::Unsupported);
    }

    #[tokio::test]
    async fn preview_voice_returns_audio_and_writes_nothing() {
        let fx = fixture(Behaviour::Speak);
        let preview = fx.service.preview_voice(args("fake-free")).await.unwrap();
        assert_eq!(preview.format, "wav");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&preview.audio_base64)
            .unwrap();
        assert_eq!(
            bytes.len(),
            48_000,
            "the preview is the adapter's bytes, verbatim"
        );
        assert_eq!(
            fx.service
                .list_clips(ClipQuery::default())
                .await
                .unwrap()
                .total,
            0
        );
        assert_eq!(fx.service.active_job(), None, "a preview is not a job");
        let leftovers: Vec<_> = std::fs::read_dir(&fx.service.paths.tmp)
            .unwrap()
            .flatten()
            .collect();
        assert!(leftovers.is_empty());
        assert_eq!(fx.service.library_stats().await.unwrap().total, 0);
    }

    #[tokio::test]
    async fn preview_asks_for_the_same_key_a_generation_would() {
        let fx = fixture(Behaviour::Speak);
        let err = fx.service.preview_voice(args("gemini")).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::MissingKey);

        fx.service
            .set_provider_key("gemini", "sk-test")
            .await
            .unwrap();
        let preview = fx.service.preview_voice(args("gemini")).await.unwrap();
        assert!(!preview.audio_base64.is_empty());
        assert_eq!(
            *fx.keyed.last_key.lock().unwrap(),
            Some("sk-test".to_string())
        );

        let mut empty = args("fake-free");
        empty.text = "   ".into();
        assert_eq!(
            fx.service.preview_voice(empty).await.unwrap_err().code,
            ErrorCode::EmptyText
        );
    }

    #[tokio::test]
    async fn library_stats_count_and_clear_clips_removes_rows_and_files() {
        let fx = fixture(Behaviour::Speak);
        let (sink, rx) = channel_sink();
        fx.service
            .synthesize(args("fake-free"), sink)
            .await
            .unwrap();
        assert!(terminal(rx).await.starts_with("done:"));
        let clip = fx
            .service
            .list_clips(ClipQuery::default())
            .await
            .unwrap()
            .clips
            .remove(0);
        let file = fx.service.paths.clip_abs(&clip.rel_path);
        assert!(file.is_file());

        let stats = fx.service.library_stats().await.unwrap();
        assert_eq!(stats.total, 1);
        assert_eq!(stats.bytes, clip.bytes);
        assert_eq!(stats.by_provider.len(), 1);
        assert_eq!(stats.by_provider[0].provider, "fake-free");
        assert_eq!(stats.by_provider[0].count, 1);

        // A stray file that no row points at must go too.
        let stray = fx.service.paths.clips.join("1999/01/stray.wav");
        std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
        std::fs::write(&stray, b"x").unwrap();

        assert_eq!(fx.service.clear_clips().await.unwrap(), 1);
        assert!(!file.exists());
        assert!(!stray.exists());
        assert!(
            !fx.service.paths.clips.join("1999").exists(),
            "empty dirs are swept"
        );
        assert_eq!(fx.service.library_stats().await.unwrap().total, 0);
        assert!(fx.service.clear_clips().await.unwrap() == 0, "idempotent");
    }

    // ── P4: OpenRouter discovery + OpenAI-compatible ──────────────────────────

    use crate::providers::http::mock::{self, Reply};
    use crate::providers::openrouter::discovery::{FreeModel, OpenRouterCache};
    use crate::settings::{OpenAiCompatSettings, OpenRouterSettings, ProxySettings};

    fn openrouter_service(dir: &tempfile::TempDir, base_url: &str) -> AppService {
        let paths = AppPaths::new(dir.path().join("data")).unwrap();
        let db = Db::open_in_memory().unwrap();
        let settings = SettingsStore::load(&paths.settings).unwrap();
        settings
            .update(SettingsPatch {
                proxy: Some(ProxySettings {
                    mode: ProxyMode::Off,
                    url: None,
                }),
                ..Default::default()
            })
            .unwrap();
        let registry = ProviderRegistry::new_with_openrouter_base(paths.cache.clone(), base_url);
        AppService::new(
            paths,
            db,
            settings,
            SecretStore::with_backend(Arc::new(MemoryBackend::new())),
            registry,
        )
        .unwrap()
    }

    fn seed_openrouter_cache(service: &AppService, fetched_at: i64) {
        let free = vec![
            FreeModel {
                id: "acme/gamma-voice".into(),
                name: "Acme Gamma".into(),
                created: 300,
                voices: vec!["gamma-one".into(), "gamma-two".into()],
            },
            FreeModel {
                id: "acme/alpha-voice".into(),
                name: "Acme Alpha".into(),
                created: 200,
                voices: vec!["alpha-one".into()],
            },
        ];
        let cache = OpenRouterCache {
            fetched_at,
            top5: free.iter().map(|model| model.id.clone()).collect(),
            free,
        };
        std::fs::write(
            service.paths.cache.join("openrouter_free.json"),
            serde_json::to_vec(&cache).unwrap(),
        )
        .unwrap();
    }

    #[tokio::test]
    async fn openrouter_free_models_serves_a_fresh_cache_and_pin_sets_voice_and_models() {
        let dir = tempfile::tempdir().unwrap();
        // Dead port: a fresh cache means discovery must never touch the network.
        let service = openrouter_service(&dir, "http://127.0.0.1:9/models");
        let now = now_ms();
        seed_openrouter_cache(&service, now);

        let result = service.openrouter_free_models(false).await.unwrap();
        assert!(!result.stale);
        assert_eq!(result.fetched_at, now);
        assert_eq!(result.free_total, 2);
        let ids: Vec<&str> = result.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["acme/gamma-voice", "acme/alpha-voice"]);
        assert!(result.pinned.is_none());

        let pinned = service
            .openrouter_pin_model("acme/gamma-voice")
            .await
            .unwrap();
        let info = pinned.pinned.unwrap();
        assert_eq!(info.state, crate::providers::openrouter::PinnedState::Free);
        assert_eq!(info.name, "Acme Gamma");

        let settings = service.settings();
        assert_eq!(
            settings.providers.openrouter.pinned_model.as_deref(),
            Some("acme/gamma-voice")
        );
        assert_eq!(
            settings.providers.openrouter.pinned_model_name.as_deref(),
            Some("Acme Gamma")
        );
        assert!(settings.providers.openrouter.pinned_at.is_some());
        assert_eq!(settings.active_voice.provider, "openrouter");
        assert_eq!(settings.active_voice.voice_id, "gamma-one");
        assert_eq!(
            settings.active_voice.model.as_deref(),
            Some("acme/gamma-voice")
        );

        // The voice list now reflects the pinned model (old cache was dropped).
        let voices = service.list_voices("openrouter", false).await.unwrap();
        let voice_ids: Vec<&str> = voices.voices.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(voice_ids, ["gamma-one", "gamma-two"]);
        let card = service.status("openrouter").await.unwrap();
        assert_eq!(card.selected_model.as_deref(), Some("acme/gamma-voice"));
        assert_eq!(card.default_voice, "gamma-one");

        let switched = service
            .openrouter_pin_model("acme/alpha-voice")
            .await
            .unwrap();
        assert_eq!(switched.pinned.unwrap().id, "acme/alpha-voice");
        assert_eq!(service.settings().active_voice.voice_id, "alpha-one");

        // Only ids in the free list may be pinned.
        let err = service
            .openrouter_pin_model("acme/paid-tts")
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Unsupported);
        assert_eq!(
            service
                .settings()
                .providers
                .openrouter
                .pinned_model
                .as_deref(),
            Some("acme/alpha-voice"),
            "a rejected pin leaves the previous pin alone"
        );
    }

    #[tokio::test]
    async fn openrouter_forced_refresh_fetches_and_reports_a_vanished_pin_without_clearing_it() {
        let dir = tempfile::tempdir().unwrap();
        let body = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/openrouter/models_speech_sample.json"
        ))
        .unwrap();
        let (server, handle) = mock::spawn(
            vec![Reply {
                status: 200,
                content_type: "application/json".into(),
                body: body.into_bytes(),
            }],
            1,
        );
        let service = openrouter_service(&dir, &format!("{}/models", server.url));

        // Pin something the new snapshot no longer has.
        let mut providers = service.settings().providers;
        providers.openrouter = OpenRouterSettings {
            pinned_model: Some("acme/vanished".into()),
            pinned_model_name: Some("Vanished TTS".into()),
            pinned_at: Some(1),
        };
        service
            .update_settings(SettingsPatch {
                providers: Some(providers),
                ..Default::default()
            })
            .await
            .unwrap();

        let result = service.openrouter_free_models(true).await.unwrap();
        handle.await.unwrap();
        assert!(!result.stale);
        assert_eq!(result.models.len(), 5);
        assert_eq!(result.free_total, 5);
        assert_eq!(result.models[0].id, "acme/newest-voice");
        let info = result.pinned.unwrap();
        assert_eq!(
            info.state,
            crate::providers::openrouter::PinnedState::NoLongerFree
        );
        assert_eq!(info.name, "Vanished TTS");
        assert_eq!(
            service
                .settings()
                .providers
                .openrouter
                .pinned_model
                .as_deref(),
            Some("acme/vanished"),
            "a vanished pin is reported, never auto-deleted"
        );
        assert!(service.paths.cache.join("openrouter_free.json").is_file());

        // A fresh follow-up call is served from cache — the mock server is gone now.
        let cached = service.openrouter_free_models(false).await.unwrap();
        assert!(!cached.stale);
        assert_eq!(cached.models.len(), 5);
    }

    #[tokio::test]
    async fn openrouter_failed_refresh_serves_a_stale_cache_with_the_error_and_unknown_pin() {
        let dir = tempfile::tempdir().unwrap();
        let service = openrouter_service(&dir, "http://127.0.0.1:9/models");
        seed_openrouter_cache(&service, now_ms() - 25 * 60 * 60 * 1000);
        let mut providers = service.settings().providers;
        providers.openrouter = OpenRouterSettings {
            pinned_model: Some("acme/newer-model".into()),
            pinned_model_name: Some("Newer".into()),
            pinned_at: Some(1),
        };
        service
            .update_settings(SettingsPatch {
                providers: Some(providers),
                ..Default::default()
            })
            .await
            .unwrap();

        let result = service.openrouter_free_models(false).await.unwrap();
        assert!(result.stale);
        assert!(
            result.error.is_some(),
            "stale result carries the mapped error"
        );
        assert_eq!(result.models.len(), 2, "the cached list is still usable");
        assert_eq!(
            result.pinned.unwrap().state,
            crate::providers::openrouter::PinnedState::Unknown
        );
        assert_eq!(
            service
                .settings()
                .providers
                .openrouter
                .pinned_model
                .as_deref(),
            Some("acme/newer-model"),
            "the pin survives a stale refresh"
        );

        // With nothing cached, the same failure is a hard error.
        let dir2 = tempfile::tempdir().unwrap();
        let empty = openrouter_service(&dir2, "http://127.0.0.1:9/models");
        let err = empty.openrouter_free_models(false).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Network);
    }

    #[tokio::test]
    async fn openai_compat_card_accepts_an_optional_key_and_tests_a_keyless_server() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path().join("data")).unwrap();
        let db = Db::open_in_memory().unwrap();
        let settings = SettingsStore::load(&paths.settings).unwrap();
        settings
            .update(SettingsPatch {
                proxy: Some(ProxySettings {
                    mode: ProxyMode::Off,
                    url: None,
                }),
                ..Default::default()
            })
            .unwrap();
        let registry = ProviderRegistry::new(paths.cache.clone());
        let service = AppService::new(
            paths,
            db,
            settings,
            SecretStore::with_backend(Arc::new(MemoryBackend::new())),
            registry,
        )
        .unwrap();

        // Unconfigured → the test fails with a configuration error, not a crash.
        let unconfigured = service.test_provider("openai_compat").await.unwrap();
        assert!(!unconfigured.ok);
        assert_eq!(unconfigured.error.unwrap().code, ErrorCode::Unsupported);

        // Configure against a mock local server — no key needed.
        let (server, handle) = mock::spawn(vec![Reply::audio("audio/pcm", vec![3u8; 96])], 1);
        let mut providers = service.settings().providers;
        providers.openai_compat = OpenAiCompatSettings {
            base_url: Some(format!("{}/v1", server.url)),
            model: Some("kokoro".into()),
            voice: "af_bella".into(),
            format: "pcm".into(),
            speed: None,
        };
        service
            .update_settings(SettingsPatch {
                providers: Some(providers),
                ..Default::default()
            })
            .await
            .unwrap();

        let card = service.status("openai_compat").await.unwrap();
        assert!(!card.needs_key, "the provider is usable without a key");
        assert!(!card.has_key);
        assert_eq!(card.default_voice, "af_bella");
        let voices = service.list_voices("openai_compat", false).await.unwrap();
        assert_eq!(voices.voices.len(), 1);
        assert_eq!(voices.voices[0].id, "af_bella");

        let result = service.test_provider("openai_compat").await.unwrap();
        handle.await.unwrap();
        assert!(result.ok, "{result:?}");
        assert!(result.detail.contains("wav"), "{}", result.detail);
        assert_eq!(
            service.status("openai_compat").await.unwrap().tested_ok,
            Some(true)
        );
        let req = &server.requests()[0];
        assert_eq!(req.path, "/v1/audio/speech");
        assert_eq!(req.header("authorization"), None, "keyless request");
        assert_eq!(req.json()["model"], "kokoro");
        assert_eq!(req.json()["voice"], "af_bella");

        // A key is optional but may still be stored and cleared.
        let with_key = service
            .set_provider_key("openai_compat", "sk-optional")
            .await
            .unwrap();
        assert!(with_key.has_key);
        let cleared = service.clear_provider_key("openai_compat").await.unwrap();
        assert!(!cleared.has_key);
    }

    #[tokio::test]
    async fn the_real_gemini_card_lists_its_manifest_models() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path().join("data")).unwrap();
        let db = Db::open(&paths.db).unwrap();
        let settings = SettingsStore::load(&paths.settings).unwrap();
        let service = AppService::open(paths, db, settings).unwrap();

        let cards = service.list_providers().await;
        let edge = cards.iter().find(|card| card.id == "edge").unwrap();
        assert!(edge.models.is_empty(), "Edge has no model choice");
        let gemini = cards.iter().find(|card| card.id == "gemini").unwrap();
        let ids: Vec<&str> = gemini.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["gemini-3.8-flash-tts", "gemini-3.8-flash-lite-tts"]);
        assert!(gemini.models.iter().all(|m| !m.name.is_empty()));
    }
}
