//! Presets: named style / speed / voice bundles (`docs/01-product-ux.md` §3.2).

use gotts_core::{AppError, Preset, PresetInput};
use tauri::State;

use crate::state::AppState;

#[tauri::command]
pub async fn list_presets(state: State<'_, AppState>) -> Result<Vec<Preset>, AppError> {
    state.service.list_presets().await
}

/// Create (`preset.id == null`) or update (`preset.id` set); resolves with the stored row.
#[tauri::command]
pub async fn save_preset(
    state: State<'_, AppState>,
    preset: PresetInput,
) -> Result<Preset, AppError> {
    state.service.save_preset(preset).await
}

/// Idempotent: deleting a preset that is already gone succeeds.
#[tauri::command]
pub async fn delete_preset(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    state.service.delete_preset(&id).await?;
    Ok(())
}
