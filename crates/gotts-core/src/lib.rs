//! `gotts-core` — the pure Rust core of GoTTS.
//!
//! Rules (see `AGENTS.md`):
//! - **No Tauri dependency, no Tauri types** in this crate's public API.
//! - Everything here is testable without a webview or the network.
//! - The shell (`src-tauri`) only wires paths, plugins, commands and events.

pub mod audio;
pub mod cache;
pub mod engine;
pub mod error;
pub mod paths;
pub mod providers;
pub mod secrets;
pub mod service;
pub mod settings;
pub mod store;
pub mod text;
pub mod voices;

pub use audio::{Assembler, ChunkEncoding};
pub use cache::{CacheEntry, JsonCache};
pub use engine::{Job, JobManager, JobPhase, JobProgress, JobSink, Pacer, SynthArgs};
pub use error::{AppError, ErrorAction, ErrorCode, ProviderError};
pub use paths::AppPaths;
pub use providers::openrouter::discovery::{FreeModel, FreeModelsResult, PinnedInfo, PinnedState};
pub use providers::{
    Caps, ChunkRequest, ChunkSink, ModelOption, ProviderConfig, ProviderContext,
    ProviderDescriptor, ProviderRegistry, Secret, SynthEvent, Tier, TtsProvider, Voice,
};
pub use secrets::{ACCOUNTS, SERVICE, SecretBackend, SecretError, SecretRead, SecretStore};
pub use service::{AppService, ChunkCount, ProviderStatus, TestResult, VoicePreview};
pub use settings::{Settings, SettingsPatch, SettingsStore};
pub use store::{
    Clip, ClipPage, ClipQuery, Db, LibraryStats, NewClip, Preset, PresetInput, ProviderCount,
};
pub use text::{Chunk, build_filename, derive_title, normalize_for_tts, slugify, split_chunks};
pub use voices::{VoiceList, VoicesCache};

/// Milliseconds since the Unix epoch (used for `created_at`, cache timestamps, …).
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
