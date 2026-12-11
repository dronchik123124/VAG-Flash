//! The optional AI assistant (PLAN §5.9). Requests go out only when the user
//! starts one; the key never leaves Rust.

pub mod keys;

use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};
use vagflash_ai::{AiError, ApiKey, Client, ClientConfig, KeyError};

use self::keys::{KeyStore, KeyStoreError, Keychain};
use crate::error::{CommandError, CommandResult};
use crate::settings;

const MODEL_KEY: &str = "ai_model";

pub struct AiState {
    client: Client,
    keys: Arc<dyn KeyStore>,
}

impl AiState {
    pub fn new(client: Client, keys: Arc<dyn KeyStore>) -> Self {
        Self { client, keys }
    }
}

pub fn init<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let client = Client::new(ClientConfig::default()).map_err(std::io::Error::other)?;
    app.manage(AiState::new(client, Arc::new(Keychain)));
    Ok(())
}

fn state<R: Runtime>(app: &AppHandle<R>) -> CommandResult<tauri::State<'_, AiState>> {
    app.try_state::<AiState>()
        .ok_or_else(|| CommandError::new("ai_unavailable"))
}

pub fn ai_error(err: &AiError) -> CommandError {
    let mut out = CommandError::new(err.code());
    match err {
        AiError::RateLimited {
            retry_after: Some(after),
        } => out = out.with("seconds", after.as_secs()),
        AiError::Server { status } | AiError::Status { status } => out = out.with("status", status),
        _ => {}
    }
    out
}

fn store_error(err: &KeyStoreError) -> CommandError {
    match err {
        KeyStoreError::Unavailable(r) => {
            CommandError::new("ai_keychain_unavailable").with("reason", r)
        }
        KeyStoreError::Failed(r) => CommandError::new("ai_keychain_failed").with("reason", r),
    }
}

fn model<R: Runtime>(app: &AppHandle<R>) -> String {
    let model: String = settings::get(app, MODEL_KEY);
    if vagflash_ai::is_known_model(&model) {
        model
    } else {
        vagflash_ai::DEFAULT_MODEL.to_owned()
    }
}

fn load_key(keys: &dyn KeyStore) -> CommandResult<ApiKey> {
    keys.get()
        .map_err(|e| store_error(&e))?
        .ok_or_else(|| CommandError::new("ai_no_key"))
}

/// What Settings shows. There is deliberately no field for the key itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct AiStatus {
    pub has_key: bool,
    /// False when the keychain could not be read.
    pub keychain_available: bool,
    pub model: String,
    pub models: Vec<String>,
}

pub fn status(keys: &dyn KeyStore, model: String) -> AiStatus {
    let (has_key, keychain_available) = match keys.get() {
        Ok(key) => (key.is_some(), true),
        Err(_) => (false, false),
    };
    AiStatus {
        has_key,
        keychain_available,
        model,
        models: vagflash_ai::MODELS
            .iter()
            .map(|m| (*m).to_owned())
            .collect(),
    }
}

pub fn save_key(keys: &dyn KeyStore, key: &str) -> CommandResult<()> {
    let key = ApiKey::new(key).map_err(|e| {
        CommandError::new(match e {
            KeyError::Empty => "ai_key_empty",
            KeyError::Malformed | KeyError::TooLong => "ai_key_malformed",
        })
    })?;
    keys.set(&key).map_err(|e| store_error(&e))
}

#[tauri::command]
#[specta::specta]
pub fn ai_status<R: Runtime>(app: AppHandle<R>) -> CommandResult<AiStatus> {
    Ok(status(state(&app)?.keys.as_ref(), model(&app)))
}

/// The key goes from the UI to the keychain once; it is never sent back.
#[tauri::command]
#[specta::specta]
pub fn ai_save_key<R: Runtime>(app: AppHandle<R>, key: String) -> CommandResult<AiStatus> {
    let ai = state(&app)?;
    save_key(ai.keys.as_ref(), &key)?;
    Ok(status(ai.keys.as_ref(), model(&app)))
}

#[tauri::command]
#[specta::specta]
pub fn ai_remove_key<R: Runtime>(app: AppHandle<R>) -> CommandResult<AiStatus> {
    let ai = state(&app)?;
    ai.keys.delete().map_err(|e| store_error(&e))?;
    Ok(status(ai.keys.as_ref(), model(&app)))
}

#[tauri::command]
#[specta::specta]
pub fn ai_set_model<R: Runtime>(app: AppHandle<R>, model: String) -> CommandResult<AiStatus> {
    if !vagflash_ai::is_known_model(&model) {
        return Err(CommandError::new("ai_unknown_model").with("model", model));
    }
    settings::set(&app, MODEL_KEY, &model)?;
    Ok(status(state(&app)?.keys.as_ref(), model))
}

/// Asks the Models API whether the key works and can use the chosen model.
/// No tokens are spent.
#[tauri::command]
#[specta::specta]
pub async fn ai_test_key<R: Runtime>(app: AppHandle<R>) -> CommandResult<()> {
    let ai = state(&app)?;
    let key = load_key(ai.keys.as_ref())?;
    ai.client
        .check_model(&key, &model(&app))
        .await
        .map_err(|e| ai_error(&e))
}

#[cfg(test)]
mod tests;
