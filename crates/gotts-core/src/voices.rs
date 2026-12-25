//! Voice lists: memory + disk cache with a stale fallback (`docs/03-providers.md` §6).
//!
//! The policy lives here, the *source* lives in the adapter:
//! - a bundled manifest (`TtsProvider::voices_are_bundled`) is never cached or stale;
//! - anything else is cached under `cache/voices/<provider>.json` for
//!   `TtsProvider::voices_ttl_ms`;
//! - a failed refresh serves the previous list with `stale: true` plus the mapped message,
//!   and only fails when there is nothing cached at all.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::cache::{CacheEntry, JsonCache, is_fresh};
use crate::error::AppError;
use crate::now_ms;
use crate::providers::{ProviderContext, TtsProvider, Voice};

/// What `list_voices` returns to the UI (`docs/02-architecture.md` §6.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct VoiceList {
    pub voices: Vec<Voice>,
    /// Served from cache because the refresh failed.
    pub stale: bool,
    /// Unix ms of the cached snapshot; `None` for bundled manifests.
    pub fetched_at: Option<i64>,
    /// Why the refresh failed, when `stale`.
    pub error: Option<String>,
}

/// Voice catalogs, keyed by provider id.
pub struct VoicesCache {
    dir: PathBuf,
    memory: Mutex<HashMap<String, CacheEntry<Vec<Voice>>>>,
}

impl VoicesCache {
    /// `dir` is `<app data>/cache/voices`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            memory: Mutex::new(HashMap::new()),
        }
    }

    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    fn file(&self, provider: &str) -> JsonCache {
        JsonCache::new(self.dir.join(format!("{provider}.json")))
    }

    /// The cached snapshot: memory first, then disk. A corrupt file reads as "no cache".
    pub fn cached(&self, provider: &str) -> Option<CacheEntry<Vec<Voice>>> {
        if let Some(entry) = self.memory.lock().unwrap().get(provider).cloned() {
            return Some(entry);
        }
        let entry = self.file(provider).load::<Vec<Voice>>()?;
        self.memory
            .lock()
            .unwrap()
            .insert(provider.to_string(), entry.clone());
        Some(entry)
    }

    /// Write a snapshot to disk and memory.
    pub fn store(&self, provider: &str, voices: &[Voice]) -> Result<i64, AppError> {
        let value = voices.to_vec();
        let entry = self.file(provider).store(&value)?;
        let fetched_at = entry.fetched_at;
        self.memory
            .lock()
            .unwrap()
            .insert(provider.to_string(), CacheEntry { fetched_at, value });
        Ok(fetched_at)
    }

    /// Drop one provider's snapshot (memory + disk).
    pub fn clear(&self, provider: &str) -> Result<(), AppError> {
        self.memory.lock().unwrap().remove(provider);
        self.file(provider).clear()
    }

    /// Cache hit → fetch → stale fallback, as described in the module docs.
    pub async fn list(
        &self,
        provider: &str,
        adapter: &dyn TtsProvider,
        ctx: &ProviderContext,
        refresh: bool,
    ) -> Result<VoiceList, AppError> {
        let provider_name = adapter.descriptor().name;

        if adapter.voices_are_bundled() {
            let voices = adapter
                .voices(ctx)
                .await
                .map_err(|err| AppError::from_provider_err(&provider_name, err))?;
            return Ok(VoiceList {
                voices,
                stale: false,
                fetched_at: None,
                error: None,
            });
        }

        let cached = self.cached(provider);
        if !refresh
            && let Some(entry) = &cached
            && is_fresh(entry.fetched_at, adapter.voices_ttl_ms(), now_ms())
        {
            return Ok(VoiceList {
                voices: entry.value.clone(),
                stale: false,
                fetched_at: Some(entry.fetched_at),
                error: None,
            });
        }

        match adapter.voices(ctx).await {
            Ok(voices) => {
                let fetched_at = match self.store(provider, &voices) {
                    Ok(fetched_at) => Some(fetched_at),
                    Err(err) => {
                        // A read-only or full disk must not break voice selection.
                        tracing::warn!(provider, error = %err, "could not write the voice cache");
                        Some(now_ms())
                    }
                };
                Ok(VoiceList {
                    voices,
                    stale: false,
                    fetched_at,
                    error: None,
                })
            }
            Err(err) => {
                let app_err = AppError::from_provider_err(&provider_name, err);
                match cached {
                    Some(entry) => Ok(VoiceList {
                        voices: entry.value,
                        stale: true,
                        fetched_at: Some(entry.fetched_at),
                        error: Some(app_err.message),
                    }),
                    None => Err(app_err),
                }
            }
        }
    }
}

impl std::fmt::Debug for VoicesCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoicesCache")
            .field("dir", &self.dir)
            .field(
                "cached",
                &self.memory.lock().unwrap().keys().collect::<Vec<_>>(),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{ErrorCode, ProviderError};
    use crate::providers::http;
    use crate::providers::{
        Caps, ChunkRequest, ChunkSink, ProviderConfig, ProviderDescriptor, Tier,
    };
    use crate::settings::ProxySettings;
    use async_trait::async_trait;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FakeAdapter {
        bundled: bool,
        calls: AtomicUsize,
        voices: Mutex<Result<Vec<Voice>, String>>,
    }

    impl FakeAdapter {
        fn new(bundled: bool) -> Self {
            Self {
                bundled,
                calls: AtomicUsize::new(0),
                voices: Mutex::new(Ok(vec![voice("a"), voice("b")])),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        fn set_voices(&self, voices: Vec<Voice>) {
            *self.voices.lock().unwrap() = Ok(voices);
        }

        fn fail(&self, message: &str) {
            *self.voices.lock().unwrap() = Err(message.to_string());
        }
    }

    #[async_trait]
    impl TtsProvider for FakeAdapter {
        fn default_voice(&self) -> &str {
            "a"
        }

        fn descriptor(&self) -> ProviderDescriptor {
            ProviderDescriptor {
                id: "fake".into(),
                name: "Fake".into(),
                tier: Tier::Keyless,
                needs_key: false,
                caps: Caps::none(),
                note: String::new(),
                docs_url: None,
            }
        }

        async fn voices(&self, _ctx: &ProviderContext) -> Result<Vec<Voice>, ProviderError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match &*self.voices.lock().unwrap() {
                Ok(voices) => Ok(voices.clone()),
                Err(message) => Err(ProviderError::Network(message.clone())),
            }
        }

        fn voices_are_bundled(&self) -> bool {
            self.bundled
        }

        async fn synthesize(
            &self,
            _ctx: &ProviderContext,
            _req: ChunkRequest<'_>,
            _sink: &dyn ChunkSink,
        ) -> Result<crate::audio::ChunkEncoding, ProviderError> {
            Err(ProviderError::Unsupported("not used in these tests".into()))
        }
    }

    fn voice(id: &str) -> Voice {
        Voice {
            id: id.into(),
            name: id.to_uppercase(),
            lang: Some("en-US".into()),
            gender: None,
            tags: vec!["News".into()],
        }
    }

    fn context() -> ProviderContext {
        ProviderContext {
            http: http::build_client(&ProxySettings {
                mode: crate::settings::ProxyMode::Off,
                url: None,
            })
            .unwrap(),
            api_key: None,
            provider_cfg: ProviderConfig::default(),
            proxy_url: None,
        }
    }

    fn cache() -> (tempfile::TempDir, VoicesCache) {
        let dir = tempfile::tempdir().unwrap();
        let cache = VoicesCache::new(dir.path().join("cache/voices"));
        (dir, cache)
    }

    #[tokio::test]
    async fn a_fresh_cache_is_served_without_fetching() {
        let (_dir, cache) = cache();
        let adapter = FakeAdapter::new(false);
        let ctx = context();

        let first = cache.list("fake", &adapter, &ctx, false).await.unwrap();
        assert_eq!(first.voices.len(), 2);
        assert!(!first.stale);
        assert!(first.fetched_at.is_some());
        assert_eq!(adapter.calls(), 1);

        // A newer catalog on the "server" must not show up until the TTL expires.
        adapter.set_voices(vec![voice("c")]);
        let second = cache.list("fake", &adapter, &ctx, false).await.unwrap();
        assert_eq!(second, first);
        assert_eq!(adapter.calls(), 1, "a fresh cache is not refetched");
    }

    #[tokio::test]
    async fn refresh_bypasses_a_fresh_cache() {
        let (_dir, cache) = cache();
        let adapter = FakeAdapter::new(false);
        let ctx = context();

        cache.list("fake", &adapter, &ctx, false).await.unwrap();
        adapter.set_voices(vec![voice("c")]);
        let refreshed = cache.list("fake", &adapter, &ctx, true).await.unwrap();

        assert_eq!(adapter.calls(), 2);
        assert_eq!(refreshed.voices, vec![voice("c")]);
        assert!(!refreshed.stale);
        assert!(refreshed.error.is_none());

        // The refresh is persisted, so the next read is a cache hit.
        let cached = cache.list("fake", &adapter, &ctx, false).await.unwrap();
        assert_eq!(adapter.calls(), 2);
        assert_eq!(cached.voices, vec![voice("c")]);
    }

    #[tokio::test]
    async fn a_failed_refresh_falls_back_to_the_stale_cache() {
        let (_dir, cache) = cache();
        let adapter = FakeAdapter::new(false);
        let ctx = context();

        cache.list("fake", &adapter, &ctx, false).await.unwrap();
        adapter.fail("connection reset");
        let stale = cache.list("fake", &adapter, &ctx, true).await.unwrap();

        assert!(stale.stale);
        assert_eq!(stale.voices.len(), 2, "the previous list is still usable");
        assert_eq!(
            stale.error.as_deref(),
            Some("Couldn't reach Fake. Check your connection or proxy.")
        );
        assert!(stale.fetched_at.is_some());
    }

    #[tokio::test]
    async fn a_failed_fetch_with_nothing_cached_is_an_error() {
        let (_dir, cache) = cache();
        let adapter = FakeAdapter::new(false);
        adapter.fail("connection reset");

        let err = cache
            .list("fake", &adapter, &context(), false)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Network);
        assert!(err.retryable);
    }

    #[tokio::test]
    async fn an_expired_cache_is_refetched() {
        let (dir, cache) = cache();
        let adapter = FakeAdapter::new(false);
        let ctx = context();

        // A snapshot from 2020: far past any TTL.
        let file = dir.path().join("cache/voices/fake.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            serde_json::to_vec(&CacheEntry {
                fetched_at: 1_577_836_800_000,
                value: vec![voice("old")],
            })
            .unwrap(),
        )
        .unwrap();

        let list = cache.list("fake", &adapter, &ctx, false).await.unwrap();
        assert_eq!(adapter.calls(), 1);
        assert_eq!(list.voices, vec![voice("a"), voice("b")]);
        assert!(!list.stale);
    }

    #[tokio::test]
    async fn a_corrupt_cache_file_is_refetched() {
        let (dir, cache) = cache();
        let adapter = FakeAdapter::new(false);
        let ctx = context();

        let file = dir.path().join("cache/voices/fake.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"{ not json").unwrap();

        let list = cache.list("fake", &adapter, &ctx, false).await.unwrap();
        assert_eq!(adapter.calls(), 1);
        assert_eq!(list.voices.len(), 2);

        // …and the good snapshot replaced the corrupt one.
        let reread = cache.list("fake", &adapter, &ctx, false).await.unwrap();
        assert_eq!(adapter.calls(), 1);
        assert_eq!(reread.voices.len(), 2);
    }

    #[tokio::test]
    async fn bundled_voices_are_never_cached() {
        let (dir, cache) = cache();
        let adapter = FakeAdapter::new(true);
        let ctx = context();

        let first = cache.list("fake", &adapter, &ctx, false).await.unwrap();
        assert!(!first.stale);
        assert_eq!(first.fetched_at, None);
        assert_eq!(adapter.calls(), 1);

        adapter.set_voices(vec![voice("c")]);
        let second = cache.list("fake", &adapter, &ctx, false).await.unwrap();
        assert_eq!(adapter.calls(), 2, "a manifest is always read fresh");
        assert_eq!(second.voices, vec![voice("c")]);
        assert!(
            !dir.path().join("cache/voices/fake.json").exists(),
            "nothing is written for a bundled manifest"
        );
    }

    #[tokio::test]
    async fn clear_forgets_the_snapshot() {
        let (_dir, cache) = cache();
        let adapter = FakeAdapter::new(false);
        let ctx = context();

        cache.list("fake", &adapter, &ctx, false).await.unwrap();
        assert!(cache.cached("fake").is_some());

        cache.clear("fake").unwrap();
        assert!(cache.cached("fake").is_none());
        cache.clear("fake").expect("clearing twice is fine");

        cache.list("fake", &adapter, &ctx, false).await.unwrap();
        assert_eq!(adapter.calls(), 2);
    }

    #[test]
    fn voice_list_serializes_as_camel_case() {
        let list = VoiceList {
            voices: vec![voice("a")],
            stale: true,
            fetched_at: Some(42),
            error: Some("nope".into()),
        };
        let json = serde_json::to_value(&list).unwrap();
        assert!(json.get("fetchedAt").is_some());
        assert_eq!(json["voices"][0]["tags"][0], "News");
        assert_eq!(json["stale"], true);
    }
}
