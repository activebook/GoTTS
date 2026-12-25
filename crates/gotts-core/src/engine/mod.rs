//! The synthesis engine (`docs/05-algorithms.md` §3, §9, §10).
//!
//! - [`job`] runs one clip from text to a library row.
//! - [`retry`] retries a single chunk, never the whole job.
//! - [`pacer`] keeps a polite gap between requests to the same provider.
//! - [`manager`] owns the single job slot.

pub mod job;
pub mod manager;
pub mod pacer;
pub mod retry;

pub use job::{Job, JobPhase, JobProgress, JobSink, SynthArgs};
pub use manager::JobManager;
pub use pacer::Pacer;
pub use retry::MAX_ATTEMPTS;
