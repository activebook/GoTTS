//! Managed application state (`docs/02-architecture.md` §4).

use std::sync::Arc;

use gotts_core::{AppPaths, Db, SettingsStore};

/// Everything the commands need. Shared handles are `Arc`s so blocking work can be
/// moved onto `spawn_blocking` without borrowing the Tauri state.
#[derive(Debug)]
pub struct AppState {
    pub paths: AppPaths,
    pub db: Arc<Db>,
    pub settings: Arc<SettingsStore>,
}

impl AppState {
    pub fn new(paths: AppPaths, db: Db, settings: SettingsStore) -> Self {
        Self {
            paths,
            db: Arc::new(db),
            settings: Arc::new(settings),
        }
    }
}
