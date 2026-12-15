use crate::{CommandError, CommandResult, drives::Exclusive};
use std::time::Duration;
use tauri::{AppHandle, Runtime};
use tauri_plugin_updater::{Update, UpdaterExt};

fn failed<T>(_: T) -> CommandError {
    CommandError::new("update_failed")
}

async fn latest<R: Runtime>(app: &AppHandle<R>) -> CommandResult<Option<Update>> {
    let key = option_env!("VAGFLASH_UPDATER_PUBLIC_KEY")
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .ok_or_else(|| CommandError::new("update_disabled"))?;
    let endpoint = format!(
        "{}/releases/latest/download/latest.json",
        env!("CARGO_PKG_REPOSITORY")
    );
    let updater = app
        .updater_builder()
        .pubkey(key)
        .endpoints(vec![endpoint.parse().map_err(failed)?])
        .map_err(failed)?
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(failed)?;
    updater.check().await.map_err(failed)
}

#[tauri::command]
#[specta::specta]
pub async fn check_update<R: Runtime>(app: AppHandle<R>) -> CommandResult<Option<String>> {
    Ok(latest(&app).await?.map(|u| u.version))
}

#[tauri::command]
#[specta::specta]
pub async fn install_update<R: Runtime>(app: AppHandle<R>, version: String) -> CommandResult<()> {
    let _exclusive = Exclusive::take(&app)?;
    let update = latest(&app)
        .await?
        .filter(|u| u.version == version)
        .ok_or_else(|| CommandError::new("update_failed"))?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(failed)
}
