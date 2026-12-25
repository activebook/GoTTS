//! The single job slot (`docs/02-architecture.md` §4.6, ADR-016).
//!
//! One synthesis at a time: `try_start` claims the slot or returns `E_BUSY`, and the caller
//! releases it with `finish` when the job reaches a terminal state.

use std::sync::Mutex;

use tokio_util::sync::CancellationToken;

use crate::error::AppError;

#[derive(Debug)]
struct ActiveJob {
    id: String,
    cancel: CancellationToken,
}

/// Owns the "is a clip generating right now?" answer.
#[derive(Debug, Default)]
pub struct JobManager {
    active: Mutex<Option<ActiveJob>>,
}

impl JobManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Claim the slot and mint a job id, or fail with [`AppError::busy`].
    pub fn try_start(&self) -> Result<(String, CancellationToken), AppError> {
        let mut active = self.active.lock().unwrap();
        if active.is_some() {
            return Err(AppError::busy());
        }
        let id = ulid::Ulid::new().to_string();
        let cancel = CancellationToken::new();
        *active = Some(ActiveJob {
            id: id.clone(),
            cancel: cancel.clone(),
        });
        Ok((id, cancel))
    }

    /// Release the slot — only if `job_id` still owns it, so a late finish can never free
    /// somebody else's job.
    pub fn finish(&self, job_id: &str) {
        let mut active = self.active.lock().unwrap();
        if active.as_ref().is_some_and(|job| job.id == job_id) {
            *active = None;
        }
    }

    /// Cancel a running job. Unknown ids are ignored, so the UI can call it freely.
    pub fn cancel(&self, job_id: &str) -> bool {
        let active = self.active.lock().unwrap();
        match active.as_ref() {
            Some(job) if job.id == job_id => {
                job.cancel.cancel();
                true
            }
            _ => false,
        }
    }

    /// Id of the running job, if any.
    pub fn active_id(&self) -> Option<String> {
        self.active
            .lock()
            .unwrap()
            .as_ref()
            .map(|job| job.id.clone())
    }

    pub fn is_busy(&self) -> bool {
        self.active.lock().unwrap().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    #[test]
    fn only_one_job_at_a_time() {
        let manager = JobManager::new();
        assert!(!manager.is_busy());

        let (first_id, _first_token) = manager.try_start().unwrap();
        assert!(manager.is_busy());
        assert_eq!(manager.active_id().as_deref(), Some(first_id.as_str()));

        let err = manager.try_start().unwrap_err();
        assert_eq!(err.code, ErrorCode::Busy);

        manager.finish(&first_id);
        assert!(!manager.is_busy());
        assert!(manager.try_start().is_ok(), "the slot is free again");
    }

    #[test]
    fn job_ids_are_unique_ulids() {
        let manager = JobManager::new();
        let (first, _) = manager.try_start().unwrap();
        manager.finish(&first);
        let (second, _) = manager.try_start().unwrap();

        assert_ne!(first, second);
        assert_eq!(first.len(), 26, "ULID in Crockford base32");
        assert!(
            first
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        );
    }

    #[test]
    fn finish_only_releases_its_own_job() {
        let manager = JobManager::new();
        let (id, _token) = manager.try_start().unwrap();

        manager.finish("some-other-job");
        assert!(manager.is_busy(), "a foreign id must not free the slot");

        manager.finish(&id);
        assert!(!manager.is_busy());
    }

    #[test]
    fn cancel_trips_the_token_and_ignores_unknown_ids() {
        let manager = JobManager::new();
        let (id, token) = manager.try_start().unwrap();

        assert!(!manager.cancel("nope"));
        assert!(!token.is_cancelled());

        assert!(manager.cancel(&id));
        assert!(token.is_cancelled());

        // Idempotent, and still a no-op after the job is gone.
        assert!(manager.cancel(&id));
        manager.finish(&id);
        assert!(!manager.cancel(&id));
    }
}
