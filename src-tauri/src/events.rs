//! The engine's `JobSink`, wired to Tauri events (`docs/02-architecture.md` §6.2).
//!
//! Event names are part of the IPC contract. Payloads are serialized with the same
//! camelCase DTOs the commands use, so the webview has one shape for a clip whether it
//! arrives from `list_clips` or from `job://done`.

use gotts_core::{AppError, AppPaths, Clip, JobProgress, JobSink};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Emitter};

use crate::dto::ClipDto;

pub const JOB_PROGRESS: &str = "job://progress";
pub const JOB_DONE: &str = "job://done";
pub const JOB_ERROR: &str = "job://error";
pub const JOB_CANCELLED: &str = "job://cancelled";
pub const PROVIDERS_CHANGED: &str = "providers://changed";
pub const LIBRARY_CHANGED: &str = "library://changed";

/// `job://done`
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JobDone {
    pub job_id: String,
    pub clip: ClipDto,
}

/// `job://error`
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JobFailed {
    pub job_id: String,
    pub error: AppError,
}

/// `job://cancelled`
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JobStopped {
    pub job_id: String,
}

#[derive(Debug, Clone, Copy, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LibraryChangeKind {
    Added,
    Removed,
    Renamed,
}

/// `library://changed` — lets any open view refresh without polling.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryChanged {
    pub kind: LibraryChangeKind,
    pub id: String,
}

/// Forwards engine callbacks to the webview. Emission never fails the job: a closed
/// window must not turn a finished clip into an error.
pub struct EventSink {
    app: AppHandle,
    paths: AppPaths,
}

impl EventSink {
    pub fn new(app: AppHandle, paths: AppPaths) -> Self {
        Self { app, paths }
    }
}

impl JobSink for EventSink {
    fn progress(&self, progress: JobProgress) {
        let _ = self.app.emit(JOB_PROGRESS, progress);
    }

    fn done(&self, job_id: &str, clip: &Clip) {
        let _ = self.app.emit(
            JOB_DONE,
            JobDone {
                job_id: job_id.to_string(),
                clip: ClipDto::new(clip, &self.paths),
            },
        );
        let _ = self.app.emit(
            LIBRARY_CHANGED,
            LibraryChanged {
                kind: LibraryChangeKind::Added,
                id: clip.id.clone(),
            },
        );
    }

    fn error(&self, job_id: &str, error: &AppError) {
        let _ = self.app.emit(
            JOB_ERROR,
            JobFailed {
                job_id: job_id.to_string(),
                error: error.clone(),
            },
        );
    }

    fn cancelled(&self, job_id: &str) {
        let _ = self.app.emit(
            JOB_CANCELLED,
            JobStopped {
                job_id: job_id.to_string(),
            },
        );
    }
}
