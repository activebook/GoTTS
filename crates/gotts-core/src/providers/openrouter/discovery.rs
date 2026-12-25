//! OpenRouter free speech-model discovery (`docs/05-algorithms.md` §8).
//!
//! OpenRouter rotates which `:free` speech models exist, so nothing here is hardcoded:
//! the list is fetched from the public models endpoint, filtered to models whose pricing
//! is all zero and which declare at least one voice, ranked newest-first and capped to
//! five. The full free list + the top-5 ids are cached in `cache/openrouter_free.json`
//! for 24 h with a stale-on-error fallback (same policy as voice lists, §6.3).
//!
//! Pure functions (`is_free`, `parse_free_models`, `build_result`) hold the rules so
//! they are unit-tested against a fixture; `fetch_free_models` is the thin network edge.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

use crate::cache::{TTL_24H_MS, is_fresh};
use crate::error::{AppError, ProviderError};
use crate::providers::Secret;
use crate::providers::http;
use crate::settings::OpenRouterSettings;

/// Public models endpoint. `?output_modalities=speech` narrows it to speech models.
pub const MODELS_URL: &str = "https://openrouter.ai/api/v1/models";
/// File name under `cache/`.
pub const CACHE_FILE: &str = "openrouter_free.json";
/// Cache lifetime (`docs/04` §5).
pub const TTL_MS: i64 = TTL_24H_MS;
/// How many free models the UI shows.
pub const TOP_N: usize = 5;
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

/// One free speech model from OpenRouter (`docs/05` §8.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FreeModel {
    pub id: String,
    pub name: String,
    /// Unix seconds — OpenRouter's `created` field.
    pub created: i64,
    /// `supported_voices`, non-empty by construction (`is_free`).
    pub voices: Vec<String>,
}

/// What happened to the user's pinned model (`docs/05` §8.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "kebab-case")]
pub enum PinnedState {
    /// The pinned id is in the current free list.
    Free,
    /// A fresh snapshot no longer contains the pinned id. The pin is kept.
    NoLongerFree,
    /// The snapshot is stale (refresh failed), so we cannot tell.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PinnedInfo {
    pub id: String,
    pub name: String,
    pub state: PinnedState,
}

/// Wire shape of `openrouter_free_models` / `openrouter_pin_model`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FreeModelsResult {
    /// Top free models, newest first (≤ 5).
    pub models: Vec<FreeModel>,
    /// How many free speech models exist in total (not just the top 5).
    pub free_total: usize,
    /// Unix ms when the snapshot was fetched.
    pub fetched_at: i64,
    /// Served from cache because the refresh failed.
    pub stale: bool,
    pub pinned: Option<PinnedInfo>,
    /// Why the refresh failed, when `stale`.
    pub error: Option<String>,
}

/// File shape of `cache/openrouter_free.json` (`docs/04` §5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OpenRouterCache {
    pub fetched_at: i64,
    /// Every free model, ranked (same order as the API ranking).
    pub free: Vec<FreeModel>,
    /// Ids of the top 5 (subset of `free`).
    pub top5: Vec<String>,
}

// ── pure rules ────────────────────────────────────────────────────────────────

/// Is this raw model a *free speech* model we can use (`docs/05` §8.2)?
///
/// - `pricing` is an object with at least one value, every value is zero (JSON numbers
///   or numeric strings; `null` is ignored; anything non-numeric makes it *not* free —
///   we never call a model free on pricing we don't understand);
/// - `supported_voices` is a non-empty array of strings;
/// - `id` is a non-empty string.
pub fn is_free(model: &Value) -> bool {
    let Some(id) = model.get("id").and_then(Value::as_str) else {
        return false;
    };
    if id.trim().is_empty() {
        return false;
    }
    let Some(pricing) = model.get("pricing").and_then(Value::as_object) else {
        return false;
    };
    if pricing.is_empty() {
        return false;
    }
    let all_zero = pricing.values().all(|value| match value {
        Value::Null => true,
        Value::Number(number) => number.as_f64() == Some(0.0),
        Value::String(text) => text.trim().parse::<f64>().is_ok_and(|parsed| parsed == 0.0),
        _ => false,
    });
    if !all_zero {
        return false;
    }
    model
        .get("supported_voices")
        .and_then(Value::as_array)
        .is_some_and(|voices| {
            !voices.is_empty()
                && voices
                    .iter()
                    .all(|voice| voice.as_str().is_some_and(|v| !v.trim().is_empty()))
        })
}

/// Filter, dedupe (first wins), rank (`created` DESC, `id` ASC). Returns the whole free
/// list — `freeTotal` is its length and the top 5 are its first five.
pub fn parse_free_models(payload: &Value) -> Vec<FreeModel> {
    let Some(data) = payload.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut free: Vec<FreeModel> = Vec::new();
    for raw in data {
        if !is_free(raw) {
            continue;
        }
        let id = raw["id"].as_str().unwrap_or_default().trim().to_string();
        if !seen.insert(id.clone()) {
            continue; // duplicate id — first one wins
        }
        let name = raw
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(&id)
            .to_string();
        let created = raw.get("created").and_then(Value::as_i64).unwrap_or(0);
        let voices = raw["supported_voices"]
            .as_array()
            .map(|voices| {
                voices
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|voice| !voice.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        free.push(FreeModel {
            id,
            name,
            created,
            voices,
        });
    }
    free.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| a.id.cmp(&b.id)));
    free
}

/// Compute the result the UI renders from a cache snapshot + the current pin.
///
/// `stale` means the snapshot came from cache after a failed refresh: a pinned id that is
/// not in it is `unknown`, never `no-longer-free`. A fresh snapshot that lacks the pin is
/// `no-longer-free` — and the pin itself is never cleared here.
pub fn build_result(
    cache: &OpenRouterCache,
    stale: bool,
    error: Option<String>,
    pin: &OpenRouterSettings,
) -> FreeModelsResult {
    let models: Vec<FreeModel> = if cache.top5.is_empty() {
        cache.free.iter().take(TOP_N).cloned().collect()
    } else {
        cache
            .top5
            .iter()
            .filter_map(|id| cache.free.iter().find(|model| &model.id == id).cloned())
            .take(TOP_N)
            .collect()
    };
    let pinned = pin
        .pinned_model
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(|id| {
            let in_free = cache.free.iter().any(|model| model.id == id);
            let state = if in_free {
                PinnedState::Free
            } else if stale {
                PinnedState::Unknown
            } else {
                PinnedState::NoLongerFree
            };
            let name = pin
                .pinned_model_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(id)
                .to_string();
            PinnedInfo {
                id: id.to_string(),
                name,
                state,
            }
        });
    FreeModelsResult {
        models,
        free_total: cache.free.len(),
        fetched_at: cache.fetched_at,
        stale,
        pinned,
        error,
    }
}

// ── cache store ───────────────────────────────────────────────────────────────

/// `cache/openrouter_free.json` plus a memory copy. Shared between the adapter (which
/// reads a pinned model's voices from it) and the service (which refreshes it).
pub struct OpenRouterCacheStore {
    path: PathBuf,
    /// Base models URL — overridable in tests to point at a local mock server.
    base_url: String,
    memory: Mutex<Option<OpenRouterCache>>,
}

impl OpenRouterCacheStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            base_url: MODELS_URL.to_string(),
            memory: Mutex::new(None),
        }
    }

    #[cfg(test)]
    pub fn with_base_url(path: impl Into<PathBuf>, base_url: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            base_url: base_url.into(),
            memory: Mutex::new(None),
        }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// The models endpoint this store fetches from (`MODELS_URL` in production).
    pub fn models_url(&self) -> &str {
        &self.base_url
    }

    /// Memory first, then disk. A missing or corrupt file reads as "no cache".
    pub fn load(&self) -> Option<OpenRouterCache> {
        if let Some(cache) = self.memory.lock().unwrap().as_ref() {
            return Some(cache.clone());
        }
        let bytes = fs::read(&self.path).ok()?;
        let cache: OpenRouterCache = match serde_json::from_slice(&bytes) {
            Ok(cache) => cache,
            Err(err) => {
                tracing::warn!(path = %self.path.display(), %err, "openrouter_free.json is unreadable; ignoring");
                return None;
            }
        };
        *self.memory.lock().unwrap() = Some(cache.clone());
        Some(cache)
    }

    /// Atomic write (temp + rename) and update the memory copy.
    pub fn store(&self, cache: &OpenRouterCache) -> Result<(), AppError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec(cache).map_err(AppError::local)?;
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, &json)?;
        fs::rename(&tmp, &self.path)?;
        *self.memory.lock().unwrap() = Some(cache.clone());
        Ok(())
    }

    /// Replace the memory copy without touching disk — tests only.
    #[cfg(test)]
    pub fn seed_memory(&self, cache: OpenRouterCache) {
        *self.memory.lock().unwrap() = Some(cache);
    }
}

impl std::fmt::Debug for OpenRouterCacheStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenRouterCacheStore")
            .field("path", &self.path)
            .finish()
    }
}

/// Shared handle used by the registry, the adapter and the service.
pub type SharedOpenRouterCache = Arc<OpenRouterCacheStore>;

// ── network edge ──────────────────────────────────────────────────────────────

/// Fetch the free speech models. The endpoint is public; the key is sent when present
/// (higher limits, and a 401 here still means "your key is bad").
pub async fn fetch_free_models(
    http: &reqwest::Client,
    base_url: &str,
    api_key: Option<&Secret>,
) -> Result<Vec<FreeModel>, ProviderError> {
    let url = format!(
        "{}?output_modalities=speech",
        base_url.trim_end_matches('/')
    );
    let mut request = http
        .get(&url)
        .timeout(FETCH_TIMEOUT)
        .header("accept", "application/json")
        .header("user-agent", http::user_agent());
    if let Some(key) = api_key.filter(|key| !key.is_empty()) {
        request = request.bearer_auth(key.expose().trim());
    }
    let response = request
        .send()
        .await
        .map_err(|err| http::network_error(&err))?;
    if !response.status().is_success() {
        let status = response.status();
        let retry_after = http::retry_after_ms(&response);
        let body = http::read_error_body(response).await;
        return Err(http::map_status(status, &body, retry_after));
    }
    let bytes: Bytes = response
        .bytes()
        .await
        .map_err(|err| http::network_error(&err))?;
    let payload: Value = serde_json::from_slice(&bytes).map_err(|err| ProviderError::Upstream {
        status: 200,
        body: format!("OpenRouter models response is not JSON: {err}"),
    })?;
    Ok(parse_free_models(&payload))
}

/// True while `cache.fetched_at` is younger than the 24 h TTL.
pub fn is_cache_fresh(cache: &OpenRouterCache, now_ms: i64) -> bool {
    is_fresh(cache.fetched_at, TTL_MS, now_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        serde_json::from_str(include_str!(
            "../../../tests/fixtures/openrouter/models_speech_sample.json"
        ))
        .unwrap()
    }

    #[test]
    fn fixture_filters_to_free_models_with_voices() {
        let free = parse_free_models(&fixture());
        let ids: Vec<&str> = free.iter().map(|m| m.id.as_str()).collect();
        // 5 free in the fixture; paid, voiceless and non-numeric-priced models are out.
        assert_eq!(free.len(), 5, "{ids:?}");
        assert!(!ids.contains(&"acme/paid-tts"));
        assert!(!ids.contains(&"acme/free-without-voices"));
        assert!(!ids.contains(&"acme/weird-pricing"));
        assert!(!ids.contains(&"acme/numeric-zero-but-paid"));
    }

    #[test]
    fn ranking_is_created_desc_then_id_asc_and_deduped() {
        let free = parse_free_models(&fixture());
        // Two models share created=1700000300: id ASC puts "acme/alpha-voice" first.
        let created: Vec<i64> = free.iter().map(|m| m.created).collect();
        assert!(created.windows(2).all(|w| w[0] >= w[1]), "{created:?}");
        let tie: Vec<&str> = free
            .iter()
            .filter(|m| m.created == 1_700_000_300)
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(tie, vec!["acme/alpha-voice", "acme/beta-voice"]);
        assert_eq!(free[0].id, "acme/newest-voice");
        // Duplicate id appears twice in the fixture; only the first survives.
        assert_eq!(
            free.iter().filter(|m| m.id == "acme/newest-voice").count(),
            1
        );
        // First occurrence wins: its name is "Newest Voice".
        assert_eq!(free[0].name, "Newest Voice");
    }

    #[test]
    fn is_free_edge_cases() {
        assert!(!is_free(&json!({"id": "x"})));
        assert!(!is_free(
            &json!({"id": "", "pricing": {"prompt": "0"}, "supported_voices": ["a"]})
        ));
        assert!(!is_free(
            &json!({"id": "x", "pricing": {}, "supported_voices": ["a"]})
        ));
        assert!(!is_free(
            &json!({"id": "x", "pricing": {"prompt": 0}, "supported_voices": []})
        ));
        // null pricing values are ignored; number 0 and string "0" are both zero.
        assert!(is_free(&json!({
            "id": "x",
            "pricing": {"prompt": "0", "completion": 0, "image": null},
            "supported_voices": ["a"]
        })));
        // A non-numeric price is unknown, not free.
        assert!(!is_free(&json!({
            "id": "x",
            "pricing": {"prompt": "0", "request": "free"},
            "supported_voices": ["a"]
        })));
    }

    fn cache_of(free: Vec<FreeModel>) -> OpenRouterCache {
        let top5 = free.iter().take(TOP_N).map(|m| m.id.clone()).collect();
        OpenRouterCache {
            fetched_at: 1_000,
            free,
            top5,
        }
    }

    fn model(id: &str, created: i64) -> FreeModel {
        FreeModel {
            id: id.into(),
            name: id.into(),
            created,
            voices: vec!["v1".into()],
        }
    }

    fn pin(id: Option<&str>) -> OpenRouterSettings {
        OpenRouterSettings {
            pinned_model: id.map(str::to_string),
            pinned_model_name: id.map(|id| format!("Saved {id}")),
            pinned_at: id.map(|_| 42),
        }
    }

    #[test]
    fn build_result_reports_every_pinned_state() {
        let cache = cache_of(vec![model("a", 3), model("b", 2)]);

        let none = build_result(&cache, false, None, &pin(None));
        assert!(none.pinned.is_none());
        assert_eq!(none.models.len(), 2);
        assert_eq!(none.free_total, 2);

        let free = build_result(&cache, false, None, &pin(Some("a")));
        assert_eq!(free.pinned.unwrap().state, PinnedState::Free);

        // Fresh snapshot missing the pin → no-longer-free, name from settings.
        let gone = build_result(&cache, false, None, &pin(Some("z")));
        let pinned = gone.pinned.unwrap();
        assert_eq!(pinned.state, PinnedState::NoLongerFree);
        assert_eq!(pinned.name, "Saved z");
        // The pin is still reported — never auto-deleted.
        assert_eq!(pin(Some("z")).pinned_model.as_deref(), Some("z"));

        // Stale snapshot missing the pin → unknown, not no-longer-free.
        let unknown = build_result(&cache, true, Some("offline".into()), &pin(Some("z")));
        let pinned = unknown.pinned.unwrap();
        assert_eq!(pinned.state, PinnedState::Unknown);
        assert!(unknown.stale);
        assert_eq!(unknown.error.as_deref(), Some("offline"));

        // Stale snapshot that still has the pin → free.
        let still = build_result(&cache, true, Some("offline".into()), &pin(Some("b")));
        assert_eq!(still.pinned.unwrap().state, PinnedState::Free);
    }

    #[test]
    fn pinned_state_serializes_kebab_case() {
        let json = serde_json::to_string(&PinnedState::NoLongerFree).unwrap();
        assert_eq!(json, "\"no-longer-free\"");
        assert_eq!(
            serde_json::to_string(&PinnedState::Free).unwrap(),
            "\"free\""
        );
        assert_eq!(
            serde_json::to_string(&PinnedState::Unknown).unwrap(),
            "\"unknown\""
        );
    }

    #[test]
    fn cache_round_trips_with_the_documented_file_shape() {
        let dir = tempfile::tempdir().unwrap();
        let store = OpenRouterCacheStore::new(dir.path().join("cache/openrouter_free.json"));
        assert!(store.load().is_none(), "missing file is no cache");
        let cache = cache_of(vec![model("a", 3)]);
        store.store(&cache).unwrap();
        let raw: Value = serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
        assert_eq!(raw["fetchedAt"], 1_000);
        assert!(raw["free"].is_array());
        assert_eq!(raw["top5"], json!(["a"]));
        // A fresh store (cold memory) reads the same snapshot back from disk.
        let cold = OpenRouterCacheStore::new(dir.path().join("cache/openrouter_free.json"));
        assert_eq!(cold.load(), Some(cache));
    }

    #[test]
    fn corrupt_cache_reads_as_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache/openrouter_free.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"{not json").unwrap();
        let store = OpenRouterCacheStore::new(&path);
        assert!(store.load().is_none());
    }

    #[test]
    fn freshness_honours_the_24h_ttl() {
        let cache = cache_of(vec![model("a", 3)]);
        assert!(is_cache_fresh(&cache, 1_000 + TTL_MS - 1));
        assert!(!is_cache_fresh(&cache, 1_000 + TTL_MS));
    }

    /// Tiny one-shot HTTP server so fetch tests run without a network.
    async fn serve_once(
        status: u16,
        content_type: &str,
        body: String,
    ) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let content_type = content_type.to_string();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = socket.read(&mut buf).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let response = format!(
                "HTTP/1.1 {status} OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
            request
        });
        (format!("http://{addr}/models"), handle)
    }

    fn client() -> reqwest::Client {
        http::build_client(&crate::settings::ProxySettings {
            mode: crate::settings::ProxyMode::Off,
            url: None,
        })
        .unwrap()
    }

    #[tokio::test]
    async fn fetch_sends_the_modality_filter_and_parses_the_ranking() {
        let body = fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/openrouter/models_speech_sample.json"
        ))
        .unwrap();
        let (url, handle) = serve_once(200, "application/json", body.clone()).await;
        let free = fetch_free_models(&client(), &url, None).await.unwrap();
        assert_eq!(free.len(), 5);
        assert_eq!(free[0].id, "acme/newest-voice");
        let request = handle.await.unwrap();
        assert!(
            request.starts_with("GET /models?output_modalities=speech "),
            "{request}"
        );
        assert!(!request.to_ascii_lowercase().contains("authorization:"));
    }

    #[tokio::test]
    async fn fetch_attaches_the_key_when_present() {
        let (url, handle) = serve_once(200, "application/json", "{\"data\":[]}".into()).await;
        let free = fetch_free_models(&client(), &url, Some(&Secret::new("sk-or-test")))
            .await
            .unwrap();
        assert!(free.is_empty());
        let request = handle.await.unwrap().to_ascii_lowercase();
        assert!(
            request.contains("authorization: bearer sk-or-test"),
            "{request}"
        );
    }

    #[tokio::test]
    async fn fetch_maps_statuses_to_provider_errors() {
        let (url, _) = serve_once(401, "application/json", "{\"error\":\"bad key\"}".into()).await;
        let err = fetch_free_models(&client(), &url, None).await.unwrap_err();
        assert!(matches!(err, ProviderError::Auth), "{err:?}");

        let (url, _) = serve_once(502, "text/plain", "upstream boom".into()).await;
        let err = fetch_free_models(&client(), &url, None).await.unwrap_err();
        assert!(
            matches!(err, ProviderError::Upstream { status: 502, .. }),
            "{err:?}"
        );

        let (url, _) = serve_once(200, "text/html", "<html>oops</html>".into()).await;
        let err = fetch_free_models(&client(), &url, None).await.unwrap_err();
        assert!(
            matches!(err, ProviderError::Upstream { status: 200, .. }),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn fetch_failure_on_a_dead_port_is_a_network_error() {
        // Bind then drop to get a port that refuses connections.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let url = format!("http://{addr}/models");
        let err = fetch_free_models(&client(), &url, None).await.unwrap_err();
        assert!(
            matches!(err, ProviderError::Network(_) | ProviderError::Timeout),
            "{err:?}"
        );
    }
}
