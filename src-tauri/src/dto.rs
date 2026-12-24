//! Wire types only the shell can build (`docs/04-data-and-storage.md` §2).
//!
//! The webview never receives a filesystem path: a clip travels as an `asset://` URL that
//! is already scoped to `clips/` by `tauri.conf.json`.

use std::path::Path;

use gotts_core::{AppPaths, Clip};
use serde::Serialize;
use specta::Type;

/// A library clip as the webview sees it.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipDto {
    pub id: String,
    pub title: String,
    pub text: String,
    pub provider: String,
    pub model: Option<String>,
    pub voice_id: String,
    pub voice_name: Option<String>,
    pub style: Option<String>,
    pub speed: Option<f32>,
    /// `"wav"` or `"mp3"`.
    pub format: String,
    pub bytes: i64,
    pub duration_ms: Option<i64>,
    pub sample_rate: Option<i64>,
    pub channels: Option<i64>,
    /// 96 values in `0..=100`, or `null` when peaks could not be computed.
    pub peaks: Option<Vec<u8>>,
    pub chars: i64,
    pub created_at: i64,
    pub updated_at: i64,
    /// `"synth"` | `"import_v1"`.
    pub source: String,
    /// The row exists but the audio file is gone (deleted outside the app).
    pub missing: bool,
    /// Ready for `<audio src>`.
    pub asset_url: String,
}

impl ClipDto {
    pub fn new(clip: &Clip, paths: &AppPaths) -> Self {
        let abs = paths.clip_abs(&clip.rel_path);
        Self {
            id: clip.id.clone(),
            title: clip.title.clone(),
            text: clip.text.clone(),
            provider: clip.provider.clone(),
            model: clip.model.clone(),
            voice_id: clip.voice_id.clone(),
            voice_name: clip.voice_name.clone(),
            style: clip.style.clone(),
            speed: clip.speed,
            format: clip.format.clone(),
            bytes: clip.bytes,
            duration_ms: clip.duration_ms,
            sample_rate: clip.sample_rate,
            channels: clip.channels,
            peaks: clip.peaks.clone(),
            chars: clip.chars,
            created_at: clip.created_at,
            updated_at: clip.updated_at,
            source: clip.source.clone(),
            missing: !abs.is_file(),
            asset_url: asset_url(&abs),
        }
    }
}

/// One page of clips, with paths already replaced by asset URLs.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipPageDto {
    pub clips: Vec<ClipDto>,
    /// Every match, not just this page.
    pub total: i64,
    pub next_offset: Option<i64>,
}

/// The `asset://` URL for a file — byte-for-byte what `convertFileSrc()` builds in JS, so
/// `<audio src>` works while the webview still never sees a path.
///
/// The whole absolute path is percent-encoded (slashes included), exactly like
/// `encodeURIComponent`; Tauri's asset protocol decodes it again.
pub fn asset_url(abs: &Path) -> String {
    let host = if cfg!(windows) {
        "http://asset.localhost"
    } else {
        "asset://localhost"
    };
    let mut url = format!("{host}/");
    for byte in abs.to_string_lossy().as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                url.push(*byte as char);
            }
            other => url.push_str(&format!("%{other:02X}")),
        }
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_urls_match_convert_file_src() {
        let host = if cfg!(windows) {
            "http://asset.localhost"
        } else {
            "asset://localhost"
        };
        assert_eq!(
            asset_url(Path::new("/Users/me/clips/2026/12/a b.wav")),
            format!("{host}/%2FUsers%2Fme%2Fclips%2F2026%2F12%2Fa%20b.wav")
        );
        assert_eq!(
            asset_url(Path::new("/tmp/ünïcode.mp3")),
            format!("{host}/%2Ftmp%2F%C3%BCn%C3%AFcode.mp3")
        );
    }

    #[test]
    fn a_clip_without_its_file_is_reported_missing() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path().join("data")).unwrap();
        let clip = Clip {
            id: "01H".into(),
            title: "Title".into(),
            text: "Text".into(),
            provider: "edge".into(),
            model: None,
            voice_id: "en-US-AriaNeural".into(),
            voice_name: Some("Aria".into()),
            style: None,
            speed: None,
            format: "wav".into(),
            rel_path: "2026/12/gone.wav".into(),
            bytes: 10,
            duration_ms: None,
            sample_rate: None,
            channels: None,
            peaks: None,
            chars: 4,
            created_at: 1,
            updated_at: 1,
            source: "synth".into(),
        };

        let dto = ClipDto::new(&clip, &paths);
        assert!(dto.missing);
        assert!(dto.asset_url.ends_with("%2F2026%2F12%2Fgone.wav"));

        std::fs::create_dir_all(paths.clips.join("2026/12")).unwrap();
        std::fs::write(paths.clips.join("2026/12/gone.wav"), b"x").unwrap();
        assert!(!ClipDto::new(&clip, &paths).missing);
    }
}
