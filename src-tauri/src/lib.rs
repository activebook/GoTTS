//! GoTTS shell — Tauri wiring only.
//!
//! All logic lives in `gotts-core`. This crate resolves paths, registers plugins,
//! exposes `#[tauri::command]`s and owns the typed IPC contract (`tauri-specta`).

mod commands;
mod state;

use std::path::PathBuf;

use gotts_core::{AppError, AppPaths, Db, SettingsStore};
use tauri::Manager;
use tauri_specta::{Builder, ErrorHandlingMode, collect_commands};

use crate::state::AppState;

/// The single place where the command set is declared.
///
/// Used by [`run`] and by the `export_bindings` binary so the generated TypeScript can
/// never drift from what the app actually exposes.
pub fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            commands::app::app_info,
            commands::settings::get_settings,
            commands::settings::update_settings,
            commands::library::reveal_clips_dir,
        ])
        // `Result` mode: commands resolve to `{ status: "ok", data }` or
        // `{ status: "error", error: AppError }`, so the frontend gets the error type too.
        .error_handling(ErrorHandlingMode::Result)
}

/// Entry point used by `src/main.rs`.
pub fn run() {
    let builder = specta_builder();

    tauri::Builder::default()
        // Single instance must be registered first: a second launch focuses the window.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_window_state::Builder::new().build())
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            let paths = AppPaths::new(data_root(app)?)?;
            init_logging(app, &paths)?;

            let db = Db::open(&paths.db)?;
            let settings = SettingsStore::load(&paths.settings)?;
            tracing::info!(
                version = env!("CARGO_PKG_VERSION"),
                data_dir = %paths.root.display(),
                "GoTTS starting"
            );

            app.manage(AppState::new(paths, db, settings));
            builder.mount_events(app)?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running GoTTS");
}

/// `app_data_dir()` (derived from the bundle identifier), or `GOTTS_DATA_DIR` when set
/// — the dev/QA escape hatch that keeps test runs away from the real profile.
fn data_root(app: &tauri::App) -> Result<PathBuf, AppError> {
    if let Some(dir) = std::env::var_os("GOTTS_DATA_DIR") {
        let dir = PathBuf::from(dir);
        if dir.is_absolute() {
            return Ok(dir);
        }
        tracing::warn!(path = %dir.display(), "GOTTS_DATA_DIR must be absolute; ignoring it");
    }
    app.path().app_data_dir().map_err(AppError::local)
}

/// File logging in `logs/gotts.log` (5 MB × 3). Registered during setup because the log
/// directory depends on the resolved data root.
fn init_logging(app: &tauri::App, paths: &AppPaths) -> Result<(), Box<dyn std::error::Error>> {
    use tauri_plugin_log::log::LevelFilter;
    use tauri_plugin_log::{Builder as LogBuilder, RotationStrategy, Target, TargetKind};

    // Built by shadowing instead of `let mut`: the extra target only exists in debug builds,
    // and a `mut` binding would warn as unused in release.
    let logger = {
        let builder = LogBuilder::new()
            .clear_targets()
            .target(Target::new(TargetKind::Folder {
                path: paths.logs.clone(),
                file_name: Some("gotts".to_string()),
            }))
            .rotation_strategy(RotationStrategy::KeepSome(3))
            .max_file_size(5_000_000)
            .level(LevelFilter::Info);

        #[cfg(debug_assertions)]
        let builder = builder
            .target(Target::new(TargetKind::Stdout))
            .level(LevelFilter::Debug);

        builder
    };

    app.handle().plugin(logger.build())?;
    Ok(())
}
