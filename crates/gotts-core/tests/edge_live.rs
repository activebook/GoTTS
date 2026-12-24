//! Live checks against Microsoft's Read Aloud service (Edge, keyless).
//!
//! Ignored by default: the endpoint is undocumented, needs network access, and is blocked
//! on some networks without a proxy. Run them deliberately:
//!
//! ```text
//! cargo test -p gotts-core --test edge_live -- --ignored --nocapture --test-threads=1
//! ```
//!
//! The adapter picks up `HTTPS_PROXY`/`ALL_PROXY` or the macOS system proxy, so a machine
//! that needs a proxy just needs one configured. `docs/09-testing.md` records what these
//! tests are expected to prove.

use std::sync::Mutex;

use gotts_core::ProviderError;
use gotts_core::providers::edge::EdgeProvider;
use gotts_core::providers::http;
use gotts_core::providers::{
    ChunkRequest, ChunkSink, ProviderConfig, ProviderContext, SynthEvent, TtsProvider,
};
use gotts_core::settings::ProxySettings;

#[derive(Default)]
struct Collect {
    audio: Mutex<Vec<u8>>,
    boundaries: Mutex<Vec<String>>,
    encoding: Mutex<Option<String>>,
}

impl ChunkSink for Collect {
    fn emit(&self, event: SynthEvent) {
        match event {
            SynthEvent::Meta { encoding } => {
                *self.encoding.lock().unwrap() = Some(format!("{encoding:?}"));
            }
            SynthEvent::Audio { bytes } => self.audio.lock().unwrap().extend_from_slice(&bytes),
            SynthEvent::Boundary {
                text, offset_ms, ..
            } => self
                .boundaries
                .lock()
                .unwrap()
                .push(format!("{text}@{offset_ms}")),
        }
    }
}

fn context() -> ProviderContext {
    let proxy = ProxySettings::default();
    ProviderContext {
        http: http::build_client(&proxy).expect("http client"),
        api_key: None,
        provider_cfg: ProviderConfig::default(),
        proxy_url: http::effective_proxy_url(&proxy),
    }
}

fn request<'a>(text: &'a str, voice_id: &'a str) -> ChunkRequest<'a> {
    ChunkRequest {
        text,
        voice_id,
        style: None,
        speed: None,
        pitch_hz: None,
    }
}

#[tokio::test]
#[ignore = "needs network access to speech.platform.bing.com"]
async fn lists_voices() {
    let voices = EdgeProvider::new()
        .voices(&context())
        .await
        .expect("voices/list");

    println!("{} voices", voices.len());
    assert!(voices.len() > 100, "the catalog is large");
    let aria = voices
        .iter()
        .find(|voice| voice.id == "en-US-AriaNeural")
        .expect("a well-known voice");
    assert_eq!(aria.lang.as_deref(), Some("en-US"));
    assert_eq!(aria.gender.as_deref(), Some("Female"));
    assert!(!aria.tags.is_empty());
    assert!(
        !aria.name.contains("Microsoft"),
        "display names drop the vendor prefix: {}",
        aria.name
    );
}

#[tokio::test]
#[ignore = "needs network access to speech.platform.bing.com"]
async fn synthesizes_a_short_sentence_with_word_timings() {
    let sink = Collect::default();
    let encoding = EdgeProvider::new()
        .synthesize(
            &context(),
            request("GoTTS turns text into speech.", "en-US-AriaNeural"),
            &sink,
        )
        .await
        .expect("synthesis");

    let audio = sink.audio.lock().unwrap().clone();
    let boundaries = sink.boundaries.lock().unwrap().clone();
    println!(
        "encoding={encoding:?} bytes={} boundaries={:?}",
        audio.len(),
        boundaries
    );

    assert_eq!(encoding.ext(), "mp3");
    assert!(audio.len() > 4_000, "a sentence is a few kB of MP3");
    assert_eq!(audio[0], 0xFF, "MP3 frames start with a sync byte");
    assert!(
        boundaries.iter().any(|b| b.starts_with("GoTTS@")),
        "word boundaries name the words: {boundaries:?}"
    );
}

#[tokio::test]
#[ignore = "needs network access to speech.platform.bing.com"]
async fn a_chinese_voice_uses_the_locale_from_its_id() {
    let sink = Collect::default();
    EdgeProvider::new()
        .synthesize(
            &context(),
            request("你好，这是一次语音合成测试。", "zh-CN-XiaoxiaoNeural"),
            &sink,
        )
        .await
        .expect("synthesis");

    let audio = sink.audio.lock().unwrap().clone();
    println!("zh bytes={}", audio.len());
    assert!(audio.len() > 4_000);
}

#[tokio::test]
#[ignore = "needs network access to speech.platform.bing.com"]
async fn speed_and_pitch_reach_the_service() {
    let slow = Collect::default();
    EdgeProvider::new()
        .synthesize(
            &context(),
            ChunkRequest {
                text: "The quick brown fox jumps over the lazy dog.",
                voice_id: "en-US-AriaNeural",
                style: None,
                speed: Some(0.75),
                pitch_hz: Some(-10),
            },
            &slow,
        )
        .await
        .expect("slow synthesis");

    let normal = Collect::default();
    EdgeProvider::new()
        .synthesize(
            &context(),
            request(
                "The quick brown fox jumps over the lazy dog.",
                "en-US-AriaNeural",
            ),
            &normal,
        )
        .await
        .expect("normal synthesis");

    let slow_len = slow.audio.lock().unwrap().len();
    let normal_len = normal.audio.lock().unwrap().len();
    println!("slow={slow_len} normal={normal_len}");
    assert!(
        slow_len > normal_len,
        "0.75x must produce more audio than 1.0x"
    );
}

#[tokio::test]
#[ignore = "needs network access to speech.platform.bing.com"]
async fn a_long_chunk_stays_within_the_idle_timeout() {
    let sentence = "GoTTS splits long documents into chunks and stitches them back together. ";
    let text = sentence.repeat(20);
    println!("{} characters", text.len());

    let sink = Collect::default();
    let started = std::time::Instant::now();
    EdgeProvider::new()
        .synthesize(&context(), request(&text, "en-US-AriaNeural"), &sink)
        .await
        .expect("long synthesis");
    let elapsed = started.elapsed();

    let audio = sink.audio.lock().unwrap().clone();
    println!("bytes={} elapsed={elapsed:?}", audio.len());
    assert!(audio.len() > 200_000, "a long chunk is a large MP3");
    assert!(
        elapsed.as_secs() < 120,
        "the 120 s request budget must not be hit: {elapsed:?}"
    );
}

#[tokio::test]
#[ignore = "needs network access to speech.platform.bing.com"]
async fn an_unknown_voice_is_reported_as_invalid() {
    let sink = Collect::default();
    let err = EdgeProvider::new()
        .synthesize(
            &context(),
            request("This should never be spoken.", "en-US-DoesNotExistNeural"),
            &sink,
        )
        .await
        .expect_err("an unknown voice must fail");

    println!("error: {err:?}");
    assert!(
        matches!(err, ProviderError::InvalidVoice(_)),
        "the service closes the socket with 1007 for a bad voice: {err:?}"
    );
    assert!(!err.is_retryable(), "retrying cannot fix a bad voice id");
    assert!(sink.audio.lock().unwrap().is_empty());
}
