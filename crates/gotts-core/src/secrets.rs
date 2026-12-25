//! API keys in the OS keychain (`docs/04-data-and-storage.md` §4).
//!
//! Rules this module enforces:
//! - Only the documented account names may be written — GoTTS never creates arbitrary
//!   keychain entries.
//! - Reads never fail: a missing entry and an unavailable keychain both read as "no key".
//! - Writes and deletes surface [`AppError::keychain`], whose message is what the Providers
//!   card shows.
//! - Key values are [`Secret`] and are never logged, printed or serialized.

use std::sync::Arc;

use crate::error::AppError;
use crate::providers::Secret;

/// Keychain service name.
pub const SERVICE: &str = "com.activebook.gotts";

/// The only accounts GoTTS may touch, in provider-id form.
pub const ACCOUNTS: [&str; 7] = [
    "gemini",
    "openrouter",
    "openai_compat",
    "deepgram",
    "elevenlabs",
    "cartesia",
    "fish",
];

/// Why a keychain operation failed. Carries a platform message only — never a key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SecretError(pub String);

/// Storage behind [`SecretStore`]: the OS keychain in production, memory in tests.
pub trait SecretBackend: Send + Sync {
    /// `Ok(None)` when the account has no entry.
    fn get(&self, account: &str) -> Result<Option<String>, SecretError>;
    fn set(&self, account: &str, secret: &str) -> Result<(), SecretError>;
    /// Deleting an account that does not exist succeeds.
    fn delete(&self, account: &str) -> Result<(), SecretError>;
    /// Whether the store can be used at all (keychain unlocked, platform supported).
    fn is_available(&self) -> bool;
}

/// The platform credential store: macOS Keychain, Windows Credential Manager, Secret
/// Service on Linux.
pub struct KeyringBackend;

impl SecretBackend for KeyringBackend {
    fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
        let entry = keyring::Entry::new(SERVICE, account).map_err(secret_error)?;
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(secret_error(err)),
        }
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), SecretError> {
        keyring::Entry::new(SERVICE, account)
            .map_err(secret_error)?
            .set_password(secret)
            .map_err(secret_error)
    }

    fn delete(&self, account: &str) -> Result<(), SecretError> {
        match keyring::Entry::new(SERVICE, account)
            .map_err(secret_error)?
            .delete_credential()
        {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(secret_error(err)),
        }
    }

    fn is_available(&self) -> bool {
        keyring::Entry::store_status().is_ok()
    }
}

/// `Display` only: `Debug` on some variants would carry the stored bytes.
fn secret_error(err: keyring::Error) -> SecretError {
    SecretError(err.to_string())
}

/// Outcome of reading one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretRead {
    /// No entry, or an entry that is blank.
    Missing,
    Present(Secret),
    /// The keychain refused (locked, denied, no platform store) — nothing was read.
    Unavailable(String),
}

/// API keys, one keychain entry per provider.
#[derive(Clone)]
pub struct SecretStore {
    backend: Arc<dyn SecretBackend>,
}

impl SecretStore {
    /// The OS keychain.
    pub fn keyring() -> Self {
        Self::with_backend(Arc::new(KeyringBackend))
    }

    pub fn with_backend(backend: Arc<dyn SecretBackend>) -> Self {
        Self { backend }
    }

    /// Read one account. Never fails — see [`SecretRead`].
    pub fn read(&self, provider: &str) -> SecretRead {
        match self.backend.get(provider) {
            Ok(Some(value)) if !value.trim().is_empty() => SecretRead::Present(Secret::new(value)),
            Ok(_) => SecretRead::Missing,
            Err(err) => {
                tracing::warn!(provider, error = %err, "keychain read failed");
                SecretRead::Unavailable(err.0)
            }
        }
    }

    /// The key, or `None` when it is missing **or** the keychain is unavailable.
    pub fn get(&self, provider: &str) -> Option<Secret> {
        match self.read(provider) {
            SecretRead::Present(secret) => Some(secret),
            SecretRead::Missing | SecretRead::Unavailable(_) => None,
        }
    }

    pub fn has(&self, provider: &str) -> bool {
        matches!(self.read(provider), SecretRead::Present(_))
    }

    /// Store (or replace) a key. Sync and blocking — call it from `spawn_blocking`.
    pub fn set(&self, provider: &str, key: &str) -> Result<(), AppError> {
        let account = validate_account(provider)?;
        let key = key.trim();
        if key.is_empty() {
            return Err(AppError::unsupported("An API key can't be empty."));
        }
        self.backend.set(account, key).map_err(AppError::keychain)
    }

    /// Remove a key. Removing a key that is not there succeeds. Sync and blocking.
    pub fn delete(&self, provider: &str) -> Result<(), AppError> {
        let account = validate_account(provider)?;
        self.backend.delete(account).map_err(AppError::keychain)
    }

    /// Whether the keychain can be used at all.
    pub fn is_available(&self) -> bool {
        self.backend.is_available()
    }
}

impl std::fmt::Debug for SecretStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretStore")
            .field("available", &self.backend.is_available())
            .finish()
    }
}

fn validate_account(provider: &str) -> Result<&str, AppError> {
    if ACCOUNTS.contains(&provider) {
        Ok(provider)
    } else {
        Err(AppError::unsupported(format!(
            "GoTTS doesn't keep a key for \"{provider}\"."
        )))
    }
}

#[cfg(test)]
use std::sync::Mutex;

#[cfg(test)]
pub(crate) struct MemoryBackend {
    entries: Mutex<std::collections::BTreeMap<String, String>>,
    /// When `Some`, every operation fails with this message.
    failure: Option<String>,
}

#[cfg(test)]
impl MemoryBackend {
    pub(crate) fn new() -> Self {
        Self {
            entries: Mutex::new(std::collections::BTreeMap::new()),
            failure: None,
        }
    }

    pub(crate) fn failing(message: &str) -> Self {
        Self {
            entries: Mutex::new(std::collections::BTreeMap::new()),
            failure: Some(message.to_string()),
        }
    }
}

#[cfg(test)]
impl SecretBackend for MemoryBackend {
    fn get(&self, account: &str) -> Result<Option<String>, SecretError> {
        if let Some(message) = &self.failure {
            return Err(SecretError(message.clone()));
        }
        Ok(self.entries.lock().unwrap().get(account).cloned())
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), SecretError> {
        if let Some(message) = &self.failure {
            return Err(SecretError(message.clone()));
        }
        self.entries
            .lock()
            .unwrap()
            .insert(account.to_string(), secret.to_string());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), SecretError> {
        if let Some(message) = &self.failure {
            return Err(SecretError(message.clone()));
        }
        self.entries.lock().unwrap().remove(account);
        Ok(())
    }

    fn is_available(&self) -> bool {
        self.failure.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> SecretStore {
        SecretStore::with_backend(Arc::new(MemoryBackend::new()))
    }

    #[test]
    fn set_get_has_delete_roundtrip() {
        let store = store();
        assert_eq!(store.read("gemini"), SecretRead::Missing);
        assert!(!store.has("gemini"));
        assert!(store.get("gemini").is_none());

        store.set("gemini", "  sk-test-123  ").unwrap();
        assert!(store.has("gemini"));
        assert_eq!(store.get("gemini").unwrap().expose(), "sk-test-123");

        store.set("gemini", "sk-replaced").unwrap();
        assert_eq!(store.get("gemini").unwrap().expose(), "sk-replaced");

        store.delete("gemini").unwrap();
        assert!(!store.has("gemini"));
        store.delete("gemini").expect("deleting twice is fine");
    }

    #[test]
    fn every_documented_account_is_writable() {
        let store = store();
        for account in ACCOUNTS {
            store.set(account, "key").unwrap();
            assert!(store.has(account), "{account} should be storable");
        }
    }

    #[test]
    fn unknown_accounts_and_blank_keys_are_rejected() {
        let store = store();
        let err = store.set("edge", "key").unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Unsupported);
        assert!(err.message.contains("edge"));

        let err = store.set("gemini", "   ").unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Unsupported);

        assert_eq!(
            store.delete("nope").unwrap_err().code,
            crate::error::ErrorCode::Unsupported
        );
    }

    #[test]
    fn an_unavailable_keychain_reads_as_no_key() {
        let store = SecretStore::with_backend(Arc::new(MemoryBackend::failing("keychain locked")));
        assert!(!store.is_available());
        assert!(matches!(store.read("gemini"), SecretRead::Unavailable(_)));
        assert!(!store.has("gemini"));
        assert!(store.get("gemini").is_none());

        let err = store.set("gemini", "key").unwrap_err();
        assert_eq!(err.code, crate::error::ErrorCode::Io);
        assert_eq!(err.message, "Keychain unavailable — key not saved.");
        assert_eq!(err.detail.as_deref(), Some("keychain locked"));
        assert!(err.action.is_some(), "the card offers a next step");
    }

    #[test]
    fn a_blank_stored_value_is_not_a_key() {
        let backend = MemoryBackend::new();
        backend.set("gemini", "   ").unwrap();
        let store = SecretStore::with_backend(Arc::new(backend));
        assert_eq!(store.read("gemini"), SecretRead::Missing);
    }

    #[test]
    fn nothing_prints_a_key() {
        let store = store();
        store.set("gemini", "sk-live-secret").unwrap();
        let secret = store.get("gemini").unwrap();
        assert_eq!(format!("{secret:?}"), "Secret(<redacted>)");
        assert!(!format!("{store:?}").contains("sk-live-secret"));
    }
}
