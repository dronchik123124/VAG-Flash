use serde::{Serialize, de::DeserializeOwned};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

use crate::error::{CommandError, CommandResult};

const STORE_FILE: &str = "settings.json";

/// Reads one setting. A missing or unreadable value falls back to the
/// default so a damaged settings file never keeps the app from starting.
pub fn get<R: Runtime, T: DeserializeOwned + Default>(app: &AppHandle<R>, key: &str) -> T {
    app.store(STORE_FILE)
        .ok()
        .and_then(|store| store.get(key))
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

pub fn set<R: Runtime, T: Serialize>(app: &AppHandle<R>, key: &str, value: T) -> CommandResult<()> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| CommandError::new("settings_unavailable").with("reason", e))?;
    let value = serde_json::to_value(value)
        .map_err(|e| CommandError::new("settings_unavailable").with("reason", e))?;
    store.set(key, value);
    store
        .save()
        .map_err(|e| CommandError::new("settings_save_failed").with("reason", e))
}

const START_HIDDEN_KEY: &str = "start_hidden";

/// Whether the user skipped the introduction, which takes it off the menu.
#[tauri::command]
#[specta::specta]
pub fn get_start_hidden<R: Runtime>(app: AppHandle<R>) -> bool {
    get(&app, START_HIDDEN_KEY)
}

#[tauri::command]
#[specta::specta]
pub fn set_start_hidden<R: Runtime>(app: AppHandle<R>, hidden: bool) -> CommandResult<()> {
    set(&app, START_HIDDEN_KEY, hidden)
}

const JUST_UPDATED_KEY: &str = "just_updated";

/// Leaves a note for the next start that it follows an update.
pub fn set_just_updated<R: Runtime>(app: &AppHandle<R>) -> CommandResult<()> {
    set(app, JUST_UPDATED_KEY, true)
}

/// Reads the note once.
pub fn take_just_updated<R: Runtime>(app: &AppHandle<R>) -> bool {
    let updated = get(app, JUST_UPDATED_KEY);
    if updated {
        let _ = set(app, JUST_UPDATED_KEY, false);
    }
    updated
}

const EXPERT_KEY: &str = "expert_mode";

/// Expert mode shows expert-only packages and procedures (PLAN §3.18). Off
/// by default; the prepare commands read it here rather than trusting the UI.
pub fn expert<R: Runtime>(app: &AppHandle<R>) -> bool {
    get(app, EXPERT_KEY)
}

#[tauri::command]
#[specta::specta]
pub fn get_expert_mode<R: Runtime>(app: AppHandle<R>) -> bool {
    expert(&app)
}

#[tauri::command]
#[specta::specta]
pub fn set_expert_mode<R: Runtime>(app: AppHandle<R>, enabled: bool) -> CommandResult<()> {
    set(&app, EXPERT_KEY, enabled)
}
