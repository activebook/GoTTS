//! `get_settings` / `update_settings` — non-secret settings only.

use gotts_core::{AppError, Settings, SettingsPatch};
use tauri::State;

use crate::state::AppState;

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<Settings, AppError> {
    Ok(state.service.settings())
}

/// Merge a patch, validate it and persist atomically. Returns the new settings.
#[tauri::command]
pub async fn update_settings(
    state: State<'_, AppState>,
    patch: SettingsPatch,
) -> Result<Settings, AppError> {
    state.service.update_settings(patch).await
}
