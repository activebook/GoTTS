//! Non-secret settings (`settings.json`) — `docs/04-data-and-storage.md` §3.
//!
//! Secrets never live here (keychain only, ADR-014) and window geometry is owned by
//! `tauri-plugin-window-state` (ADR-029).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::error::AppError;

/// Current `settings.json` schema version.
pub const SETTINGS_SCHEMA: u32 = 2;

/// Default Edge voice used until the catalog is loaded / the user picks another one.
pub const DEFAULT_EDGE_VOICE_ID: &str = "en-US-AriaNeural";
pub const DEFAULT_EDGE_VOICE_NAME: &str = "Aria";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    #[default]
    System,
    Manual,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct ProxySettings {
    pub mode: ProxyMode,
    /// Required when `mode == Manual`.
    pub url: Option<String>,
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            mode: ProxyMode::System,
            url: None,
        }
    }
}

/// The voice the composer will use for the next generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct ActiveVoice {
    /// Provider id (`edge`, `gemini`, …).
    pub provider: String,
    /// Model id; `None` for providers without model choice (Edge).
    pub model: Option<String>,
    pub voice_id: String,
    pub voice_name: Option<String>,
}

impl Default for ActiveVoice {
    fn default() -> Self {
        Self {
            provider: "edge".to_string(),
            model: None,
            voice_id: DEFAULT_EDGE_VOICE_ID.to_string(),
            voice_name: Some(DEFAULT_EDGE_VOICE_NAME.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct GeminiSettings {
    pub model: String,
}

impl Default for GeminiSettings {
    fn default() -> Self {
        Self {
            model: "gemini-3.8-flash-tts".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct OpenRouterSettings {
    /// The free model the user pinned (never hardcoded; see `docs/05` §8.5).
    pub pinned_model: Option<String>,
    pub pinned_model_name: Option<String>,
    /// Unix ms when the pin was set.
    #[specta(type = Option<f64>)]
    pub pinned_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct OpenAiCompatSettings {
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub voice: String,
    /// `pcm` | `mp3` | `wav`
    pub format: String,
    pub speed: Option<f32>,
}

impl Default for OpenAiCompatSettings {
    fn default() -> Self {
        Self {
            base_url: None,
            model: None,
            voice: "alloy".to_string(),
            format: "pcm".to_string(),
            speed: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct ElevenLabsSettings {
    pub model: String,
}

impl Default for ElevenLabsSettings {
    fn default() -> Self {
        Self {
            model: "eleven_multilingual_v2".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct CartesiaSettings {
    pub model: String,
}

impl Default for CartesiaSettings {
    fn default() -> Self {
        Self {
            model: "sonic-2".to_string(),
        }
    }
}

/// Per-provider non-secret configuration. Keys live in the keychain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderSettings {
    pub gemini: GeminiSettings,
    pub openrouter: OpenRouterSettings,
    pub openai_compat: OpenAiCompatSettings,
    pub elevenlabs: ElevenLabsSettings,
    pub cartesia: CartesiaSettings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MigrationSettings {
    /// Unix ms when the v1 import finished; `None` = not migrated yet.
    #[specta(type = Option<f64>)]
    pub v1_done_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub schema: u32,
    pub theme: Theme,
    pub auto_play: bool,
    pub clean_markdown: bool,
    pub active_voice: ActiveVoice,
    pub active_preset_id: Option<String>,
    pub style: String,
    pub proxy: ProxySettings,
    pub providers: ProviderSettings,
    pub migration: MigrationSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema: SETTINGS_SCHEMA,
            theme: Theme::System,
            auto_play: true,
            clean_markdown: true,
            active_voice: ActiveVoice::default(),
            active_preset_id: None,
            style: String::new(),
            proxy: ProxySettings::default(),
            providers: ProviderSettings::default(),
            migration: MigrationSettings::default(),
        }
    }
}

/// Partial update accepted by `update_settings`. Absent fields are left untouched;
/// `providers` and `proxy` are replaced as whole blocks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsPatch {
    pub theme: Option<Theme>,
    pub auto_play: Option<bool>,
    pub clean_markdown: Option<bool>,
    pub active_voice: Option<ActiveVoice>,
    pub style: Option<String>,
    pub proxy: Option<ProxySettings>,
    pub providers: Option<ProviderSettings>,
}

impl Settings {
    /// Merge a patch and validate the result. Returns the new settings on success and
    /// leaves `self` untouched on failure.
    pub fn patched(&self, patch: SettingsPatch) -> Result<Self, AppError> {
        let mut next = self.clone();
        if let Some(theme) = patch.theme {
            next.theme = theme;
        }
        if let Some(auto_play) = patch.auto_play {
            next.auto_play = auto_play;
        }
        if let Some(clean_markdown) = patch.clean_markdown {
            next.clean_markdown = clean_markdown;
        }
        if let Some(active_voice) = patch.active_voice {
            next.active_voice = active_voice;
        }
        if let Some(style) = patch.style {
            next.style = style;
        }
        if let Some(proxy) = patch.proxy {
            next.proxy = proxy;
        }
        if let Some(providers) = patch.providers {
            next.providers = providers;
        }
        next.validate()?;
        Ok(next)
    }

    /// Reject settings that would break the HTTP client at runtime.
    pub fn validate(&self) -> Result<(), AppError> {
        if self.proxy.mode == ProxyMode::Manual {
            let url = self.proxy.url.as_deref().unwrap_or_default();
            validate_proxy_url(url)?;
        }
        if self.active_voice.provider.trim().is_empty() {
            return Err(AppError::unsupported("A voice must be selected."));
        }
        if self.active_voice.voice_id.trim().is_empty() {
            return Err(AppError::unsupported("A voice must be selected."));
        }
        if let Some(url) = self
            .providers
            .openai_compat
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
        {
            let lower = url.to_ascii_lowercase();
            if !(lower.starts_with("http://") || lower.starts_with("https://")) {
                return Err(AppError::unsupported(
                    "Base URL must start with http:// or https://.",
                ));
            }
        }
        if !matches!(
            self.providers.openai_compat.format.as_str(),
            "pcm" | "wav" | "mp3"
        ) {
            return Err(AppError::unsupported("Format must be pcm, wav or mp3."));
        }
        Ok(())
    }
}

/// Manual proxy URLs must be `http(s)://host[:port]` or `socks5(h)://host[:port]`.
fn validate_proxy_url(url: &str) -> Result<(), AppError> {
    const SCHEMES: [&str; 4] = ["http://", "https://", "socks5://", "socks5h://"];
    const MESSAGE: &str =
        "Proxy URL must start with http://, https://, socks5:// or socks5h:// and include a host.";

    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let Some(rest) = SCHEMES.iter().find_map(|scheme| lower.strip_prefix(scheme)) else {
        return Err(AppError::unsupported(MESSAGE));
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // Strip credentials, then require a non-empty host.
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let host = host_port.split(':').next().unwrap_or_default();
    if host.is_empty() {
        return Err(AppError::unsupported(MESSAGE));
    }
    Ok(())
}

/// Loads, validates and atomically persists `settings.json`.
#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
    current: Mutex<Settings>,
}

impl SettingsStore {
    /// Load from `path`; a missing file yields defaults. A corrupt file is logged and
    /// replaced by defaults (startup must never fail because of settings).
    pub fn load(path: impl Into<PathBuf>) -> Result<Self, AppError> {
        let path = path.into();
        let mut settings = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Settings>(&bytes) {
                Ok(settings) => settings,
                Err(err) => {
                    tracing::warn!(path = %path.display(), %err, "settings.json is unreadable; using defaults");
                    Settings::default()
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(err) => return Err(AppError::io(err)),
        };

        if settings.schema > SETTINGS_SCHEMA {
            tracing::warn!(
                found = settings.schema,
                supported = SETTINGS_SCHEMA,
                "settings.json was written by a newer GoTTS; unknown fields will be dropped on save"
            );
        }
        settings.schema = SETTINGS_SCHEMA;

        if let Err(err) = settings.validate() {
            tracing::warn!(%err, "settings.json failed validation; resetting the offending field");
            settings.proxy = ProxySettings::default();
            if settings.validate().is_err() {
                settings.active_voice = ActiveVoice::default();
            }
        }

        Ok(Self {
            path,
            current: Mutex::new(settings),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Snapshot of the current settings.
    pub fn get(&self) -> Settings {
        self.lock().clone()
    }

    /// Merge a patch, validate, persist atomically, and return the new settings.
    pub fn update(&self, patch: SettingsPatch) -> Result<Settings, AppError> {
        let mut guard = self.lock();
        let next = guard.patched(patch)?;
        write_atomic(&self.path, &next)?;
        *guard = next.clone();
        Ok(next)
    }

    /// Replace the whole settings object (used by the v1 migration).
    pub fn replace(&self, settings: Settings) -> Result<Settings, AppError> {
        settings.validate()?;
        let mut guard = self.lock();
        write_atomic(&self.path, &settings)?;
        *guard = settings.clone();
        Ok(settings)
    }

    fn lock(&self) -> MutexGuard<'_, Settings> {
        // A poisoned mutex only means a previous writer panicked mid-update; the value
        // is still a valid Settings, so recover instead of propagating the panic.
        self.current
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn write_atomic(path: &Path, settings: &Settings) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_vec_pretty(settings).map_err(AppError::io)?;
    fs::write(&tmp, json)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_documented_file() {
        let s = Settings::default();
        assert_eq!(s.schema, 2);
        assert_eq!(s.theme, Theme::System);
        assert!(s.auto_play);
        assert!(s.clean_markdown);
        assert_eq!(s.active_voice.provider, "edge");
        assert_eq!(s.active_voice.voice_id, "en-US-AriaNeural");
        assert_eq!(s.providers.gemini.model, "gemini-3.8-flash-tts");
        assert_eq!(s.providers.openai_compat.voice, "alloy");
        assert_eq!(s.migration.v1_done_at, None);

        let json = serde_json::to_value(&s).unwrap();
        assert!(json.get("activeVoice").is_some(), "camelCase on the wire");
        assert!(json.get("cleanMarkdown").is_some());
        assert!(
            json["providers"].get("openaiCompat").is_some(),
            "per-provider blocks are nested under `providers`"
        );
        assert!(
            json.get("window").is_none(),
            "geometry is owned by window-state"
        );
    }

    #[test]
    fn missing_file_yields_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::load(dir.path().join("settings.json")).unwrap();
        assert_eq!(store.get(), Settings::default());
    }

    #[test]
    fn update_persists_and_merges() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let store = SettingsStore::load(&path).unwrap();

        let updated = store
            .update(SettingsPatch {
                theme: Some(Theme::Dark),
                clean_markdown: Some(false),
                ..SettingsPatch::default()
            })
            .unwrap();
        assert_eq!(updated.theme, Theme::Dark);
        assert!(!updated.clean_markdown);
        assert!(updated.auto_play, "untouched fields survive");

        // Reload from disk to prove the write happened.
        let reloaded = SettingsStore::load(&path).unwrap().get();
        assert_eq!(reloaded, updated);
    }

    #[test]
    fn invalid_manual_proxy_is_rejected_and_not_persisted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let store = SettingsStore::load(&path).unwrap();

        let bad = SettingsPatch {
            proxy: Some(ProxySettings {
                mode: ProxyMode::Manual,
                url: Some("ftp://proxy".into()),
            }),
            ..SettingsPatch::default()
        };
        let err = store.update(bad).unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Unsupported);
        assert!(!path.exists(), "nothing is written when validation fails");
        assert_eq!(store.get().proxy, ProxySettings::default());
    }

    #[test]
    fn manual_proxy_accepts_supported_schemes() {
        for url in [
            "http://127.0.0.1:7890",
            "https://user:pw@proxy.example.com:8443",
            "socks5://127.0.0.1:1080",
            "SOCKS5H://localhost:1080",
        ] {
            assert!(validate_proxy_url(url).is_ok(), "{url} should be valid");
        }
        for url in ["", "proxy:7890", "http://", "socks5://:1080"] {
            assert!(validate_proxy_url(url).is_err(), "{url} should be invalid");
        }
    }

    #[test]
    fn corrupt_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, b"{ oops").unwrap();

        let store = SettingsStore::load(&path).unwrap();
        assert_eq!(store.get(), Settings::default());
    }

    #[test]
    fn unknown_fields_are_dropped_and_schema_is_pinned() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(
            &path,
            br#"{"schema":1,"theme":"light","somethingNew":true}"#,
        )
        .unwrap();

        let store = SettingsStore::load(&path).unwrap();
        let settings = store.get();
        assert_eq!(settings.theme, Theme::Light);
        assert_eq!(settings.schema, SETTINGS_SCHEMA);

        let raw = fs::read_to_string(&path).unwrap();
        assert!(
            raw.contains("somethingNew"),
            "file is not rewritten on load"
        );
        store
            .update(SettingsPatch {
                style: Some("warm".into()),
                ..SettingsPatch::default()
            })
            .unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(
            !raw.contains("somethingNew"),
            "unknown keys are dropped on save"
        );
    }

    #[test]
    fn empty_active_voice_is_rejected() {
        let err = Settings::default()
            .patched(SettingsPatch {
                active_voice: Some(ActiveVoice {
                    provider: "edge".into(),
                    model: None,
                    voice_id: "  ".into(),
                    voice_name: None,
                }),
                ..SettingsPatch::default()
            })
            .unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Unsupported);
    }
}
