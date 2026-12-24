//! Provider cards: key management, connection tests and voice catalogs.

use gotts_core::{AppError, ProviderStatus, TestResult, VoiceList};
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
