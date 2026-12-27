//! The optional AI assistant (PLAN §5.9): key handling, photo reading and the
//! conversation that can operate the app. Requests go out only when the user
//! starts one; the key never leaves Rust.

pub mod agent;
pub mod keys;
pub mod tools;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};
use vagflash_ai::photo::{self, Confidence, ImageError};
use vagflash_ai::{AiError, ApiKey, Client, ClientConfig, KeyError, Usage};
use vagflash_catalog::Catalog;

use self::agent::AgentSession;
use self::keys::{KeyStore, KeyStoreError, Keychain};
use crate::catalog::CatalogState;
use crate::error::{CommandError, CommandResult};
use crate::identify::{self, DecodedTrain};
use crate::settings;

const MODEL_KEY: &str = "ai_model";
pub struct AiState {
    client: Client,
    keys: Arc<dyn KeyStore>,
    agents: Mutex<HashMap<String, AgentSession>>,
}

impl AiState {
    pub fn new(client: Client, keys: Arc<dyn KeyStore>) -> Self {
        Self {
            client,
            keys,
            agents: Mutex::new(HashMap::new()),
        }
    }

    fn agents(&self) -> std::sync::MutexGuard<'_, HashMap<String, AgentSession>> {
        self.agents.lock().unwrap_or_else(|e| e.into_inner())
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

fn catalog<R: Runtime>(app: &AppHandle<R>) -> CommandResult<Arc<Catalog>> {
    app.try_state::<CatalogState>()
        .map(|c| c.catalog())
        .ok_or_else(|| CommandError::new("catalog_unavailable"))
}

pub fn ai_error(err: &AiError) -> CommandError {
    // AiError never carries the key; the API's own words say what a plain
    // code hides.
    tracing::warn!(code = err.code(), "assistant request failed: {err}");
    let mut out = CommandError::new(err.code());
    match err {
        AiError::RateLimited {
            retry_after: Some(after),
        } => out = out.with("seconds", after.as_secs()),
        AiError::Server { status } | AiError::Status { status } => out = out.with("status", status),
        AiError::BadRequest { message } => {
            let reason = if message.is_empty() {
                "HTTP 400"
            } else {
                message
            };
            out = out.with("reason", reason);
        }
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
    vagflash_ai::current_model(&model)
        .unwrap_or(vagflash_ai::DEFAULT_MODEL)
        .to_owned()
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

// Off the main thread: macOS may stop here to ask for access to the keychain.
#[tauri::command(async)]
#[specta::specta]
pub fn ai_status<R: Runtime>(app: AppHandle<R>) -> CommandResult<AiStatus> {
    Ok(status(state(&app)?.keys.as_ref(), model(&app)))
}

/// The key goes from the UI to the keychain once; it is never sent back.
#[tauri::command(async)]
#[specta::specta]
pub fn ai_save_key<R: Runtime>(app: AppHandle<R>, key: String) -> CommandResult<AiStatus> {
    let ai = state(&app)?;
    save_key(ai.keys.as_ref(), &key)?;
    Ok(status(ai.keys.as_ref(), model(&app)))
}

#[tauri::command(async)]
#[specta::specta]
pub fn ai_remove_key<R: Runtime>(app: AppHandle<R>) -> CommandResult<AiStatus> {
    let ai = state(&app)?;
    ai.keys.delete().map_err(|e| store_error(&e))?;
    Ok(status(ai.keys.as_ref(), model(&app)))
}

#[tauri::command(async)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, specta::Type)]
pub struct AiUsage {
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub cache_read_tokens: u32,
}

fn usage_of(usage: &Usage) -> AiUsage {
    let n = |v: u64| u32::try_from(v).unwrap_or(u32::MAX);
    AiUsage {
        input_tokens: n(usage.input_tokens + usage.cache_creation_input_tokens),
        output_tokens: n(usage.output_tokens),
        cache_read_tokens: n(usage.cache_read_input_tokens),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum PhotoConfidence {
    High,
    Medium,
    Low,
}

/// One value read from the photo and how our own parser judged it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct PhotoField {
    /// As the model read it.
    pub read: String,
    /// Our canonical form, when our parser accepts it.
    pub value: Option<String>,
    pub error: Option<CommandError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct PhotoResult {
    pub refused: bool,
    pub train: Option<PhotoField>,
    pub train_decoded: Option<DecodedTrain>,
    pub mu_version: Option<PhotoField>,
    pub hardware_part_numbers: Vec<PhotoField>,
    pub software_part_number: Option<String>,
    pub confidence: Option<PhotoConfidence>,
    pub unreadable_reason: Option<String>,
    pub usage: AiUsage,
}

pub fn photo_result(outcome: photo::Outcome, usage: AiUsage) -> PhotoResult {
    let empty = PhotoResult {
        refused: false,
        train: None,
        train_decoded: None,
        mu_version: None,
        hardware_part_numbers: Vec::new(),
        software_part_number: None,
        confidence: None,
        unreadable_reason: None,
        usage,
    };
    let reading = match outcome {
        photo::Outcome::Refused { .. } => {
            return PhotoResult {
                refused: true,
                ..empty
            };
        }
        photo::Outcome::Read(r) => r,
    };
    let (train, train_decoded) = match reading.train {
        Some(read) => match identify::decode(&read) {
            Ok(decoded) => (
                Some(PhotoField {
                    value: Some(decoded.canonical.clone()),
                    read,
                    error: None,
                }),
                Some(decoded),
            ),
            Err(e) => (
                Some(PhotoField {
                    read,
                    value: None,
                    error: Some(e),
                }),
                None,
            ),
        },
        None => (None, None),
    };
    let field = |read: String, check: fn(String) -> CommandResult<String>| {
        let result = check(read.clone());
        PhotoField {
            read,
            value: result.as_ref().ok().cloned(),
            error: result.err(),
        }
    };
    PhotoResult {
        refused: false,
        train,
        train_decoded,
        mu_version: reading
            .mu_version
            .map(|m| field(m, identify::check_mu_version)),
        hardware_part_numbers: reading
            .hardware_part_numbers
            .into_iter()
            .map(|p| field(p, identify::check_hardware_part_number))
            .collect(),
        software_part_number: reading.software_part_number,
        confidence: Some(match reading.confidence {
            Confidence::High => PhotoConfidence::High,
            Confidence::Medium => PhotoConfidence::Medium,
            Confidence::Low => PhotoConfidence::Low,
        }),
        unreadable_reason: reading.unreadable_reason,
        usage,
    }
}

fn image_error(error: &ImageError) -> CommandError {
    CommandError::new(match error {
        ImageError::MediaType => "ai_image_type",
        ImageError::TooLarge => "ai_image_too_large",
        ImageError::Empty => "ai_image_empty",
    })
}

/// `data` is the cropped, downscaled image as base64. Nothing is saved:
/// the UI fills the form and the user confirms.
#[tauri::command]
#[specta::specta]
pub async fn ai_read_photo<R: Runtime>(
    app: AppHandle<R>,
    media_type: String,
    data: String,
) -> CommandResult<PhotoResult> {
    let ai = state(&app)?;
    let key = load_key(ai.keys.as_ref())?;
    let request = photo::request(&model(&app), &media_type, &data).map_err(|e| image_error(&e))?;
    let reply = ai
        .client
        .create(&key, &request)
        .await
        .map_err(|e| ai_error(&e))?;
    let outcome = photo::parse(&reply).map_err(|e| ai_error(&e))?;
    Ok(photo_result(outcome, usage_of(&reply.usage)))
}

#[cfg(test)]
mod tests;
