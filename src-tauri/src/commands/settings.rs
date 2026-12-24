//! `get_settings` / `update_settings` — non-secret settings only.

use std::sync::Arc;

use gotts_core::{AppError, Settings, SettingsPatch};
use tauri::State;

use crate::state::AppState;

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<Settings, AppError> {
    Ok(state.settings.get())
}

/// Merge a patch, validate it and persist atomically. Returns the new settings.
#[tauri::command]
pub async fn update_settings(
    state: State<'_, AppState>,
    patch: SettingsPatch,
) -> Result<Settings, AppError> {
    let store = Arc::clone(&state.settings);
    // File I/O must not run on the async runtime (docs/02 §7).
    tauri::async_runtime::spawn_blocking(move || store.update(patch))
        .await
        .map_err(AppError::local)?
}
