//! The Anthropic API key lives in the OS keychain only: macOS Keychain or
//! Windows Credential Manager. It is read for each request and never sent
//! to the UI.

use std::sync::Mutex;

use vagflash_ai::ApiKey;

pub const SERVICE: &str = "VAG Flash";
pub const ACCOUNT: &str = "anthropic-api-key";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyStoreError {
    #[error("no credential store on this system: {0}")]
    Unavailable(String),
    #[error("credential store error: {0}")]
    Failed(String),
}

pub trait KeyStore: Send + Sync {
    fn get(&self) -> Result<Option<ApiKey>, KeyStoreError>;
    fn set(&self, key: &ApiKey) -> Result<(), KeyStoreError>;
    /// Removing a key that is not there is not an error.
    fn delete(&self) -> Result<(), KeyStoreError>;
}

pub struct Keychain;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod native {
    use std::sync::LazyLock;

    use super::{ACCOUNT, KeyStoreError, SERVICE};

    static STORE: LazyLock<Result<(), String>> = LazyLock::new(|| {
        #[cfg(target_os = "macos")]
        let store = apple_native_keyring_store::keychain::Store::new();
        #[cfg(target_os = "windows")]
        let store = windows_native_keyring_store::Store::new();
        store
            .map(|s| keyring_core::set_default_store(s))
            .map_err(|e| e.to_string())
    });

    pub fn entry() -> Result<keyring_core::Entry, KeyStoreError> {
        if let Err(e) = &*STORE {
            return Err(KeyStoreError::Unavailable(e.clone()));
        }
        keyring_core::Entry::new(SERVICE, ACCOUNT).map_err(|e| KeyStoreError::Failed(e.to_string()))
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl KeyStore for Keychain {
    fn get(&self) -> Result<Option<ApiKey>, KeyStoreError> {
        match native::entry()?.get_password() {
            Ok(secret) => Ok(ApiKey::new(&secret).ok()),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(KeyStoreError::Failed(e.to_string())),
        }
    }

    fn set(&self, key: &ApiKey) -> Result<(), KeyStoreError> {
        native::entry()?
            .set_password(key.expose())
            .map_err(|e| KeyStoreError::Failed(e.to_string()))
    }

    fn delete(&self) -> Result<(), KeyStoreError> {
        match native::entry()?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(e) => Err(KeyStoreError::Failed(e.to_string())),
        }
    }
}

/// Linux is not supported (TASKS §2); this keeps the crate compiling there.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl KeyStore for Keychain {
    fn get(&self) -> Result<Option<ApiKey>, KeyStoreError> {
        Err(KeyStoreError::Unavailable("unsupported platform".into()))
    }

    fn set(&self, _: &ApiKey) -> Result<(), KeyStoreError> {
        Err(KeyStoreError::Unavailable("unsupported platform".into()))
    }

    fn delete(&self) -> Result<(), KeyStoreError> {
        Err(KeyStoreError::Unavailable("unsupported platform".into()))
    }
}

/// For tests: never touches the real keychain.
#[derive(Default)]
pub struct MemoryStore(Mutex<Option<ApiKey>>);

impl KeyStore for MemoryStore {
    fn get(&self) -> Result<Option<ApiKey>, KeyStoreError> {
        Ok(self.0.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    fn set(&self, key: &ApiKey) -> Result<(), KeyStoreError> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(key.clone());
        Ok(())
    }

    fn delete(&self) -> Result<(), KeyStoreError> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }
}
