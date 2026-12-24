//! Provider capability model, traits and registry (`docs/03-providers.md` §1, §3).
//!
//! Rules that keep this layer honest:
//! - The UI reads **capabilities**, never `if provider == "gemini"`.
//! - An adapter transforms `(ctx, req) → bytes + events` or a typed [`ProviderError`].
//!   It must not know about jobs, clips, SQLite, files or Tauri.
//! - Chunking, pacing, retry, concatenation and WAV writing belong to the engine.
//! - A capability flag is `true` only when the adapter implements it.

pub mod edge;
pub mod gemini;
pub mod http;
pub mod openai_compat;
pub mod openrouter;
pub mod speech;

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::error::ProviderError;

/// The engine's encoding enum lives with the assembler; re-exported here because adapters
/// announce it (`docs/03-providers.md` §1).
pub use crate::audio::ChunkEncoding;

/// An API key.
///
/// Never logged, never serialized: `Debug`/`Display` print a placeholder and there is no
/// `Serialize` impl. The only way to read the value is [`Secret::expose`], and call sites
/// are auth headers.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Read the raw key — only for building an auth header.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// How a provider is accessed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// No account, no key (Edge).
    Keyless,
    /// Bring your own key.
    Byok,
}

/// What a provider can do. Read by the UI (which controls to show) and by the engine
/// (`max_chars` for chunking).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Caps {
    /// Audio bytes arrive incrementally while generating.
    pub streaming: bool,
    /// Free-form delivery instructions (Gemini `speech_metadata.style`).
    pub style_prompt: bool,
    /// Playback-rate control at synthesis time.
    pub speed: bool,
    /// Pitch control (Edge prosody only).
    pub pitch: bool,
    /// Emits word/sentence boundary events.
    pub word_timings: bool,
    /// Reserved — no UI in v2.
    pub multi_speaker: bool,
    /// Reserved — no UI in v2.
    pub voice_clone: bool,
    /// Per-request text limit used by `text::split_chunks`.
    pub max_chars: usize,
}

impl Caps {
    /// The flags every adapter starts from: nothing supported.
    pub const fn none() -> Self {
        Self {
            streaming: false,
            style_prompt: false,
            speed: false,
            pitch: false,
            word_timings: false,
            multi_speaker: false,
            voice_clone: false,
            max_chars: 4000,
        }
    }
}

/// Static description of a provider, shown on the Providers card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDescriptor {
    pub id: String,
    pub name: String,
    pub tier: Tier,
    pub needs_key: bool,
    pub caps: Caps,
    /// One-liner shown on the Providers card.
    pub note: String,
    pub docs_url: Option<String>,
}

/// One selectable voice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Voice {
    /// Provider voice id (Edge `en-US-AriaNeural`, Gemini `Kore`).
    pub id: String,
    /// Display name.
    pub name: String,
    /// BCP-47 locale, or `None` for multilingual voices.
    pub lang: Option<String>,
    /// `"Female"` | `"Male"` | `None`.
    pub gender: Option<String>,
    /// `["News"]`, `["Firm"]`, …
    pub tags: Vec<String>,
}

/// One model the user may pick for a provider (the Providers page's model select).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    pub id: String,
    pub name: String,
    pub note: String,
}

/// One chunk, ready to synthesize.
#[derive(Debug, Clone, Copy)]
pub struct ChunkRequest<'a> {
    /// Already normalized text for this chunk.
    pub text: &'a str,
    pub voice_id: &'a str,
    /// Only used when `caps.style_prompt`.
    pub style: Option<&'a str>,
    /// `0.75..=2.0`; adapters clamp to their own range.
    pub speed: Option<f32>,
    /// Only used when `caps.pitch`.
    pub pitch_hz: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum BoundaryKind {
    Word,
    Sentence,
}

/// One word/sentence timing, kept in memory only in v2.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Boundary {
    pub text: String,
    pub offset_ms: u64,
    pub duration_ms: u64,
    pub kind: BoundaryKind,
}

/// What an adapter emits while synthesizing.
#[derive(Clone, Debug)]
pub enum SynthEvent {
    /// Raw bytes in the encoding announced by `Meta`.
    Audio { bytes: Bytes },
    /// Always the first event — the engine builds its assembler from it.
    Meta { encoding: ChunkEncoding },
    Boundary {
        text: String,
        offset_ms: u64,
        duration_ms: u64,
        kind: BoundaryKind,
    },
}

/// Where an adapter pushes events. Implemented by the engine (writes to the assembler) and
/// by tests (collects into a `Vec`).
pub trait ChunkSink: Send + Sync {
    fn emit(&self, event: SynthEvent);
}

/// Non-secret per-provider settings, resolved by the service from `settings.json`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProviderConfig {
    pub model: Option<String>,
    pub base_url: Option<String>,
    /// `pcm` | `mp3` | `wav` for OpenAI-compatible servers.
    pub format: Option<String>,
    /// User-typed voice for `openai_compat`.
    pub voice: Option<String>,
    /// `openai_compat`: `Some` when "Send speed" is enabled (value = fallback speed).
    pub speed: Option<f32>,
}

/// Everything an adapter may need for one call. The key is read from the keychain
/// just-in-time per request, so removing a key takes effect immediately.
#[derive(Clone, Debug)]
pub struct ProviderContext {
    /// Shared, proxy-configured HTTP client.
    pub http: reqwest::Client,
    pub api_key: Option<Secret>,
    pub provider_cfg: ProviderConfig,
    /// Proxy for adapters that cannot use `reqwest` (Edge's WebSocket).
    pub proxy_url: Option<String>,
}

/// A TTS provider adapter.
#[async_trait]
pub trait TtsProvider: Send + Sync {
    fn descriptor(&self) -> ProviderDescriptor;

    /// Voice catalog: network (Edge) or a static manifest (Gemini).
    async fn voices(&self, ctx: &ProviderContext) -> Result<Vec<Voice>, ProviderError>;

    /// A voice id that is known to exist. Used by connection tests when the active voice
    /// belongs to a different provider, so a test never fails on a stale selection.
    fn default_voice(&self) -> &str;

    /// The voice a connection test or provider switch should use when the active voice
    /// belongs elsewhere. Defaults to [`TtsProvider::default_voice`]; providers whose
    /// "default" depends on settings (a pinned model's first voice, the typed voice of
    /// an OpenAI-compatible server) override it.
    fn preferred_voice(&self, _cfg: &ProviderConfig) -> String {
        self.default_voice().to_string()
    }

    /// Whether a key may be stored for this provider. True whenever `needs_key`; an
    /// adapter whose key is optional (OpenAI-compatible) also accepts one.
    fn accepts_key(&self) -> bool {
        self.descriptor().needs_key
    }

    /// Models the UI may offer. Empty = the provider has no model choice (Edge).
    fn models(&self) -> Vec<ModelOption> {
        Vec::new()
    }

    /// Disk-cache TTL for [`TtsProvider::voices`], in milliseconds
    /// (`docs/03-providers.md` §6). Ignored when [`TtsProvider::voices_are_bundled`].
    fn voices_ttl_ms(&self) -> i64 {
        crate::cache::TTL_7D_MS
    }

    /// `true` when [`TtsProvider::voices`] is served from a bundled manifest: the list can
    /// never change at runtime, so it is neither cached on disk nor reported stale.
    fn voices_are_bundled(&self) -> bool {
        false
    }

    /// Synthesize ONE chunk. Emits `Meta` once, then `Audio` (and optional `Boundary`)
    /// events, and returns the encoding.
    async fn synthesize(
        &self,
        ctx: &ProviderContext,
        req: ChunkRequest<'_>,
        sink: &dyn ChunkSink,
    ) -> Result<ChunkEncoding, ProviderError>;
}

/// All compiled-in adapters. Building it is cheap — no network, no keychain.
pub struct ProviderRegistry {
    providers: Vec<Arc<dyn TtsProvider>>,
    /// Discovery cache shared by the OpenRouter adapter and the service. `None` for
    /// registries built from test adapters.
    openrouter_cache: Option<openrouter::SharedOpenRouterCache>,
}

impl ProviderRegistry {
    /// `cache_dir` is `<app data>/cache`; OpenRouter's discovery cache lives there
    /// (`docs/04` §5).
    pub fn new(cache_dir: impl Into<std::path::PathBuf>) -> Self {
        let openrouter_cache: openrouter::SharedOpenRouterCache =
            Arc::new(openrouter::OpenRouterCacheStore::new(
                cache_dir.into().join(openrouter::discovery::CACHE_FILE),
            ));
        Self::with_openrouter_cache(openrouter_cache)
    }

    /// Same adapters, but discovery talks to `base_url` instead of OpenRouter — lets
    /// service tests exercise refresh/stale paths against a loopback server.
    #[cfg(test)]
    pub fn new_with_openrouter_base(
        cache_dir: impl Into<std::path::PathBuf>,
        base_url: &str,
    ) -> Self {
        let openrouter_cache: openrouter::SharedOpenRouterCache =
            Arc::new(openrouter::OpenRouterCacheStore::with_base_url(
                cache_dir.into().join(openrouter::discovery::CACHE_FILE),
                base_url,
            ));
        Self::with_openrouter_cache(openrouter_cache)
    }

    fn with_openrouter_cache(openrouter_cache: openrouter::SharedOpenRouterCache) -> Self {
        let providers: Vec<Arc<dyn TtsProvider>> = vec![
            Arc::new(edge::EdgeProvider::new()),
            Arc::new(gemini::GeminiProvider::new()),
            Arc::new(openrouter::OpenRouterProvider::new(Arc::clone(
                &openrouter_cache,
            ))),
            Arc::new(openai_compat::OpenAiCompatProvider::new()),
        ];
        Self {
            providers,
            openrouter_cache: Some(openrouter_cache),
        }
    }

    /// Build a registry from explicit adapters (tests, and later a plugin loader).
    pub fn from_providers(providers: Vec<Arc<dyn TtsProvider>>) -> Self {
        Self {
            providers,
            openrouter_cache: None,
        }
    }

    /// The OpenRouter discovery cache, when this registry has the real adapters.
    pub fn openrouter_cache(&self) -> Option<&openrouter::SharedOpenRouterCache> {
        self.openrouter_cache.as_ref()
    }

    pub fn all(&self) -> &[Arc<dyn TtsProvider>] {
        &self.providers
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn TtsProvider>> {
        self.providers
            .iter()
            .find(|provider| provider.descriptor().id == id)
            .cloned()
    }

    pub fn descriptors(&self) -> Vec<ProviderDescriptor> {
        self.providers
            .iter()
            .map(|provider| provider.descriptor())
            .collect()
    }
}

impl fmt::Debug for ProviderRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderRegistry")
            .field("providers", &self.descriptors())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_never_print_their_value() {
        let secret = Secret::new("sk-live-123");
        assert_eq!(format!("{secret:?}"), "Secret(<redacted>)");
        assert_eq!(format!("{secret}"), "<redacted>");
        assert_eq!(secret.expose(), "sk-live-123");
        assert!(!secret.is_empty());
        assert!(Secret::new("  ").is_empty());
    }

    #[test]
    fn registry_exposes_the_p2_and_p4_providers_in_order() {
        let registry = ProviderRegistry::new(std::env::temp_dir().join("gotts-registry-test"));
        let ids: Vec<String> = registry.descriptors().into_iter().map(|d| d.id).collect();
        assert_eq!(ids, ["edge", "gemini", "openrouter", "openai_compat"]);

        let edge_adapter = registry.get("edge").unwrap();
        assert!(!edge_adapter.voices_are_bundled());
        assert_eq!(edge_adapter.voices_ttl_ms(), crate::cache::TTL_7D_MS);
        let edge = edge_adapter.descriptor();
        assert_eq!(edge.tier, Tier::Keyless);
        assert!(!edge.needs_key);
        assert!(edge.caps.streaming);
        assert!(edge.caps.speed);
        assert!(edge.caps.pitch);
        assert!(edge.caps.word_timings);
        assert!(!edge.caps.style_prompt);
        assert_eq!(edge.caps.max_chars, 3000);

        let gemini_adapter = registry.get("gemini").unwrap();
        assert!(
            gemini_adapter.voices_are_bundled(),
            "a bundled manifest is never cached or reported stale"
        );
        let gemini = gemini_adapter.descriptor();
        assert_eq!(gemini.tier, Tier::Byok);
        assert!(gemini.needs_key);
        assert!(gemini.caps.streaming);
        assert!(gemini.caps.style_prompt);
        assert!(!gemini.caps.speed);
        assert_eq!(gemini.caps.max_chars, 4000);

        let openrouter = registry.get("openrouter").unwrap();
        assert!(
            !openrouter.voices_are_bundled(),
            "the pinned model's voices live in the discovery cache"
        );
        assert_eq!(openrouter.voices_ttl_ms(), crate::cache::TTL_24H_MS);
        assert!(openrouter.accepts_key());
        assert_eq!(
            openrouter.preferred_voice(&ProviderConfig::default()),
            "",
            "no static default voice — it depends on the pinned model"
        );

        let compat = registry.get("openai_compat").unwrap();
        assert!(
            compat.voices_are_bundled(),
            "a single configured voice is never cached"
        );
        assert!(
            compat.accepts_key(),
            "the key is optional but may still be stored"
        );
        assert!(!compat.descriptor().needs_key);
        assert_eq!(compat.default_voice(), "alloy");
        assert!(registry.openrouter_cache().is_some());
    }

    #[test]
    fn caps_serialize_as_camel_case() {
        let json = serde_json::to_value(Caps::none()).unwrap();
        assert!(json.get("stylePrompt").is_some());
        assert!(json.get("maxChars").is_some());
        assert!(json.get("wordTimings").is_some());
    }
}
