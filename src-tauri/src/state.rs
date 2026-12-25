//! Managed application state (`docs/02-architecture.md` §4).
//!
//! One handle, on purpose: [`AppService`] already owns paths, database, settings,
//! secrets, providers, the voice cache and the job slot. The shell adds nothing but the
//! event sink and the Tauri plugins.

use std::sync::Arc;

use gotts_core::AppService;

pub struct AppState {
    pub service: Arc<AppService>,
}

impl AppState {
    pub fn new(service: AppService) -> Self {
        Self {
            service: Arc::new(service),
        }
    }
}
