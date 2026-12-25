//! GoTTS shell — Tauri wiring only.
//!
//! All logic lives in `gotts-core`. This crate resolves paths, registers plugins,
//! exposes `#[tauri::command]`s and owns the typed IPC contract (`tauri-specta`).

mod commands;
mod dto;
mod events;
mod state;

use std::path::PathBuf;

use gotts_core::{AppError, AppPaths, AppService, Db, SettingsStore};
use tauri::Manager;
use tauri_specta::{Builder, ErrorHandlingMode, collect_commands};

use crate::state::AppState;

/// The single place where the command set is declared.
///
/// Used by [`run`] and by the `export_bindings` binary so the generated TypeScript can
/// never drift from what the app actually exposes.
pub fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        // Every integer we export is a timestamp, a byte count or a character count — all
        // far below 2^53, so a JS `number` is exact. Without this, specta refuses to export
        // `i64`/`usize` at all (`pnpm bindings` would fail on `Caps::max_chars`).
        .dangerously_cast_bigints_to_number()
        .commands(collect_commands![
            commands::app::app_info,
            commands::app::open_url,
            commands::settings::get_settings,
            commands::settings::update_settings,
            commands::providers::list_providers,
            commands::providers::set_provider_key,
            commands::providers::clear_provider_key,
            commands::providers::test_provider,
            commands::providers::set_provider_model,
            commands::providers::list_voices,
            commands::providers::openrouter_free_models,
            commands::providers::openrouter_pin_model,
            commands::presets::list_presets,
            commands::presets::save_preset,
            commands::presets::delete_preset,
            commands::synth::synthesize,
            commands::synth::cancel_job,
            commands::synth::count_chunks,
            commands::synth::preview_voice,
            commands::library::list_clips,
            commands::library::get_clip,
            commands::library::delete_clip,
            commands::library::rename_clip,
            commands::library::clear_clips,
            commands::library::library_stats,
            commands::library::reveal_clip,
            commands::library::reveal_clips_dir,
            commands::library::reveal_data_dir,
            commands::library::copy_clip_path,
            commands::library::copy_text,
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
            let service = AppService::open(paths.clone(), db, settings)?;
            // Startup maintenance: a crash or a kill can leave a `.part` file behind.
            let stale_parts = service.cleanup_tmp();
            tracing::info!(
                version = env!("CARGO_PKG_VERSION"),
                data_dir = %paths.root.display(),
                stale_parts,
                "GoTTS starting"
            );

            app.manage(AppState::new(service));
            builder.mount_events(app)?;
            // After state is managed and events are mounted, so no IPC can arrive early.
            create_main_window(app)?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running GoTTS");
}

/// Build the main window from `tauri.conf.json` (`"create": false`) so its webview gets an
/// initialization script before any page script runs. `window.__GOTTS_PLATFORM__` is what
/// `src/lib/platform.ts` turns into `<html data-platform>` — the one switch for the
/// platform-dependent visuals (docs/01 §2: macOS traffic-light insets vs Linux's native
/// title bar, `⌘` vs `Ctrl+` copy). Tauri has no config key for initialization scripts,
/// hence `from_config` here instead of the auto-created window. The window-state plugin
/// still restores geometry: its `on_window_ready` hook fires for windows built in setup.
fn create_main_window(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .cloned()
        .ok_or("tauri.conf.json is missing the `main` window")?;
    tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?
        .initialization_script(format!(
            "window.__GOTTS_PLATFORM__ = '{}';",
            std::env::consts::OS
        ))
        .build()?;
    Ok(())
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
