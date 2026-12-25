//! Voice / discovery cache files (`docs/04-data-and-storage.md` §5).
//!
//! A cache file is `{ "fetchedAt": <unix ms>, "value": <T> }`, written atomically.
//! Callers own the TTL policy (`docs/05-algorithms.md` §8.4).

use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::now_ms;

/// On-disk envelope shared by every cache file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEntry<T> {
    /// Unix milliseconds when the value was fetched.
    #[serde(rename = "fetchedAt")]
    pub fetched_at: i64,
    pub value: T,
}

/// A single JSON cache file.
#[derive(Debug, Clone)]
pub struct JsonCache {
    path: PathBuf,
}

impl JsonCache {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Read the cache. Missing or corrupt files are treated as "no cache"
    /// (a corrupt file is logged and ignored, never fatal).
    pub fn load<T: DeserializeOwned>(&self) -> Option<CacheEntry<T>> {
        let bytes = fs::read(&self.path).ok()?;
        match serde_json::from_slice::<CacheEntry<T>>(&bytes) {
            Ok(entry) => Some(entry),
            Err(err) => {
                tracing::warn!(path = %self.path.display(), %err, "ignoring corrupt cache file");
                None
            }
        }
    }

    /// Write the cache atomically (temp file + rename).
    pub fn store<'a, T: Serialize>(&self, value: &'a T) -> Result<CacheEntry<&'a T>, AppError> {
        let entry = CacheEntry {
            fetched_at: now_ms(),
            value,
        };
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension("tmp");
        let json = serde_json::to_vec_pretty(&entry).map_err(AppError::io)?;
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &self.path)?;
        Ok(entry)
    }

    /// Remove the cache file (used by "reset" paths and tests).
    pub fn clear(&self) -> Result<(), AppError> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(AppError::io(err)),
        }
    }
}

/// TTL check. `ttl_ms <= 0` means "never expires".
pub fn is_fresh(fetched_at_ms: i64, ttl_ms: i64, now_ms: i64) -> bool {
    ttl_ms <= 0 || now_ms.saturating_sub(fetched_at_ms) < ttl_ms
}

/// 24 hours in milliseconds (OpenRouter free-model discovery TTL).
pub const TTL_24H_MS: i64 = 24 * 60 * 60 * 1000;
/// 7 days in milliseconds (voice catalogs).
pub const TTL_7D_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Sample {
        name: String,
        count: u32,
    }

    #[test]
    fn roundtrip_and_envelope_shape() {
        let dir = tempfile::tempdir().unwrap();
        let cache = JsonCache::new(dir.path().join("cache/voices/edge.json"));

        assert!(cache.load::<Sample>().is_none());

        let value = Sample {
            name: "Aria".into(),
            count: 3,
        };
        cache.store(&value).unwrap();

        let entry = cache.load::<Sample>().unwrap();
        assert_eq!(entry.value, value);
        assert!(entry.fetched_at > 0);

        let raw = fs::read_to_string(cache.path()).unwrap();
        assert!(
            raw.contains("\"fetchedAt\""),
            "envelope key must be camelCase"
        );
    }

    #[test]
    fn corrupt_file_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.json");
        fs::write(&path, b"{ not json").unwrap();

        assert!(JsonCache::new(path).load::<Sample>().is_none());
    }

    #[test]
    fn ttl_semantics() {
        assert!(is_fresh(1_000, TTL_24H_MS, 1_000 + TTL_24H_MS - 1));
        assert!(!is_fresh(1_000, TTL_24H_MS, 1_000 + TTL_24H_MS));
        assert!(is_fresh(1_000, 0, 999_999_999), "ttl <= 0 never expires");
        assert!(!is_fresh(1_000, TTL_7D_MS, 1_000 + TTL_7D_MS + 1));
    }

    #[test]
    fn clear_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let cache = JsonCache::new(dir.path().join("x.json"));
        cache.clear().unwrap();
        cache
            .store(&Sample {
                name: "a".into(),
                count: 1,
            })
            .unwrap();
        cache.clear().unwrap();
        assert!(cache.load::<Sample>().is_none());
    }
}
