//! Where downloaded packages are kept, and the Settings controls for it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_dialog::DialogExt;
use vagflash_fetch::{Cache, CacheError};

use crate::error::{CommandError, CommandResult};
use crate::settings;

pub const SETTING_KEY: &str = "cache_dir";
// A subfolder, because the app cache dir also holds drive staging trees.
const DEFAULT_SUBDIR: &str = "packages";

/// Serialises cache changes made from Settings and imports.
#[derive(Default)]
pub struct CacheLock(Mutex<()>);

impl CacheLock {
    pub fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn mutex(&self) -> &Mutex<()> {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct CacheInfo {
    pub path: String,
    pub is_default: bool,
    /// Bytes on disk: stored files, partial downloads and leftovers.
    #[specta(type = specta_typescript::Number)]
    pub used: u64,
    #[specta(type = specta_typescript::Number)]
    pub partial: u64,
    pub files: u32,
    /// Free bytes on the cache volume, if the OS reports them.
    #[specta(type = Option<specta_typescript::Number>)]
    pub free: Option<u64>,
}

pub fn init<R: Runtime>(app: &AppHandle<R>) {
    app.manage(CacheLock::default());
    if let Ok((root, _)) = root(app) {
        remove_leftovers(&root);
    }
}

pub fn cache_error(error: &CacheError) -> CommandError {
    let base = CommandError::new(error.code());
    match error {
        CacheError::NoSpace {
            required,
            available,
        } => base.with("required", required).with("available", available),
        _ => base,
    }
}

fn default_root<R: Runtime>(app: &AppHandle<R>) -> CommandResult<PathBuf> {
    app.path()
        .app_cache_dir()
        .map(|dir| dir.join(DEFAULT_SUBDIR))
        .map_err(|e| CommandError::new("cache_unavailable").with("reason", e))
}

/// The cache root and whether it is the default one.
pub fn root<R: Runtime>(app: &AppHandle<R>) -> CommandResult<(PathBuf, bool)> {
    match settings::get::<_, Option<String>>(app, SETTING_KEY) {
        Some(path) => Ok((PathBuf::from(path), false)),
        None => Ok((default_root(app)?, true)),
    }
}

/// A new cache folder must be empty or already hold a cache, so clearing the
/// cache can never delete files the user keeps there.
fn check_folder(path: &Path) -> CommandResult<()> {
    let mut entries = std::fs::read_dir(path)
        .map_err(|e| CommandError::new("cache_folder_unavailable").with("reason", e))?;
    let is_cache = Cache::is_cache(path);
    // Finder and Explorer drop these into any folder they show.
    let ignorable = |name: &str| matches!(name, ".DS_Store" | "desktop.ini" | "Thumbs.db");
    let empty = entries.all(|e| {
        e.map(|e| ignorable(&e.file_name().to_string_lossy()))
            .unwrap_or(false)
    });
    if is_cache || empty {
        Ok(())
    } else {
        Err(CommandError::new("cache_folder_not_empty"))
    }
}

fn info_of(root: &Path, is_default: bool) -> CommandResult<CacheInfo> {
    let (cache, _) = Cache::open(root).map_err(|e| cache_error(&e))?;
    let usage = cache.usage();
    Ok(CacheInfo {
        path: root.to_string_lossy().into_owned(),
        is_default,
        used: usage.total(),
        partial: usage.partial_bytes,
        files: u32::try_from(usage.entries).unwrap_or(u32::MAX),
        free: cache.available_space().ok(),
    })
}

/// Folders the app unpacks into and deletes when done. One that is still
/// here at startup belongs to a run that was killed, and can hold 30 GB.
fn is_leftover(name: &str) -> bool {
    name == "staging"
        || [".tmp", "inspect-", "preview-"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

/// Called once at startup, before anything can unpack.
pub fn remove_leftovers(root: &Path) {
    if !Cache::is_cache(root) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir())
            && is_leftover(&entry.file_name().to_string_lossy())
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| CommandError::new("unknown").with("reason", e))?
}

fn current_info<R: Runtime>(app: &AppHandle<R>) -> CommandResult<CacheInfo> {
    let lock = app.state::<CacheLock>();
    let _guard = lock.0.lock().unwrap_or_else(|e| e.into_inner());
    let (root, is_default) = root(app)?;
    info_of(&root, is_default)
}

#[tauri::command]
#[specta::specta]
pub async fn cache_info<R: Runtime>(app: AppHandle<R>) -> CommandResult<CacheInfo> {
    blocking(move || current_info(&app)).await
}

/// Opens a folder picker; `None` when the user cancels. Files already in the
/// old folder stay there.
#[tauri::command]
#[specta::specta]
pub async fn cache_choose_folder<R: Runtime>(
    app: AppHandle<R>,
    title: String,
) -> CommandResult<Option<CacheInfo>> {
    let (current, _) = root(&app)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app.dialog().file().set_title(title);
    if let Some(parent) = current.parent().filter(|p| p.is_dir()) {
        dialog = dialog.set_directory(parent);
    }
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    dialog.pick_folder(move |picked| {
        let _ = tx.send(picked);
    });
    let Some(picked) = rx.await.ok().flatten() else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|e| CommandError::new("cache_folder_unavailable").with("reason", e))?;
    blocking(move || {
        if path != current {
            check_folder(&path)?;
            settings::set(&app, SETTING_KEY, Some(path.to_string_lossy()))?;
        }
        current_info(&app).map(Some)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn cache_use_default_folder<R: Runtime>(app: AppHandle<R>) -> CommandResult<CacheInfo> {
    blocking(move || {
        settings::set(&app, SETTING_KEY, None::<String>)?;
        current_info(&app)
    })
    .await
}

/// Deletes every downloaded file, including partial downloads.
#[tauri::command]
#[specta::specta]
pub async fn cache_clear<R: Runtime>(app: AppHandle<R>) -> CommandResult<CacheInfo> {
    blocking(move || {
        {
            let lock = app.state::<CacheLock>();
            let _guard = lock.0.lock().unwrap_or_else(|e| e.into_inner());
            let (root, _) = root(&app)?;
            let (mut cache, _) = Cache::open(&root).map_err(|e| cache_error(&e))?;
            cache.clear().map_err(|e| cache_error(&e))?;
        }
        current_info(&app)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_folder_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_folder(dir.path()).is_ok());
        std::fs::write(dir.path().join(".DS_Store"), b"").unwrap();
        assert!(check_folder(dir.path()).is_ok());
    }

    #[test]
    fn existing_cache_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        Cache::open(dir.path()).unwrap();
        assert!(check_folder(dir.path()).is_ok());
    }

    #[test]
    fn a_folder_with_someone_elses_index_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.json"), b"{\"pages\": []}").unwrap();
        std::fs::create_dir(dir.path().join("files")).unwrap();
        assert!(check_folder(dir.path()).is_err());
    }

    #[test]
    fn leftovers_of_a_killed_run_are_removed_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "staging",
            ".tmpAbC123",
            "inspect-1",
            "preview-2",
            "manual",
            "mine",
        ] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        remove_leftovers(dir.path());
        assert!(dir.path().join("staging").exists(), "not a cache yet");
        Cache::open(dir.path()).unwrap();
        remove_leftovers(dir.path());
        for name in ["staging", ".tmpAbC123", "inspect-1", "preview-2"] {
            assert!(!dir.path().join(name).exists(), "{name}");
        }
        for name in ["manual", "mine", "files", "downloads"] {
            assert!(dir.path().join(name).exists(), "{name}");
        }
    }

    #[test]
    fn folder_with_other_files_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"mine").unwrap();
        assert_eq!(
            check_folder(dir.path()).unwrap_err().code,
            "cache_folder_not_empty"
        );
    }

    #[test]
    fn missing_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            check_folder(&dir.path().join("gone")).unwrap_err().code,
            "cache_folder_unavailable"
        );
    }

    #[test]
    fn info_counts_files() {
        let dir = tempfile::tempdir().unwrap();
        let info = info_of(dir.path(), true).unwrap();
        assert_eq!((info.used, info.files, info.partial), (0, 0, 0));
        assert!(info.is_default);
        assert!(info.free.is_some());
    }
}
