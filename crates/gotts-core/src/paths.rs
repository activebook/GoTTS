//! Filesystem layout (`docs/04-data-and-storage.md` §1).
//!
//! The shell resolves the root (`app_data_dir()`, or `GOTTS_DATA_DIR` in dev) and hands
//! it to [`AppPaths`]; everything else derives from it.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::AppError;

/// All directories and files GoTTS owns, under one root.
#[derive(Debug, Clone)]
pub struct AppPaths {
    /// `~/Library/Application Support/com.activebook.gotts` (macOS).
    pub root: PathBuf,
    /// `gotts.db`
    pub db: PathBuf,
    /// `settings.json` (non-secret settings only).
    pub settings: PathBuf,
    /// `clips/` — the only place audio output lives.
    pub clips: PathBuf,
    /// `cache/`
    pub cache: PathBuf,
    /// `cache/voices/` — per-provider voice catalogs.
    pub voices: PathBuf,
    /// `cache/tmp/` — in-progress job output (`.part`), same volume as `clips/`.
    pub tmp: PathBuf,
    /// `logs/` — `gotts.log`, rotated.
    pub logs: PathBuf,
}

impl AppPaths {
    /// Create the directory tree under `root`.
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, AppError> {
        let root = root.into();
        let paths = Self {
            db: root.join("gotts.db"),
            settings: root.join("settings.json"),
            clips: root.join("clips"),
            cache: root.join("cache"),
            voices: root.join("cache").join("voices"),
            tmp: root.join("cache").join("tmp"),
            logs: root.join("logs"),
            root,
        };
        for dir in [
            &paths.root,
            &paths.clips,
            &paths.cache,
            &paths.voices,
            &paths.tmp,
            &paths.logs,
        ] {
            fs::create_dir_all(dir)?;
        }
        Ok(paths)
    }

    /// Absolute path of a clip from its DB `rel_path`.
    pub fn clip_abs(&self, rel_path: &str) -> PathBuf {
        self.clips.join(rel_path)
    }

    /// Guard for anything that touches the filesystem on behalf of the webview:
    /// only paths inside `clips/` are allowed.
    pub fn is_inside_clips(&self, path: &Path) -> bool {
        path.starts_with(&self.clips)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_the_documented_tree() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path().join("com.activebook.gotts")).unwrap();

        for p in [
            &paths.root,
            &paths.clips,
            &paths.cache,
            &paths.voices,
            &paths.tmp,
            &paths.logs,
        ] {
            assert!(p.is_dir(), "{} should exist", p.display());
        }
        assert_eq!(paths.db.file_name().unwrap(), "gotts.db");
        assert_eq!(paths.settings.file_name().unwrap(), "settings.json");
        assert!(paths.tmp.starts_with(&paths.cache));
        assert!(paths.voices.starts_with(&paths.cache));
    }

    #[test]
    fn clip_guard_rejects_paths_outside_clips() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(dir.path()).unwrap();

        let inside = paths.clip_abs("2026/12/clip.wav");
        assert!(paths.is_inside_clips(&inside));
        assert!(!paths.is_inside_clips(&paths.settings));
        assert!(!paths.is_inside_clips(Path::new("/etc/passwd")));
    }
}
