//! The clip library: list, read, mutate, reveal, copy.

use gotts_core::{AppError, ClipQuery, LibraryStats};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::dto::{ClipDto, ClipPageDto};
use crate::events::{LIBRARY_CHANGED, LibraryChangeKind, LibraryChanged};
use crate::state::AppState;

fn gone() -> AppError {
    AppError::unsupported("That clip is no longer in your library.")
}

#[tauri::command]
pub async fn list_clips(
    state: State<'_, AppState>,
    query: ClipQuery,
) -> Result<ClipPageDto, AppError> {
    let page = state.service.list_clips(query).await?;
    Ok(ClipPageDto {
        clips: page
            .clips
            .iter()
            .map(|clip| ClipDto::new(clip, &state.service.paths))
            .collect(),
        total: page.total,
        next_offset: page.next_offset,
    })
}

#[tauri::command]
pub async fn get_clip(state: State<'_, AppState>, id: String) -> Result<ClipDto, AppError> {
    let clip = state.service.get_clip(&id).await?.ok_or_else(gone)?;
    Ok(ClipDto::new(&clip, &state.service.paths))
}

/// Removes the row **and** the audio file.
#[tauri::command]
pub async fn delete_clip(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), AppError> {
    state.service.delete_clip(&id).await?;
    let _ = app.emit(
        LIBRARY_CHANGED,
        LibraryChanged {
            kind: LibraryChangeKind::Removed,
            id,
        },
    );
    Ok(())
}

/// Title only — the filename on disk never changes (`docs/04` §2).
#[tauri::command]
pub async fn rename_clip(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    title: String,
) -> Result<ClipDto, AppError> {
    let clip = state
        .service
        .rename_clip(&id, &title)
        .await?
        .ok_or_else(gone)?;
    let _ = app.emit(
        LIBRARY_CHANGED,
        LibraryChanged {
            kind: LibraryChangeKind::Renamed,
            id: clip.id.clone(),
        },
    );
    Ok(ClipDto::new(&clip, &state.service.paths))
}

/// Select the clip's file in the system file manager.
///
/// The path comes from the database, never from the webview, and is re-checked against
/// the clips folder before it is handed to the OS.
#[tauri::command]
pub async fn reveal_clip(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    let clip = state.service.get_clip(&id).await?.ok_or_else(gone)?;
    let path = state.service.paths.clip_abs(&clip.rel_path);
    if !path.starts_with(&state.service.paths.clips) {
        return Err(AppError::local(
            "refusing to reveal a path outside the clips folder",
        ));
    }
    tauri_plugin_opener::reveal_item_in_dir(&path).map_err(AppError::local)
}

/// Open the clips folder in the system file manager.
#[tauri::command]
pub async fn reveal_clips_dir(state: State<'_, AppState>) -> Result<(), AppError> {
    tauri_plugin_opener::open_path(&state.service.paths.clips, None::<&str>)
        .map_err(AppError::local)
}

/// Totals for the rail footer and the filter chips.
#[tauri::command]
pub async fn library_stats(state: State<'_, AppState>) -> Result<LibraryStats, AppError> {
    state.service.library_stats().await
}

/// Delete every clip — rows and files. The webview confirms first (`docs/01` §3.3).
#[tauri::command]
pub async fn clear_clips(app: AppHandle, state: State<'_, AppState>) -> Result<i64, AppError> {
    let deleted = state.service.clear_clips().await?;
    let _ = app.emit(
        LIBRARY_CHANGED,
        LibraryChanged {
            kind: LibraryChangeKind::Removed,
            id: String::new(),
        },
    );
    Ok(deleted)
}

/// Copy the clip's absolute audio path to the clipboard (Player `…` menu).
///
/// The path never reaches the webview: the shell reads it from the database and copies
/// it in Rust.
#[tauri::command]
pub async fn copy_clip_path(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), AppError> {
    let clip = state.service.get_clip(&id).await?.ok_or_else(gone)?;
    let path = state.service.paths.clip_abs(&clip.rel_path);
    app.clipboard()
        .write_text(path.display().to_string())
        .map_err(AppError::local)
}

/// Open the data root (settings, database, clips) in the system file manager. Also the
/// `reveal_data` action on `E_IO` errors.
#[tauri::command]
pub async fn reveal_data_dir(state: State<'_, AppState>) -> Result<(), AppError> {
    tauri_plugin_opener::open_path(&state.service.paths.root, None::<&str>).map_err(AppError::local)
}

/// Copy arbitrary text (a clip's transcript) to the system clipboard.
#[tauri::command]
pub async fn copy_text(app: AppHandle, text: String) -> Result<(), AppError> {
    app.clipboard().write_text(text).map_err(AppError::local)
}
