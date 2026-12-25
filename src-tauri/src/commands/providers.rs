//! Provider cards: key management, connection tests and voice catalogs.

use gotts_core::{AppError, FreeModelsResult, ProviderStatus, TestResult, VoiceList};
use tauri::{AppHandle, Emitter, State};

use crate::events::PROVIDERS_CHANGED;
use crate::state::AppState;

/// Every provider card, in registry order.
#[tauri::command]
pub async fn list_providers(state: State<'_, AppState>) -> Result<Vec<ProviderStatus>, AppError> {
    Ok(state.service.list_providers().await)
}

/// Store a key in the OS keychain. No network call — `test_provider` verifies it.
#[tauri::command]
pub async fn set_provider_key(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: String,
    key: String,
) -> Result<ProviderStatus, AppError> {
    let status = state.service.set_provider_key(&provider, &key).await?;
    broadcast_providers(&app, &state).await;
    Ok(status)
}

#[tauri::command]
pub async fn clear_provider_key(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: String,
) -> Result<ProviderStatus, AppError> {
    let status = state.service.clear_provider_key(&provider).await?;
    broadcast_providers(&app, &state).await;
    Ok(status)
}

/// Speak a short sentence once and throw the audio away.
#[tauri::command]
pub async fn test_provider(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: String,
) -> Result<TestResult, AppError> {
    let result = state.service.test_provider(&provider).await?;
    broadcast_providers(&app, &state).await;
    Ok(result)
}

/// Pick the model a provider synthesizes with (the Providers card's model select).
#[tauri::command]
pub async fn set_provider_model(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: String,
    model: String,
) -> Result<ProviderStatus, AppError> {
    let status = state.service.set_provider_model(&provider, &model).await?;
    broadcast_providers(&app, &state).await;
    Ok(status)
}

/// Top free OpenRouter speech models (`docs/05-algorithms.md` §8). A fresh cache (< 24 h)
/// is served without the network unless `force_refresh`; a failed refresh returns the
/// cached list with `stale: true` and the mapped error message.
#[tauri::command]
pub async fn openrouter_free_models(
    state: State<'_, AppState>,
    force_refresh: Option<bool>,
) -> Result<FreeModelsResult, AppError> {
    state
        .service
        .openrouter_free_models(force_refresh.unwrap_or(false))
        .await
}

/// Pin a free OpenRouter model: writes `pinnedModel` + makes its first voice active.
#[tauri::command]
pub async fn openrouter_pin_model(
    app: AppHandle,
    state: State<'_, AppState>,
    model_id: String,
) -> Result<FreeModelsResult, AppError> {
    let result = state.service.openrouter_pin_model(&model_id).await?;
    broadcast_providers(&app, &state).await;
    Ok(result)
}

/// `refresh: true` bypasses a fresh cache (the picker's "Reload" action).
#[tauri::command]
pub async fn list_voices(
    state: State<'_, AppState>,
    provider: String,
    refresh: Option<bool>,
) -> Result<VoiceList, AppError> {
    state
        .service
        .list_voices(&provider, refresh.unwrap_or(false))
        .await
}

/// So any open view refreshes its cards without polling (`docs/02` §6.2).
async fn broadcast_providers(app: &AppHandle, state: &State<'_, AppState>) {
    let cards = state.service.list_providers().await;
    let _ = app.emit(PROVIDERS_CHANGED, cards);
}
