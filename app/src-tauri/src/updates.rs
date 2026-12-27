use crate::{CommandError, CommandResult, drives::Exclusive};
use serde::Serialize;
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::{AppHandle, Runtime};
use tauri_plugin_updater::{Update, UpdaterBuilder, UpdaterExt};

#[cfg(test)]
mod tests;

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct UpdateProgress {
    #[specta(type = specta_typescript::Number)]
    done: u64,
    #[specta(type = Option<specta_typescript::Number>)]
    total: Option<u64>,
}

fn failed<T>(_: T) -> CommandError {
    CommandError::new("update_failed")
}

fn configured<R: Runtime>(
    app: &AppHandle<R>,
    key: Option<&str>,
    endpoint: &str,
) -> CommandResult<UpdaterBuilder> {
    let key = key
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .ok_or_else(|| CommandError::new("update_disabled"))?;
    Ok(app
        .updater_builder()
        .pubkey(key)
        .endpoints(vec![endpoint.parse().map_err(failed)?])
        .map_err(failed)?
        .timeout(Duration::from_secs(30)))
}

async fn latest<R: Runtime>(app: &AppHandle<R>) -> CommandResult<Option<Update>> {
    let endpoint = format!(
        "{}/releases/latest/download/latest.json",
        env!("CARGO_PKG_REPOSITORY")
    );
    let updater = configured(app, option_env!("VAGFLASH_UPDATER_PUBLIC_KEY"), &endpoint)?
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
pub async fn install_update<R: Runtime>(
    app: AppHandle<R>,
    version: String,
    on_progress: Channel<UpdateProgress>,
) -> CommandResult<()> {
    let _exclusive = Exclusive::take(&app)?;
    let mut update = latest(&app)
        .await?
        .filter(|u| u.version == version)
        .ok_or_else(|| CommandError::new("update_failed"))?;
    // The limit meant for the check would also cut off the download itself.
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    let mut done = 0u64;
    let mut last = std::time::Instant::now();
    update
        .download_and_install(
            |chunk, total| {
                done += chunk as u64;
                if last.elapsed() >= Duration::from_millis(250) || total == Some(done) {
                    last = std::time::Instant::now();
                    let _ = on_progress.send(UpdateProgress { done, total });
                }
            },
            || {},
        )
        .await
        .map_err(failed)
}
