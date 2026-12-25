//! `app_info` — version and data locations for the About panel.

use std::sync::Arc;

use gotts_core::AppError;
use serde::Serialize;
use specta::Type;
use tauri::State;

use crate::state::AppState;

/// Wire type for `app_info`.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    /// App version, read from `src-tauri/Cargo.toml` at compile time (ADR-020).
    pub version: String,
    /// Resolved data root (`app_data_dir()` or `GOTTS_DATA_DIR`).
    pub data_dir: String,
    /// Where audio clips live.
    pub clips_dir: String,
    /// `macos` | `windows` | `linux`.
    pub platform: String,
    /// `PRAGMA user_version` of `gotts.db` — shown in About, handy in bug reports.
    pub db_schema: u32,
}

#[tauri::command]
pub async fn app_info(state: State<'_, AppState>) -> Result<AppInfo, AppError> {
    let db = Arc::clone(&state.service.db);
    // SQLite access is blocking by design; keep it off the async runtime (docs/02 §7).
    let db_schema = tauri::async_runtime::spawn_blocking(move || db.user_version())
        .await
        .map_err(AppError::local)??;

    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        data_dir: state.service.paths.root.display().to_string(),
        clips_dir: state.service.paths.clips.display().to_string(),
        platform: std::env::consts::OS.to_string(),
        db_schema,
    })
}

/// Open an `https://` link in the user's browser (Providers "Get a key ↗", About links).
/// Only `https` is accepted — the webview can never ask the OS to open a local path or a
/// custom scheme through this command.
#[tauri::command]
pub async fn open_url(url: String) -> Result<(), AppError> {
    if !url.starts_with("https://") || url.chars().any(char::is_whitespace) {
        return Err(AppError::unsupported("Only https links can be opened."));
    }
    tauri_plugin_opener::open_url(&url, None::<&str>).map_err(AppError::local)
}
