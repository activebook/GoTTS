//! Error types shared by the core and the shell.
//!
//! - [`ProviderError`] — what a provider adapter returns (adapter-level).
//! - [`AppError`] — what crosses the IPC boundary (user-level).
//!
//! [`AppError::from_provider_err`] owns the **single** code → message mapping
//! (`docs/02-architecture.md` §6.3, `docs/03-providers.md` §1), so the UI only renders
//! fields and never parses strings.

use std::fmt::Display;

use serde::Serialize;
use specta::Type;

/// Stable error codes. Serialized as `E_*` strings; the UI maps `code` → copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Type)]
pub enum ErrorCode {
    #[serde(rename = "E_AUTH")]
    Auth,
    #[serde(rename = "E_MISSING_KEY")]
    MissingKey,
    #[serde(rename = "E_RATE_LIMIT")]
    RateLimit,
    #[serde(rename = "E_QUOTA")]
    Quota,
    #[serde(rename = "E_NETWORK")]
    Network,
    #[serde(rename = "E_TIMEOUT")]
    Timeout,
    #[serde(rename = "E_INVALID_VOICE")]
    InvalidVoice,
    #[serde(rename = "E_UPSTREAM")]
    Upstream,
    #[serde(rename = "E_TEXT_TOO_LONG")]
    TextTooLong,
    #[serde(rename = "E_EMPTY_TEXT")]
    EmptyText,
    #[serde(rename = "E_BUSY")]
    Busy,
    #[serde(rename = "E_IO")]
    Io,
    #[serde(rename = "E_CANCELLED")]
    Cancelled,
    #[serde(rename = "E_UNSUPPORTED")]
    Unsupported,
}

impl ErrorCode {
    /// Wire/logging form, e.g. `"E_RATE_LIMIT"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auth => "E_AUTH",
            Self::MissingKey => "E_MISSING_KEY",
            Self::RateLimit => "E_RATE_LIMIT",
            Self::Quota => "E_QUOTA",
            Self::Network => "E_NETWORK",
            Self::Timeout => "E_TIMEOUT",
            Self::InvalidVoice => "E_INVALID_VOICE",
            Self::Upstream => "E_UPSTREAM",
            Self::TextTooLong => "E_TEXT_TOO_LONG",
            Self::EmptyText => "E_EMPTY_TEXT",
            Self::Busy => "E_BUSY",
            Self::Io => "E_IO",
            Self::Cancelled => "E_CANCELLED",
            Self::Unsupported => "E_UNSUPPORTED",
        }
    }
}

impl Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the UI should offer next to an error message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ErrorAction {
    OpenProviders,
    Retry,
    PickVoice,
    RevealData,
}

/// User-level error. Wire shape (`docs/02` §6.3):
/// `{ code, message, detail?, retryable, retryAfterMs?, action? }`.
#[derive(Debug, Clone, Serialize, Type, thiserror::Error)]
#[error("{code}: {message}")]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: ErrorCode,
    /// User-facing, already mapped. Rendered verbatim by the UI.
    pub message: String,
    /// Dev detail (upstream body snippet ≤ 300 chars, never a secret).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub retryable: bool,
    /// Only set for `E_RATE_LIMIT`.
    ///
    /// Remapped to `number` in the TypeScript bindings: specta refuses to export
    /// BigInt-style integers, and a millisecond delay is far below 2^53.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[specta(type = Option<f64>)]
    pub retry_after_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<ErrorAction>,
}

impl AppError {
    fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            detail: None,
            retryable: false,
            retry_after_ms: None,
            action: None,
        }
    }

    /// Attach dev detail (sanitized: control chars stripped, ≤ 300 chars).
    #[must_use]
    pub fn with_detail(mut self, detail: impl Display) -> Self {
        self.detail = Some(sanitize_detail(&detail.to_string()));
        self
    }

    #[must_use]
    pub const fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    #[must_use]
    pub const fn action(mut self, action: ErrorAction) -> Self {
        self.action = Some(action);
        self
    }

    // ── Constructors (messages come from docs/01-product-ux.md §3.4) ──────────

    pub fn auth(provider: &str) -> Self {
        Self::new(
            ErrorCode::Auth,
            format!("Your {provider} key was rejected. Check it in Providers."),
        )
        .action(ErrorAction::OpenProviders)
    }

    pub fn missing_key(provider: &str) -> Self {
        Self::new(
            ErrorCode::MissingKey,
            format!("{provider} needs an API key first."),
        )
        .action(ErrorAction::OpenProviders)
    }

    pub fn rate_limit(provider: &str, retry_after_ms: Option<u64>) -> Self {
        let wait = match retry_after_ms {
            Some(ms) if ms > 0 => {
                format!("Try again in {}s.", ms.div_ceil(1000))
            }
            _ => "Try again shortly.".to_string(),
        };
        Self {
            retry_after_ms,
            ..Self::new(
                ErrorCode::RateLimit,
                format!("{provider} is rate-limited right now. {wait}"),
            )
            .retryable(true)
            .action(ErrorAction::Retry)
        }
    }

    pub fn quota(provider: &str) -> Self {
        Self::new(
            ErrorCode::Quota,
            format!("{provider} says you're out of quota/credit."),
        )
        .action(ErrorAction::OpenProviders)
    }

    pub fn network(provider: &str) -> Self {
        Self::new(
            ErrorCode::Network,
            format!("Couldn't reach {provider}. Check your connection or proxy."),
        )
        .retryable(true)
        .action(ErrorAction::Retry)
    }

    pub fn timeout(provider: &str) -> Self {
        Self::new(
            ErrorCode::Timeout,
            format!("{provider} took too long to respond."),
        )
        .retryable(true)
        .action(ErrorAction::Retry)
    }

    pub fn invalid_voice(provider: &str) -> Self {
        Self::new(
            ErrorCode::InvalidVoice,
            format!("This voice isn't available on {provider} anymore. Pick another."),
        )
        .action(ErrorAction::PickVoice)
    }

    pub fn upstream(provider: &str, status: u16, detail: Option<String>) -> Self {
        let mut err = Self::new(
            ErrorCode::Upstream,
            format!("{provider} returned an error ({status})."),
        )
        .retryable(status >= 500)
        .action(ErrorAction::Retry);
        if let Some(detail) = detail {
            err = err.with_detail(detail);
        }
        err
    }

    /// The provider stream closed without producing a single byte of audio.
    pub fn empty_audio() -> Self {
        Self::new(ErrorCode::Upstream, "The provider returned no audio.")
            .retryable(true)
            .action(ErrorAction::Retry)
    }

    /// A provider announced a different audio format for a later chunk
    /// (`docs/05-algorithms.md` §4.3) — we never mix formats silently.
    pub fn inconsistent_format(provider: &str) -> Self {
        Self::new(
            ErrorCode::Upstream,
            format!("{provider} changed the audio format mid-clip."),
        )
        .action(ErrorAction::Retry)
    }

    pub fn text_too_long() -> Self {
        Self::new(
            ErrorCode::TextTooLong,
            "Text is too long (max 50,000 chars).",
        )
    }
    pub fn empty_text() -> Self {
        Self::new(ErrorCode::EmptyText, "Nothing to synthesize.")
    }

    pub fn busy() -> Self {
        Self::new(ErrorCode::Busy, "Another clip is still generating.")
    }

    pub fn io(detail: impl Display) -> Self {
        Self::new(ErrorCode::Io, "Couldn't save the clip to disk.")
            .action(ErrorAction::RevealData)
            .with_detail(detail)
    }

    /// Same code as [`AppError::io`] but for local failures that are *not* about writing a
    /// clip: resolving the data directory, a blocking task that panicked, opening a folder.
    pub fn local(detail: impl Display) -> Self {
        Self::new(ErrorCode::Io, "Something went wrong on this computer.")
            .action(ErrorAction::RevealData)
            .with_detail(detail)
    }

    pub fn cancelled() -> Self {
        Self::new(ErrorCode::Cancelled, "Generation cancelled.")
    }

    /// The OS keychain refused a read/write (`docs/04-data-and-storage.md` §4).
    ///
    /// Shown verbatim on the Providers card, so the wording is part of the UX contract.
    pub fn keychain(detail: impl Display) -> Self {
        Self::new(ErrorCode::Io, "Keychain unavailable — key not saved.")
            .action(ErrorAction::OpenProviders)
            .with_detail(detail)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unsupported, message)
    }

    /// The one place that turns an adapter error into a user-facing error.
    #[must_use]
    pub fn from_provider_err(provider_name: &str, err: ProviderError) -> Self {
        let p = provider_name;
        match err {
            ProviderError::MissingKey => Self::missing_key(p),
            ProviderError::Auth => Self::auth(p),
            ProviderError::RateLimited { retry_after_ms } => Self::rate_limit(p, retry_after_ms),
            ProviderError::Quota => Self::quota(p),
            ProviderError::InvalidVoice(voice) => {
                Self::invalid_voice(p).with_detail(format!("voice: {voice}"))
            }
            ProviderError::Network(detail) => Self::network(p).with_detail(detail),
            ProviderError::Timeout => Self::timeout(p),
            ProviderError::Upstream { status, body } => {
                let detail = if body.trim().is_empty() {
                    None
                } else {
                    Some(body)
                };
                match status {
                    401 | 403 => Self::auth(p),
                    402 => Self::quota(p),
                    429 => Self::rate_limit(p, None),
                    _ => Self::upstream(p, status, detail),
                }
            }
            ProviderError::Cancelled => Self::cancelled(),
            ProviderError::Unsupported(what) => {
                Self::unsupported(format!("{p} can't do that: {what}"))
            }
            ProviderError::Config(message) => Self::unsupported(message),
        }
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        Self::io(err)
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        Self::io(err)
    }
}

/// Adapter-level failure. Adapters return this; they never build `AppError`s.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ProviderError {
    #[error("no API key configured")]
    MissingKey,
    #[error("API key rejected")]
    Auth,
    #[error("rate limited")]
    RateLimited { retry_after_ms: Option<u64> },
    #[error("out of quota or credit")]
    Quota,
    #[error("invalid voice: {0}")]
    InvalidVoice(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("request timed out")]
    Timeout,
    #[error("upstream error {status}")]
    Upstream { status: u16, body: String },
    #[error("cancelled")]
    Cancelled,
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// The user has not finished configuring this provider (base URL, model, …).
    /// Becomes `E_UNSUPPORTED` with the message verbatim — it is written for the user.
    #[error("{0}")]
    Config(String),
}

impl ProviderError {
    /// Whether the engine may retry this failure (`docs/05-algorithms.md` §9).
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        match self {
            Self::Network(_) | Self::Timeout | Self::RateLimited { .. } => true,
            Self::Upstream { status, .. } => *status >= 500,
            Self::MissingKey
            | Self::Auth
            | Self::Quota
            | Self::InvalidVoice(_)
            | Self::Cancelled
            | Self::Unsupported(_)
            | Self::Config(_) => false,
        }
    }

    /// Map an HTTP status to the adapter error (`docs/03-providers.md` §4).
    #[must_use]
    pub fn from_status(status: u16, body: impl Into<String>, retry_after_ms: Option<u64>) -> Self {
        let body = body.into();
        match status {
            401 | 403 => Self::Auth,
            402 => Self::Quota,
            408 => Self::Timeout,
            429 => Self::RateLimited { retry_after_ms },
            _ => Self::Upstream { status, body },
        }
    }
}

/// Strip control characters and truncate to 300 chars (no secrets ever reach here,
/// but upstream bodies can be huge or contain escape sequences).
fn sanitize_detail(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= 300 {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(300).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_serialize_to_e_prefixed_strings() {
        let json = serde_json::to_string(&ErrorCode::RateLimit).unwrap();
        assert_eq!(json, "\"E_RATE_LIMIT\"");
        assert_eq!(ErrorCode::TextTooLong.as_str(), "E_TEXT_TOO_LONG");
    }

    #[test]
    fn provider_errors_map_to_documented_codes() {
        let cases = [
            (ProviderError::MissingKey, ErrorCode::MissingKey, false),
            (ProviderError::Auth, ErrorCode::Auth, false),
            (
                ProviderError::RateLimited {
                    retry_after_ms: Some(2000),
                },
                ErrorCode::RateLimit,
                true,
            ),
            (ProviderError::Quota, ErrorCode::Quota, false),
            (
                ProviderError::InvalidVoice("Kore".into()),
                ErrorCode::InvalidVoice,
                false,
            ),
            (
                ProviderError::Network("dns".into()),
                ErrorCode::Network,
                true,
            ),
            (ProviderError::Timeout, ErrorCode::Timeout, true),
            (
                ProviderError::Upstream {
                    status: 503,
                    body: "busy".into(),
                },
                ErrorCode::Upstream,
                true,
            ),
            (ProviderError::Cancelled, ErrorCode::Cancelled, false),
            (
                ProviderError::Unsupported("style".into()),
                ErrorCode::Unsupported,
                false,
            ),
            (
                ProviderError::Config("Set the Base URL first.".into()),
                ErrorCode::Unsupported,
                false,
            ),
        ];
        for (err, code, retryable) in cases {
            let app = AppError::from_provider_err("Gemini", err);
            assert_eq!(app.code, code);
            assert_eq!(app.retryable, retryable);
            // Every provider-attributed failure names the provider; the two that are not
            // about a provider (cancelled, unsupported capability) must not.
            if code != ErrorCode::Cancelled && code != ErrorCode::Unsupported {
                assert!(
                    app.message.contains("Gemini"),
                    "{code:?} should name the provider, got: {}",
                    app.message
                );
            }
        }
    }

    #[test]
    fn upstream_status_overrides() {
        let auth = AppError::from_provider_err(
            "Gemini",
            ProviderError::Upstream {
                status: 401,
                body: String::new(),
            },
        );
        assert_eq!(auth.code, ErrorCode::Auth);

        let quota = AppError::from_provider_err(
            "OpenRouter",
            ProviderError::Upstream {
                status: 402,
                body: String::new(),
            },
        );
        assert_eq!(quota.code, ErrorCode::Quota);
    }

    #[test]
    fn rate_limit_message_rounds_up_seconds() {
        let err = AppError::rate_limit("OpenRouter", Some(1500));
        assert_eq!(
            err.message,
            "OpenRouter is rate-limited right now. Try again in 2s."
        );
        assert_eq!(err.retry_after_ms, Some(1500));
    }

    #[test]
    fn detail_is_sanitized_and_truncated() {
        let long = "x".repeat(400);
        let err = AppError::io("boom").with_detail(long);
        let detail = err.detail.unwrap();
        assert_eq!(detail.chars().count(), 301); // 300 + ellipsis
        assert!(detail.ends_with('…'));

        let dirty = AppError::io("a\u{7}b\nc");
        assert_eq!(dirty.detail.as_deref(), Some("ab\nc"));
    }

    #[test]
    fn wire_shape_is_camel_case() {
        let err = AppError::rate_limit("Edge TTS", Some(1000));
        let json = serde_json::to_value(&err).unwrap();
        assert_eq!(json["code"], "E_RATE_LIMIT");
        assert_eq!(json["retryAfterMs"], 1000);
        assert_eq!(json["action"], "retry");
        assert_eq!(json["retryable"], true);
        assert!(json.get("detail").is_none());
    }
}
