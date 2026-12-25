//! Generation: start, cancel, and the composer's chunk counter.

use std::sync::Arc;

use gotts_core::{AppError, ChunkCount, SynthArgs, VoicePreview};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, State};

use crate::events::EventSink;
use crate::state::AppState;

/// `synthesize` result. Everything else arrives as `job://*` events.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JobStarted {
    pub job_id: String,
}

/// Start a job. Returns as soon as the job owns the single slot; a second call while one
/// is running fails with `E_BUSY`.
#[tauri::command]
pub async fn synthesize(
    app: AppHandle,
    state: State<'_, AppState>,
    args: SynthArgs,
) -> Result<JobStarted, AppError> {
    let sink = Arc::new(EventSink::new(app, state.service.paths.clone()));
    let job_id = state.service.synthesize(args, sink).await?;
    Ok(JobStarted { job_id })
}

/// Idempotent: cancelling a job that is not running succeeds.
#[tauri::command]
pub async fn cancel_job(state: State<'_, AppState>, job_id: String) -> Result<(), AppError> {
    state.service.cancel_job(&job_id);
    Ok(())
}

/// Same `split_chunks` code the engine uses, so the composer's "N requests" hint can
/// never disagree with what will actually be sent.
#[tauri::command]
pub fn count_chunks(
    state: State<'_, AppState>,
    text: String,
    provider: String,
) -> Result<ChunkCount, AppError> {
    state.service.count_chunks(&text, &provider)
}

/// One short sentence for the voice picker (`docs/05` §14). In memory only — nothing is
/// saved and the job slot is not touched. `format` is `"mp3"` or `"wav"`.
#[tauri::command]
pub async fn preview_voice(
    state: State<'_, AppState>,
    args: SynthArgs,
) -> Result<VoicePreview, AppError> {
    state.service.preview_voice(args).await
}
