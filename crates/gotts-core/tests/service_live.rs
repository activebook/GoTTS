//! End-to-end check of the P2 core path against the **live** Edge service.
//!
//! Everything except the webview is exercised here: `AppService` → engine → Edge
//! adapter → `.part` file → probe → `clips/YYYY/MM/…` → SQLite row, plus a real cancel.
//!
//! Ignored by default (it needs the network). Run with:
//! `cargo test -p gotts-core --test service_live -- --ignored --nocapture --test-threads=1`

use std::sync::Arc;

use gotts_core::{
    AppError, AppPaths, AppService, Clip, Db, JobProgress, JobSink, SettingsStore, SynthArgs,
};
use tokio::sync::mpsc;

struct ChannelSink {
    tx: mpsc::UnboundedSender<String>,
}

impl JobSink for ChannelSink {
    fn progress(&self, progress: JobProgress) {
        let _ = self.tx.send(format!(
            "progress:{}:{}",
            progress.phase as u8 as char, progress.percent
        ));
    }

    fn done(&self, _job_id: &str, clip: &Clip) {
        let _ = self.tx.send(format!("done:{}", clip.id));
    }

    fn error(&self, _job_id: &str, error: &AppError) {
        let _ = self.tx.send(format!("error:{}", error.code));
    }

    fn cancelled(&self, _job_id: &str) {
        let _ = self.tx.send("cancelled".to_string());
    }
}

fn service(dir: &std::path::Path) -> AppService {
    let paths = AppPaths::new(dir.join("data")).unwrap();
    let db = Db::open(&paths.db).unwrap();
    let settings = SettingsStore::load(&paths.settings).unwrap();
    AppService::open(paths, db, settings).unwrap()
}

fn args(text: &str) -> SynthArgs {
    SynthArgs {
        provider: "edge".into(),
        model: None,
        voice_id: "en-US-AriaNeural".into(),
        voice_name: Some("Aria".into()),
        text: text.into(),
        style: None,
        speed: None,
        preset_id: None,
    }
}

/// The first non-progress event.
async fn terminal(mut rx: mpsc::UnboundedReceiver<String>) -> String {
    loop {
        let event = tokio::time::timeout(std::time::Duration::from_secs(120), rx.recv())
            .await
            .expect("no job event within 120s")
            .expect("sink channel closed");
        if !event.starts_with("progress:") {
            return event;
        }
    }
}

#[tokio::test]
#[ignore = "needs the network"]
async fn edge_synthesizes_end_to_end_into_the_library() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(dir.path());

    let (tx, rx) = mpsc::unbounded_channel();
    let sink = Arc::new(ChannelSink { tx });
    service
        .synthesize(args("GoTTS turns text into speech, end to end."), sink)
        .await
        .unwrap();

    let event = terminal(rx).await;
    let clip_id = event
        .strip_prefix("done:")
        .unwrap_or_else(|| panic!("expected a finished clip, got {event}"));

    let clip = service.get_clip(clip_id).await.unwrap().expect("clip row");
    println!(
        "clip {} · {} · {} bytes · {:?} ms · peaks {}",
        clip.id,
        clip.format,
        clip.bytes,
        clip.duration_ms,
        clip.peaks.as_ref().map_or(0, Vec::len)
    );

    assert_eq!(clip.provider, "edge");
    assert_eq!(clip.format, "mp3", "Edge streams MP3 frames");
    assert_eq!(clip.source, "synth");
    assert!(clip.bytes > 5_000, "a real sentence is not a few bytes");
    assert!(clip.duration_ms.unwrap_or(0) > 500);
    assert_eq!(clip.peaks.as_ref().map(Vec::len), Some(96), "MP3 decodes");
    assert!(service.paths.clip_abs(&clip.rel_path).is_file());
    assert_eq!(
        service.list_clips(Default::default()).await.unwrap().total,
        1
    );

    let leftovers: Vec<_> = std::fs::read_dir(&service.paths.tmp)
        .unwrap()
        .flatten()
        .collect();
    assert!(leftovers.is_empty(), "the .part file is gone");
    assert_eq!(service.active_job(), None);
}

#[tokio::test]
#[ignore = "needs the network"]
async fn cancelling_a_long_edge_job_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(dir.path());

    // Two chunks, so a cancel right after start lands while the first one is in flight.
    let long = "This sentence is here to make the job long enough to cancel. ".repeat(60);
    let (tx, rx) = mpsc::unbounded_channel();
    let sink = Arc::new(ChannelSink { tx });
    let job_id = service.synthesize(args(&long), sink).await.unwrap();

    assert!(service.cancel_job(&job_id));
    assert_eq!(terminal(rx).await, "cancelled");

    assert_eq!(
        service.list_clips(Default::default()).await.unwrap().total,
        0
    );
    let leftovers: Vec<_> = std::fs::read_dir(&service.paths.tmp)
        .unwrap()
        .flatten()
        .collect();
    assert!(leftovers.is_empty(), "a cancelled job leaves no .part file");
    assert_eq!(service.active_job(), None);
}
