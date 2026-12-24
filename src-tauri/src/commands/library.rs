//! Library commands that don't touch clip rows yet (P2 adds the rest).

use gotts_core::AppError;
use tauri::State;

use crate::state::AppState;

/// Open the clips folder in the system file manager.
///
/// The path comes from `AppPaths`, never from the webview — the webview cannot ask the
/// shell to open arbitrary paths.
#[tauri::command]
pub async fn reveal_clips_dir(state: State<'_, AppState>) -> Result<(), AppError> {
    let dir = state.paths.clips.clone();
    tauri_plugin_opener::open_path(&dir, None::<&str>).map_err(AppError::local)
}
