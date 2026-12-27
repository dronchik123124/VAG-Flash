use crate::{CommandError, CommandResult, drives::Exclusive};
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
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

/// Ends in a restart into the new version, so it returns only when it fails.
#[tauri::command]
#[specta::specta]
pub async fn install_update<R: Runtime>(
    app: AppHandle<R>,
    version: String,
    on_progress: Channel<UpdateProgress>,
) -> CommandResult<()> {
    // Held until the process ends: nothing may start writing a drive meanwhile.
    let _exclusive = Exclusive::take(&app)?;
    let mut update = latest(&app)
        .await?
        .filter(|u| u.version == version)
        .ok_or_else(|| CommandError::new("update_failed"))?;
    // The limit meant for the check would also cut off the download itself.
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    let done = AtomicU64::new(0);
    let mut last = std::time::Instant::now();
    update
        .download_and_install(
            |chunk, total| {
                let done = done.fetch_add(chunk as u64, Ordering::Relaxed) + chunk as u64;
                if last.elapsed() >= Duration::from_millis(250) || total == Some(done) {
                    last = std::time::Instant::now();
                    let _ = on_progress.send(UpdateProgress { done, total });
                }
            },
            || {
                // The size is not always known, but the UI has to see the end:
                // the system may ask for a password next.
                let done = done.load(Ordering::Relaxed);
                let _ = on_progress.send(UpdateProgress {
                    done,
                    total: Some(done),
                });
            },
        )
        .await
        .map_err(failed)?;
    // Without the note the new window only opens behind the others.
    let _ = crate::settings::set_just_updated(&app);
    // Windows never gets here: its installer closes the app and starts the new one.
    app.restart()
}
