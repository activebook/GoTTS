//! `gotts-core` — the pure Rust core of GoTTS.
//!
//! Rules (see `AGENTS.md`):
//! - **No Tauri dependency, no Tauri types** in this crate's public API.
//! - Everything here is testable without a webview or the network.
//! - The shell (`src-tauri`) only wires paths, plugins, commands and events.

pub mod cache;
pub mod error;
pub mod paths;
pub mod settings;
pub mod store;

pub use cache::{CacheEntry, JsonCache};
pub use error::{AppError, ErrorAction, ErrorCode, ProviderError};
pub use paths::AppPaths;
pub use settings::{Settings, SettingsPatch, SettingsStore};
pub use store::Db;

/// Milliseconds since the Unix epoch (used for `created_at`, cache timestamps, …).
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
