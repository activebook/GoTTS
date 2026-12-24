//! One synthesis job (`docs/05-algorithms.md` §3).
//!
//! ```text
//! PREPARING → SYNTHESIZING → ASSEMBLING → FINALIZING → DONE
//! ```
//!
//! Rules this module owns:
//! - `percent` is computed **here** and nowhere else.
//! - The provider, voice, model, style and speed are snapshotted into [`Job`] before it
//!   starts, so a settings change mid-job cannot alter it.
//! - A failed chunk is retried alone; bytes a failed attempt already streamed are rewound.
//! - Any error or cancellation deletes the `.part` file — a half clip never reaches the
//!   library.
//! - Blocking work (decode/peaks, SQLite) runs in `spawn_blocking`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use chrono::Local;
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio_util::sync::CancellationToken;

use crate::audio::{Assembled, Assembler, ChunkEncoding, analyze_file};
use crate::engine::pacer::Pacer;
use crate::engine::retry;
use crate::error::{AppError, ProviderError};
use crate::now_ms;
use crate::paths::AppPaths;
use crate::providers::{
    Boundary, Caps, ChunkRequest, ChunkSink, ProviderContext, SynthEvent, TtsProvider,
};
use crate::store::{Clip, Db, NewClip};
use crate::text::{build_filename, derive_title, normalize_for_tts, split_chunks, unique_filename};

/// Nominal bitrate used to estimate MP3 duration when the decoder cannot read the file
/// (`docs/05-algorithms.md` §4.2). It is Edge's `audio-24khz-48kbitrate-mono-mp3`.
const MP3_FALLBACK_BITRATE_BPS: u64 = 48_000;

/// Arguments accepted by `synthesize` (`docs/02-architecture.md` §6.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SynthArgs {
    pub provider: String,
    pub model: Option<String>,
    pub voice_id: String,
    pub voice_name: Option<String>,
    /// Raw text; the engine normalizes it.
    pub text: String,
    pub style: Option<String>,
    pub speed: Option<f32>,
    /// The UI's preset bookkeeping. The engine ignores it.
    pub preset_id: Option<String>,
}

/// Job phases, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum JobPhase {
    Preparing,
    Synthesizing,
    Assembling,
    Finalizing,
}

/// `job://progress` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JobProgress {
    pub job_id: String,
    pub phase: JobPhase,
    pub chars_done: usize,
    pub chars_total: usize,
    pub chunk_index: usize,
    pub chunk_total: usize,
    /// 0–100. The single source of truth for the progress bar.
    pub percent: u8,
}

/// Where a job reports to. Implemented by the shell (Tauri events) and by tests.
pub trait JobSink: Send + Sync {
    fn progress(&self, progress: JobProgress);
    fn done(&self, job_id: &str, clip: &Clip);
    fn error(&self, job_id: &str, error: &AppError);
    fn cancelled(&self, job_id: &str);
}

/// A fully resolved job, ready to run.
pub struct Job {
    pub id: String,
    pub args: SynthArgs,
    /// Whether Markdown is stripped before speaking (snapshotted from settings).
    pub clean_markdown: bool,
    pub provider: Arc<dyn TtsProvider>,
    /// Display name used in error messages.
    pub provider_name: String,
    pub caps: Caps,
    pub ctx: ProviderContext,
    pub paths: AppPaths,
    pub db: Arc<Db>,
    pub token: CancellationToken,
    /// Model recorded on the clip (`None` for providers without a model choice).
    pub model: Option<String>,
}

impl Job {
    /// Run the job to a terminal state.
    ///
    /// Progress is emitted through `sink`; the terminal event (`done`/`error`/`cancelled`)
    /// is the caller's job, so a caller can decide how to map `E_CANCELLED`.
    pub async fn run(self, sink: &dyn JobSink, pacer: &Pacer) -> Result<Clip, AppError> {
        let Self {
            id: job_id,
            args,
            clean_markdown,
            provider,
            provider_name,
            caps,
            ctx,
            paths,
            db,
            token,
            model,
        } = self;

        // ── PREPARING ─────────────────────────────────────────────────────────
        let text = normalize_for_tts(&args.text, clean_markdown)?;
        let chunks = split_chunks(&text, caps.max_chars);
        let chars_total: usize = chunks.iter().map(|chunk| chunk.text.chars().count()).sum();
        let chunk_total = chunks.len();
        sink.progress(JobProgress {
            job_id: job_id.clone(),
            phase: JobPhase::Preparing,
            chars_done: 0,
            chars_total,
            chunk_index: 0,
            chunk_total,
            percent: 0,
        });
        if token.is_cancelled() {
            return Err(AppError::cancelled());
        }

        // Declared before the writer so the file is closed before the guard removes it.
        let mut guard = TmpGuard::new(paths.tmp.join(format!("{job_id}.part")));
        let writer = Arc::new(ChunkWriter::new(guard.path.clone(), provider_name.clone()));

        // Only send what the provider actually supports.
        let style = args
            .style
            .as_deref()
            .map(str::trim)
            .filter(|style| !style.is_empty())
            .filter(|_| caps.style_prompt);
        let speed = args.speed.filter(|_| caps.speed);

        // ── SYNTHESIZING ──────────────────────────────────────────────────────
        let mut chars_done = 0usize;
        for (index, chunk) in chunks.iter().enumerate() {
            if token.is_cancelled() {
                return Err(AppError::cancelled());
            }
            pacer
                .wait(&args.provider, &token)
                .await
                .map_err(|err| AppError::from_provider_err(&provider_name, err))?;

            let mark = writer.mark();
            let request = ChunkRequest {
                text: &chunk.text,
                voice_id: &args.voice_id,
                style,
                speed,
                pitch_hz: None,
            };

            // Every attempt gets its own handles, so the retry future owns everything it
            // touches instead of borrowing the loop.
            let attempt = {
                let writer = Arc::clone(&writer);
                let provider = Arc::clone(&provider);
                let ctx = ctx.clone();
                move || {
                    let writer = Arc::clone(&writer);
                    let provider = Arc::clone(&provider);
                    let ctx = ctx.clone();
                    async move {
                        // Discard whatever a previous attempt streamed before trying again.
                        writer.begin_attempt(mark);
                        provider.synthesize(&ctx, request, writer.as_ref()).await
                    }
                }
            };

            let outcome = tokio::select! {
                biased;
                () = token.cancelled() => Err(ProviderError::Cancelled),
                outcome = retry::run(&token, attempt) => outcome,
            };

            // A sink-side failure (disk, format mismatch) outranks the provider's own error.
            if let Some(err) = writer.take_error() {
                return Err(err);
            }
            outcome.map_err(|err| AppError::from_provider_err(&provider_name, err))?;

            chars_done += chunk.text.chars().count();
            sink.progress(JobProgress {
                job_id: job_id.clone(),
                phase: JobPhase::Synthesizing,
                chars_done,
                chars_total,
                chunk_index: index + 1,
                chunk_total,
                percent: synthesizing_percent(chars_done, chars_total),
            });
        }

        // ── ASSEMBLING ────────────────────────────────────────────────────────
        sink.progress(JobProgress {
            job_id: job_id.clone(),
            phase: JobPhase::Assembling,
            chars_done,
            chars_total,
            chunk_index: chunk_total,
            chunk_total,
            percent: 92,
        });
        let assembled = writer.finish()?;

        // ── FINALIZING ────────────────────────────────────────────────────────
        sink.progress(JobProgress {
            job_id: job_id.clone(),
            phase: JobPhase::Finalizing,
            chars_done,
            chars_total,
            chunk_index: chunk_total,
            chunk_total,
            percent: 96,
        });
        if token.is_cancelled() {
            return Err(AppError::cancelled());
        }

        let probe = {
            let path = guard.path.clone();
            tokio::task::spawn_blocking(move || probe_blocking(&path, &assembled))
                .await
                .map_err(AppError::local)?
        };

        let created_at = now_ms();
        let created_local = Local::now();
        let title = derive_title(&text);
        let rel_dir = created_local.format("%Y/%m").to_string();
        let dir = paths.clips.join(&rel_dir);
        std::fs::create_dir_all(&dir)?;
        let filename = unique_filename(&dir, &build_filename(&title, created_local, assembled.ext));
        let rel_path = format!("{rel_dir}/{filename}");
        std::fs::rename(&guard.path, dir.join(&filename))?;
        guard.disarm();

        let new_clip = NewClip {
            id: ulid::Ulid::new().to_string(),
            title,
            text,
            provider: args.provider,
            model,
            voice_id: args.voice_id,
            voice_name: args.voice_name,
            style: style.map(str::to_string),
            speed,
            format: assembled.ext.to_string(),
            rel_path,
            bytes: assembled.bytes as i64,
            duration_ms: probe.duration_ms,
            sample_rate: probe.sample_rate,
            channels: probe.channels,
            peaks: probe.peaks,
            chars: chars_total as i64,
            created_at,
            source: "synth".to_string(),
        };

        let clip = tokio::task::spawn_blocking(move || db.insert_clip(&new_clip))
            .await
            .map_err(AppError::local)??;

        tracing::info!(
            job_id = %job_id,
            clip_id = %clip.id,
            bytes = clip.bytes,
            chunks = chunk_total,
            "clip generated"
        );
        Ok(clip)
    }
}

/// `2 + 90 * charsDone / charsTotal`, clamped to the synthesizing band.
fn synthesizing_percent(chars_done: usize, chars_total: usize) -> u8 {
    if chars_total == 0 {
        return 2;
    }
    let percent = 2 + 90 * chars_done / chars_total;
    u8::try_from(percent).unwrap_or(92).min(92)
}

/// What we learned about the finished file.
struct Probe {
    duration_ms: Option<i64>,
    sample_rate: Option<i64>,
    channels: Option<i64>,
    peaks: Option<Vec<u8>>,
}

/// Duration, format and 96 peaks. A file we cannot decode still gets a row: duration is
/// estimated and `peaks` stays `NULL` (`docs/05-algorithms.md` §5).
fn probe_blocking(path: &Path, assembled: &Assembled) -> Probe {
    match analyze_file(path) {
        Ok(info) => Probe {
            duration_ms: info
                .duration_ms
                .map(|ms| ms as i64)
                .or_else(|| assembled.duration_ms.map(|ms| ms as i64)),
            sample_rate: Some(i64::from(info.sample_rate)),
            channels: Some(i64::from(info.channels)),
            peaks: info.peaks,
        },
        Err(err) => {
            tracing::warn!(error = %err, "could not analyze the finished clip");
            let duration_ms = match assembled.duration_ms {
                Some(ms) => ms as i64,
                None => (assembled.bytes * 8 * 1000 / MP3_FALLBACK_BITRATE_BPS) as i64,
            };
            Probe {
                duration_ms: Some(duration_ms),
                sample_rate: assembled.sample_rate.map(i64::from),
                channels: assembled.channels.map(i64::from),
                peaks: None,
            }
        }
    }
}

/// Deletes the `.part` file unless the job reached the point of no return.
struct TmpGuard {
    path: PathBuf,
    armed: bool,
}

impl TmpGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TmpGuard {
    fn drop(&mut self) {
        if self.armed
            && let Err(err) = std::fs::remove_file(&self.path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(path = %self.path.display(), error = %err, "could not delete the temp file");
        }
    }
}

#[derive(Default)]
struct WriterState {
    assembler: Option<Assembler>,
    encoding: Option<ChunkEncoding>,
    boundaries: Vec<Boundary>,
    error: Option<AppError>,
}

/// The engine's [`ChunkSink`]: streams provider bytes into the job's `.part` file.
///
/// `emit` cannot fail, so failures are recorded and surfaced by the job after the chunk
/// returns — that keeps a sink-side problem (full disk, format switch) from being mistaken
/// for a provider error and retried.
struct ChunkWriter {
    path: PathBuf,
    provider_name: String,
    state: Mutex<WriterState>,
}

impl ChunkWriter {
    fn new(path: PathBuf, provider_name: String) -> Self {
        Self {
            path,
            provider_name,
            state: Mutex::new(WriterState::default()),
        }
    }

    /// Bytes that survive a retry of the current chunk.
    fn mark(&self) -> u64 {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state
            .assembler
            .as_ref()
            .map_or(0, |assembler| assembler.data_len())
    }

    /// Start an attempt: drop what the previous one wrote and forget its error.
    fn begin_attempt(&self, mark: u64) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.error = None;
        if let Some(assembler) = state.assembler.as_mut()
            && let Err(err) = assembler.rewind_to(mark)
        {
            state.error = Some(err);
        }
    }

    fn take_error(&self) -> Option<AppError> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .error
            .take()
    }

    /// Close the file and report what was written.
    fn finish(&self) -> Result<Assembled, AppError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(err) = state.error.take() {
            return Err(err);
        }
        let Some(assembler) = state.assembler.take() else {
            return Err(
                AppError::empty_audio().with_detail("the provider never announced an audio format")
            );
        };
        if !state.boundaries.is_empty() {
            tracing::debug!(
                boundaries = state.boundaries.len(),
                "word timings collected (kept in memory only in v2)"
            );
        }
        assembler.finalize()
    }
}

impl ChunkSink for ChunkWriter {
    fn emit(&self, event: SynthEvent) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.error.is_some() {
            return;
        }
        match event {
            SynthEvent::Meta { encoding } => match state.encoding {
                None => match Assembler::create(&self.path, encoding) {
                    Ok(assembler) => {
                        state.assembler = Some(assembler);
                        state.encoding = Some(encoding);
                    }
                    Err(err) => state.error = Some(err),
                },
                Some(existing) if existing == encoding => {}
                Some(_) => {
                    state.error = Some(AppError::inconsistent_format(&self.provider_name));
                }
            },
            SynthEvent::Audio { bytes } => match state.assembler.as_mut() {
                Some(assembler) => {
                    if let Err(err) = assembler.push(&bytes) {
                        state.error = Some(err);
                    }
                }
                None => {
                    state.error = Some(
                        AppError::empty_audio()
                            .with_detail("audio arrived before the format announcement"),
                    );
                }
            },
            SynthEvent::Boundary {
                text,
                offset_ms,
                duration_ms,
                kind,
            } => state.boundaries.push(Boundary {
                text,
                offset_ms,
                duration_ms,
                kind,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::http;
    use crate::providers::{ProviderDescriptor, Tier};
    use crate::settings::{ProxyMode, ProxySettings};
    use async_trait::async_trait;
    use bytes::Bytes;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// What one `synthesize` call does.
    #[derive(Debug, Clone)]
    enum Attempt {
        /// Announce `encoding`, stream `frames` of mono PCM, succeed.
        Ok {
            encoding: ChunkEncoding,
            frames: usize,
        },
        /// Announce the encoding, stream some audio, then fail in a retryable way.
        PartialThenFail {
            encoding: ChunkEncoding,
            frames: usize,
        },
        /// Fail before announcing anything.
        Fail(ProviderError),
        /// Succeed without announcing a format or sending audio.
        Silent,
    }

    struct FakeProvider {
        script: Mutex<Vec<Attempt>>,
        calls: AtomicU32,
        requests: Mutex<Vec<(Option<String>, Option<f32>)>>,
        caps: Caps,
    }

    impl FakeProvider {
        fn new(caps: Caps, script: Vec<Attempt>) -> Arc<Self> {
            Arc::new(Self {
                script: Mutex::new(script),
                calls: AtomicU32::new(0),
                requests: Mutex::new(Vec::new()),
                caps,
            })
        }

        fn calls(&self) -> u32 {
            self.calls.load(Ordering::SeqCst)
        }

        fn requests(&self) -> Vec<(Option<String>, Option<f32>)> {
            self.requests.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl TtsProvider for FakeProvider {
        fn default_voice(&self) -> &str {
            "voice-1"
        }

        fn descriptor(&self) -> ProviderDescriptor {
            ProviderDescriptor {
                id: "fake".into(),
                name: "Fake".into(),
                tier: Tier::Keyless,
                needs_key: false,
                caps: self.caps,
                note: String::new(),
                docs_url: None,
            }
        }

        async fn voices(
            &self,
            _ctx: &ProviderContext,
        ) -> Result<Vec<crate::providers::Voice>, ProviderError> {
            Ok(Vec::new())
        }

        async fn synthesize(
            &self,
            _ctx: &ProviderContext,
            req: ChunkRequest<'_>,
            sink: &dyn ChunkSink,
        ) -> Result<ChunkEncoding, ProviderError> {
            self.requests
                .lock()
                .unwrap()
                .push((req.style.map(str::to_string), req.speed));
            let index = self.calls.fetch_add(1, Ordering::SeqCst) as usize;
            let attempt = {
                let script = self.script.lock().unwrap();
                script.get(index).cloned().unwrap_or(Attempt::Ok {
                    encoding: pcm_encoding(),
                    frames: 2_400,
                })
            };

            match attempt {
                Attempt::Ok { encoding, frames } => {
                    sink.emit(SynthEvent::Meta { encoding });
                    sink.emit(SynthEvent::Audio {
                        bytes: Bytes::from(pcm(frames)),
                    });
                    Ok(encoding)
                }
                Attempt::PartialThenFail { encoding, frames } => {
                    sink.emit(SynthEvent::Meta { encoding });
                    sink.emit(SynthEvent::Audio {
                        bytes: Bytes::from(pcm(frames)),
                    });
                    Err(ProviderError::Network("connection reset".into()))
                }
                Attempt::Fail(err) => Err(err),
                Attempt::Silent => Ok(pcm_encoding()),
            }
        }
    }

    fn pcm_encoding() -> ChunkEncoding {
        ChunkEncoding::Pcm16 {
            sample_rate: 24_000,
            channels: 1,
        }
    }

    /// `frames` mono samples of a quiet ramp — enough for peaks and a duration.
    fn pcm(frames: usize) -> Vec<u8> {
        (0..frames)
            .flat_map(|i| {
                let sample = i16::try_from((i % 2_000) as i32 - 1_000).unwrap_or(0);
                sample.to_le_bytes()
            })
            .collect()
    }

    #[derive(Default)]
    struct CollectSink {
        progress: Mutex<Vec<JobProgress>>,
        /// Cancel the job as soon as this phase is reported.
        cancel_on: Option<JobPhase>,
        token: Option<CancellationToken>,
    }

    impl JobSink for CollectSink {
        fn progress(&self, progress: JobProgress) {
            if let (Some(phase), Some(token)) = (self.cancel_on, &self.token)
                && progress.phase == phase
            {
                token.cancel();
            }
            self.progress.lock().unwrap().push(progress);
        }

        fn done(&self, _job_id: &str, _clip: &Clip) {}

        fn error(&self, _job_id: &str, _error: &AppError) {}

        fn cancelled(&self, _job_id: &str) {}
    }

    impl CollectSink {
        fn phases(&self) -> Vec<JobPhase> {
            self.progress
                .lock()
                .unwrap()
                .iter()
                .map(|p| p.phase)
                .collect()
        }

        fn percents(&self) -> Vec<u8> {
            self.progress
                .lock()
                .unwrap()
                .iter()
                .map(|p| p.percent)
                .collect()
        }
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        paths: AppPaths,
        db: Arc<Db>,
        pacer: Pacer,
        sink: CollectSink,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path().join("data")).unwrap();
        Fixture {
            _dir: dir,
            db: Arc::new(Db::open_in_memory().unwrap()),
            paths,
            pacer: Pacer::new(),
            sink: CollectSink::default(),
        }
    }

    fn args(text: &str) -> SynthArgs {
        SynthArgs {
            provider: "fake".into(),
            model: None,
            voice_id: "voice-1".into(),
            voice_name: Some("Voice One".into()),
            text: text.into(),
            style: None,
            speed: None,
            preset_id: None,
        }
    }

    fn job(fixture: &Fixture, provider: Arc<FakeProvider>, args: SynthArgs) -> Job {
        let descriptor = provider.descriptor();
        Job {
            id: "job-1".into(),
            args,
            clean_markdown: true,
            provider,
            provider_name: descriptor.name,
            caps: descriptor.caps,
            ctx: ProviderContext {
                http: http::build_client(&ProxySettings {
                    mode: ProxyMode::Off,
                    url: None,
                })
                .unwrap(),
                api_key: None,
                provider_cfg: crate::providers::ProviderConfig::default(),
                proxy_url: None,
            },
            paths: fixture.paths.clone(),
            db: Arc::clone(&fixture.db),
            token: CancellationToken::new(),
            model: None,
        }
    }

    fn default_caps() -> Caps {
        Caps {
            streaming: true,
            max_chars: 3_000,
            ..Caps::none()
        }
    }

    fn ok_attempt(frames: usize) -> Attempt {
        Attempt::Ok {
            encoding: pcm_encoding(),
            frames,
        }
    }

    fn tmp_files(fixture: &Fixture) -> Vec<String> {
        std::fs::read_dir(&fixture.paths.tmp)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect()
    }

    fn clip_count(fixture: &Fixture) -> i64 {
        fixture.db.count_clips().unwrap()
    }

    #[tokio::test]
    async fn a_job_writes_a_clip_and_reports_progress() {
        let fx = fixture();
        let provider = FakeProvider::new(default_caps(), vec![ok_attempt(24_000)]);
        let job = job(
            &fx,
            Arc::clone(&provider),
            args("GoTTS turns text into speech."),
        );

        let clip = job.run(&fx.sink, &fx.pacer).await.unwrap();

        assert_eq!(clip.provider, "fake");
        assert_eq!(clip.voice_id, "voice-1");
        assert_eq!(clip.voice_name.as_deref(), Some("Voice One"));
        assert_eq!(clip.format, "wav");
        assert_eq!(clip.source, "synth");
        assert_eq!(clip.chars, 29);
        assert_eq!(clip.bytes, 48_000 + 44);
        assert_eq!(clip.duration_ms, Some(1_000));
        assert_eq!(clip.sample_rate, Some(24_000));
        assert_eq!(clip.channels, Some(1));
        assert_eq!(clip.peaks.as_ref().map(Vec::len), Some(96));
        assert!(
            clip.rel_path
                .starts_with(&chrono::Local::now().format("%Y/%m").to_string()),
            "clips live in clips/YYYY/MM: {}",
            clip.rel_path
        );
        assert!(fx.paths.clip_abs(&clip.rel_path).is_file());
        assert!(tmp_files(&fx).is_empty(), "the .part file is gone");
        assert_eq!(clip_count(&fx), 1);

        assert_eq!(
            fx.sink.phases(),
            vec![
                JobPhase::Preparing,
                JobPhase::Synthesizing,
                JobPhase::Assembling,
                JobPhase::Finalizing
            ]
        );
        assert_eq!(fx.sink.percents(), vec![0, 92, 92, 96]);
        assert_eq!(provider.calls(), 1);
    }

    #[tokio::test]
    async fn a_failed_attempt_is_rewound_before_the_retry() {
        let fx = fixture();
        let provider = FakeProvider::new(
            default_caps(),
            vec![
                Attempt::PartialThenFail {
                    encoding: pcm_encoding(),
                    frames: 4_800,
                },
                ok_attempt(2_400),
            ],
        );
        let job = job(&fx, Arc::clone(&provider), args("Retried chunk."));

        let clip = job.run(&fx.sink, &fx.pacer).await.unwrap();

        assert_eq!(provider.calls(), 2, "one failure, one success");
        assert_eq!(
            clip.bytes,
            4_800 + 44,
            "only the successful attempt's audio may survive"
        );
        assert!(tmp_files(&fx).is_empty());
    }

    #[tokio::test]
    async fn a_permanent_failure_leaves_nothing_behind() {
        let fx = fixture();
        let provider = FakeProvider::new(
            default_caps(),
            vec![Attempt::Fail(ProviderError::InvalidVoice("Nope".into()))],
        );
        let job = job(&fx, provider, args("Never spoken."));

        let err = job.run(&fx.sink, &fx.pacer).await.unwrap_err();

        assert_eq!(err.code, crate::error::ErrorCode::InvalidVoice);
        assert!(!err.retryable);
        assert!(tmp_files(&fx).is_empty());
        assert_eq!(clip_count(&fx), 0);
        assert!(
            !fx.sink.phases().contains(&JobPhase::Assembling),
            "we never got that far"
        );
    }

    #[tokio::test]
    async fn a_provider_that_sends_no_audio_is_an_error() {
        let fx = fixture();
        let provider = FakeProvider::new(default_caps(), vec![Attempt::Silent]);
        let job = job(&fx, provider, args("Silence."));

        let err = job.run(&fx.sink, &fx.pacer).await.unwrap_err();

        assert_eq!(err.code, crate::error::ErrorCode::Upstream);
        assert!(tmp_files(&fx).is_empty());
        assert_eq!(clip_count(&fx), 0);
    }

    #[tokio::test]
    async fn a_format_switch_aborts_the_job() {
        let fx = fixture();
        // Two chunks: the second one announces MP3 after the first announced PCM.
        let long = "Sentence one is here. ".repeat(40);
        let provider = FakeProvider::new(
            Caps {
                max_chars: 500,
                ..default_caps()
            },
            vec![
                ok_attempt(2_400),
                Attempt::Ok {
                    encoding: ChunkEncoding::Mp3,
                    frames: 2_400,
                },
            ],
        );
        let job = job(&fx, Arc::clone(&provider), args(&long));

        let err = job.run(&fx.sink, &fx.pacer).await.unwrap_err();

        assert_eq!(err.code, crate::error::ErrorCode::Upstream);
        assert!(err.message.contains("audio format"), "{}", err.message);
        assert_eq!(provider.calls(), 2);
        assert!(tmp_files(&fx).is_empty());
        assert_eq!(clip_count(&fx), 0);
    }

    #[tokio::test]
    async fn an_undecodable_mp3_still_becomes_a_clip() {
        let fx = fixture();
        let provider = FakeProvider::new(
            default_caps(),
            vec![Attempt::Ok {
                encoding: ChunkEncoding::Mp3,
                frames: 2_400,
            }],
        );
        let job = job(&fx, provider, args("Not really MP3."));

        let clip = job.run(&fx.sink, &fx.pacer).await.unwrap();

        assert_eq!(clip.format, "mp3");
        assert_eq!(clip.peaks, None, "no peaks without a decodable stream");
        assert_eq!(clip.sample_rate, None);
        assert_eq!(clip.channels, None);
        assert_eq!(
            clip.duration_ms,
            Some((4_800 * 8 * 1000 / MP3_FALLBACK_BITRATE_BPS) as i64),
            "duration falls back to the nominal bitrate"
        );
    }

    #[tokio::test]
    async fn cancelling_before_the_first_chunk_stops_the_job() {
        let fx = fixture();
        let provider = FakeProvider::new(default_caps(), vec![ok_attempt(2_400)]);
        let job = job(&fx, Arc::clone(&provider), args("Cancelled."));
        job.token.cancel();

        let err = job.run(&fx.sink, &fx.pacer).await.unwrap_err();

        assert_eq!(err.code, crate::error::ErrorCode::Cancelled);
        assert_eq!(provider.calls(), 0);
        assert!(tmp_files(&fx).is_empty());
        assert_eq!(clip_count(&fx), 0);
    }

    #[tokio::test]
    async fn cancelling_between_chunks_stops_the_job() {
        let fx = fixture();
        let long = "Sentence one is here. ".repeat(40);
        let provider = FakeProvider::new(
            Caps {
                max_chars: 500,
                ..default_caps()
            },
            vec![ok_attempt(2_400), ok_attempt(2_400)],
        );
        let job = job(&fx, Arc::clone(&provider), args(&long));
        let token = job.token.clone();

        let sink = CollectSink {
            cancel_on: Some(JobPhase::Synthesizing),
            token: Some(token),
            ..CollectSink::default()
        };

        let err = job.run(&sink, &fx.pacer).await.unwrap_err();

        assert_eq!(err.code, crate::error::ErrorCode::Cancelled);
        assert_eq!(provider.calls(), 1, "the second chunk is never requested");
        assert!(tmp_files(&fx).is_empty());
        assert_eq!(clip_count(&fx), 0);
    }

    #[tokio::test]
    async fn empty_and_oversized_text_are_rejected_before_any_request() {
        let fx = fixture();
        let provider = FakeProvider::new(default_caps(), vec![ok_attempt(2_400)]);

        let err = job(&fx, Arc::clone(&provider), args("   \n  "))
            .run(&fx.sink, &fx.pacer)
            .await
            .unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::EmptyText);

        let huge = "a".repeat(crate::text::MAX_TEXT_CHARS + 1);
        let err = job(&fx, Arc::clone(&provider), args(&huge))
            .run(&fx.sink, &fx.pacer)
            .await
            .unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::TextTooLong);

        assert_eq!(provider.calls(), 0);
        assert_eq!(clip_count(&fx), 0);
    }

    #[tokio::test]
    async fn style_and_speed_are_only_sent_when_the_provider_supports_them() {
        let fx = fixture();
        let mut request_args = args("Hello.");
        request_args.style = Some("cheerful".into());
        request_args.speed = Some(1.25);

        let unsupported = FakeProvider::new(default_caps(), vec![ok_attempt(2_400)]);
        let clip = job(&fx, Arc::clone(&unsupported), request_args.clone())
            .run(&fx.sink, &fx.pacer)
            .await
            .unwrap();
        assert_eq!(unsupported.requests(), vec![(None, None)]);
        assert_eq!(clip.style, None, "an unsupported style is not recorded");
        assert_eq!(clip.speed, None);

        let supported = FakeProvider::new(
            Caps {
                style_prompt: true,
                speed: true,
                ..default_caps()
            },
            vec![ok_attempt(2_400)],
        );
        let clip = job(&fx, Arc::clone(&supported), request_args)
            .run(&fx.sink, &fx.pacer)
            .await
            .unwrap();
        assert_eq!(
            supported.requests(),
            vec![(Some("cheerful".to_string()), Some(1.25))]
        );
        assert_eq!(clip.style.as_deref(), Some("cheerful"));
        assert_eq!(clip.speed, Some(1.25));
    }

    #[tokio::test]
    async fn the_model_and_normalized_text_land_on_the_clip() {
        let fx = fixture();
        let provider = FakeProvider::new(default_caps(), vec![ok_attempt(2_400)]);
        let mut request_args = args("# Title\n\nSome **bold** text.");
        request_args.model = Some("model-x".into());
        let mut job = job(&fx, provider, request_args);
        job.model = Some("model-x".into());

        let clip = job.run(&fx.sink, &fx.pacer).await.unwrap();

        assert_eq!(clip.model.as_deref(), Some("model-x"));
        assert_eq!(
            clip.text, "Title\n\nSome bold text.",
            "paragraph breaks survive normalization; markdown does not"
        );
        assert_eq!(clip.title, "Title Some bold text");
    }
}
