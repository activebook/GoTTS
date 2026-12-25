//! Tauri commands. Each one is a thin wrapper over [`gotts_core::AppService`].
//!
//! Rules (`AGENTS.md`): no policy here, no provider knowledge, no filesystem layout —
//! and no command may block the async runtime (the service already moves blocking work
//! onto `spawn_blocking`).

pub mod app;
pub mod library;
pub mod presets;
pub mod providers;
pub mod settings;
pub mod synth;
