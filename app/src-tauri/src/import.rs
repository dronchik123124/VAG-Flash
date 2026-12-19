//! Browser-assisted import: opens a catalog source page in the user's browser
//! and moves the downloaded file from the Downloads folder into the cache.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use tokio::sync::mpsc;
use vagflash_catalog::Catalog;
use vagflash_catalog::types::SourceAccess;
use vagflash_fetch::import::{
    Command, Expected, Found, ImportError, ImportEvent, ImportOptions, Rejection, wait_for_download,
};
use vagflash_fetch::{Cache, Verification};

use crate::cache::{self, CacheLock, cache_error};
use crate::catalog::CatalogState;
use crate::error::{CommandError, CommandResult};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

/// The running import, if any. One at a time: two would race for the same
/// files in Downloads.
#[derive(Default)]
pub struct ImportState {
    current: Mutex<Option<mpsc::Sender<Command>>>,
}

pub fn init<R: Runtime>(app: &AppHandle<R>) {
    app.manage(ImportState::default());
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RejectionView {
    WrongSize {
        #[specta(type = specta_typescript::Number)]
        expected: u64,
        #[specta(type = specta_typescript::Number)]
        actual: u64,
    },
    WrongHash,
    Empty,
    Declined,
}

impl From<Rejection> for RejectionView {
    fn from(r: Rejection) -> Self {
        match r {
            Rejection::WrongSize { expected, actual } => Self::WrongSize { expected, actual },
            Rejection::WrongHash => Self::WrongHash,
            Rejection::Empty => Self::Empty,
            Rejection::Declined => Self::Declined,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ImportEventView {
    Fallback,
    Inspecting,
    Waiting,
    Downloading {
        name: String,
        #[specta(type = specta_typescript::Number)]
        size: u64,
    },
    Checking {
        name: String,
        #[specta(type = specta_typescript::Number)]
        done: u64,
        #[specta(type = specta_typescript::Number)]
        total: u64,
    },
    Rejected {
        name: String,
        reason: RejectionView,
    },
    NeedsConfirmation {
        name: String,
        #[specta(type = specta_typescript::Number)]
        size: u64,
        sha256: String,
    },
}

impl From<ImportEvent> for ImportEventView {
    fn from(e: ImportEvent) -> Self {
        match e {
            ImportEvent::Waiting => Self::Waiting,
            ImportEvent::Downloading { name, size } => Self::Downloading { name, size },
            ImportEvent::Checking { name, done, total } => Self::Checking { name, done, total },
            ImportEvent::Rejected { name, reason } => Self::Rejected {
                name,
                reason: reason.into(),
            },
            ImportEvent::NeedsConfirmation { name, size, sha256 } => {
                Self::NeedsConfirmation { name, size, sha256 }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct ImportResult {
    pub package: String,
    pub file: String,
    #[specta(type = specta_typescript::Number)]
    pub size: u64,
    pub sha256: String,
    /// False when the catalog had no hash and the user confirmed the file.
    pub verified: bool,
}

/// What to wait for and which page to open, taken from the catalog only, so
/// the UI cannot make the app open an arbitrary URL.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Plan {
    url: String,
    expected: Expected,
}

fn plan(catalog: &Catalog, package: &str, file: &str, source: &str) -> CommandResult<Plan> {
    transfer_plan(catalog, package, file, source, false)
}
fn transfer_plan(
    catalog: &Catalog,
    package: &str,
    file: &str,
    source: &str,
    for_job: bool,
) -> CommandResult<Plan> {
    let content = &catalog.content;
    let pkg = content
        .packages
        .iter()
        .find(|p| p.id == package)
        .ok_or_else(|| CommandError::new("import_unknown_package").with("package", package))?;
    let entry = pkg
        .files
        .iter()
        .find(|f| f.name == file)
        .ok_or_else(|| CommandError::new("import_unknown_file").with("file", file))?;
    let location = pkg
        .sources
        .iter()
        .find(|s| s.source == source)
        .ok_or_else(|| CommandError::new("import_unknown_source").with("source", source))?;
    let browser = content
        .sources
        .iter()
        .find(|s| s.id == source)
        .is_some_and(|s| {
            s.access == SourceAccess::Browser || (for_job && s.access == SourceAccess::Auto)
        });
    if !browser {
        return Err(CommandError::new("import_not_browser_source").with("source", source));
    }
    Ok(Plan {
        url: location.url.clone(),
        expected: Expected {
            name: entry.name.clone(),
            size: entry.size,
            sha256: entry.sha256.as_ref().map(|s| s.to_ascii_lowercase()),
            pattern: entry.download_name.clone(),
        },
    })
}

fn import_error(e: &ImportError) -> CommandError {
    CommandError::new(e.code())
}

/// Clears the running import when the command ends, however it ends.
struct Running<'a>(&'a ImportState);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        *self.0.current.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn sender<R: Runtime>(app: &AppHandle<R>) -> CommandResult<mpsc::Sender<Command>> {
    app.state::<ImportState>()
        .current
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or_else(|| CommandError::new("import_not_running"))
}

/// Puts the found file into the cache: moved out of Downloads, copied when
/// the user picked it from somewhere else. `lock` is the cache lock; it is
/// not held while the file is copied and hashed, which takes minutes for a
/// firmware archive.
fn store(
    root: &Path,
    package: &str,
    file: &str,
    found: &Found,
    lock: &std::sync::Mutex<()>,
    cancelled: &mut dyn FnMut() -> bool,
) -> CommandResult<ImportResult> {
    let hold = || lock.lock().unwrap_or_else(|e| e.into_inner());
    let src: PathBuf = if found.chosen {
        let tmp = {
            let _guard = hold();
            Cache::open(root)
                .map_err(|e| cache_error(&e))?
                .0
                .download_path(package, file)
                .map_err(|e| cache_error(&e))?
        };
        if let Some(dir) = tmp.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| CommandError::new("cache_io").with("reason", e))?;
        }
        std::fs::copy(&found.path, &tmp)
            .map_err(|e| CommandError::new("cache_io").with("reason", e))?;
        tmp
    } else {
        found.path.clone()
    };
    // The picker or browser can change the file while the user reviews it.
    let stop = std::sync::atomic::AtomicBool::new(false);
    let sha = vagflash_verify::package::sha256_file(&src, &stop, &mut |_| {
        if cancelled() {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });
    let refused = match sha {
        Ok(sha) if sha == found.sha256 => None,
        Ok(_) => Some(CommandError::new("import_changed")),
        Err(e) => Some(CommandError::new(e.code())),
    };
    if let Some(error) = refused {
        if found.chosen {
            let _ = std::fs::remove_file(&src);
        }
        return Err(error);
    }
    let _guard = hold();
    let (mut cache, _) = Cache::open(root).map_err(|e| cache_error(&e))?;
    let entry = cache
        .insert(package, file, &src, &found.sha256)
        .map_err(|e| cache_error(&e))?;
    if found.verified {
        cache
            .mark(package, Some(file), Verification::Catalog)
            .map_err(|e| cache_error(&e))?;
    }
    Ok(ImportResult {
        package: entry.package,
        file: entry.file,
        size: entry.size,
        sha256: entry.sha256,
        verified: found.verified,
    })
}

/// Opens the source page and waits until the file is in the cache, the user
/// cancels, or a picked file passes the checks.
#[tauri::command]
#[specta::specta]
pub async fn browser_import_start<R: Runtime>(
    app: AppHandle<R>,
    package_id: String,
    file_name: String,
    source_id: String,
    job_id: Option<String>,
    choose_only: bool,
    on_event: Channel<ImportEventView>,
) -> CommandResult<ImportResult> {
    let catalog = app.state::<CatalogState>().catalog();
    let source_id = if choose_only && source_id.is_empty() && job_id.is_some() {
        catalog
            .content
            .packages
            .iter()
            .find(|p| p.id == package_id)
            .and_then(|p| p.sources.first())
            .ok_or_else(|| CommandError::new("import_unknown_package"))?
            .source
            .clone()
    } else {
        source_id
    };
    let mut plan = transfer_plan(
        &catalog,
        &package_id,
        &file_name,
        &source_id,
        job_id.is_some(),
    )?;
    let local_db = source_id == "local_mh2p_rsdb";
    let local = choose_only || local_db || source_id == "local_rsdb";
    let firmware = catalog.content.packages.iter().any(|p| {
        p.id == package_id
            && p.kind == vagflash_catalog::types::PackageKind::Firmware
            && p.version == vagflash_core::compat::IMPORT_VERSION
    });
    if job_id.is_none() && (local_db || firmware) {
        return Err(CommandError::new("import_job_required"));
    }
    let mut firmware_job = None;
    let mut cache_name = file_name.clone();
    if let Some(id) = job_id.as_deref() {
        let record = crate::prepare::commands::job(&app, id)?;
        if !record
            .wanted_files()
            .any(|(p, f)| p == package_id && f == file_name)
        {
            return Err(CommandError::new("import_unknown_file").with("file", &file_name));
        }
        cache_name = record.cache_name(&package_id, &file_name);
        crate::prepare::commands::validate_recipe(&app, &record)?;
        if record.stage != crate::prepare::record::PrepareStage::Download {
            return Err(CommandError::new("import_job_required"));
        }
        if firmware {
            let target = record.firmware_target()?;
            plan.expected.pattern = Some(format!("{target}*"));
            if let Some(hash) = crate::prepare::stage::firmware_digest(&catalog.content, &target) {
                plan.expected.sha256 = Some(hash.to_ascii_lowercase());
            }
            firmware_job = Some(record);
        }
    }
    let downloads = if local {
        PathBuf::new()
    } else {
        app.path()
            .download_dir()
            .map_err(|e| CommandError::new("import_no_downloads_folder").with("reason", e))?
    };
    let (root, _) = cache::root(&app)?;
    if let Some(size) = plan.expected.size {
        let (cache, _) = Cache::open(&root).map_err(|e| cache_error(&e))?;
        cache.ensure_space(size).map_err(|e| cache_error(&e))?;
    }

    let state = app.state::<ImportState>();
    let (tx, mut rx) = mpsc::channel(8);
    {
        let mut current = state.current.lock().unwrap_or_else(|e| e.into_inner());
        if current.as_ref().is_some_and(|s| !s.is_closed()) {
            return Err(CommandError::new("import_busy"));
        }
        *current = Some(tx);
    }
    let _running = Running(&state);

    let mut checkpoint = None;
    let mut opts = ImportOptions::new(downloads, plan.expected);
    if local {
        if !browser_import_choose_file(app.clone(), file_name.clone()).await? {
            return Err(CommandError::new("cancelled"));
        }
    } else {
        // No catalog version or URL here: a catalog sync while the app was
        // closed must still find the transfer. The expected file is part of
        // the key through the options.
        let identity = format!("{job_id:?}:{package_id}:{cache_name}:{source_id}");
        let location = root.join("downloads");
        let (options, watch, resumed) = tokio::task::spawn_blocking(move || {
            let (watch, resumed) =
                vagflash_fetch::import::Checkpoint::open(&location, &identity, &mut opts)?;
            Ok::<_, std::io::Error>((opts, watch, resumed))
        })
        .await
        .map_err(|e| CommandError::new("import_io").with("reason", e))?
        .map_err(|e| CommandError::new("import_no_downloads_folder").with("reason", e))?;
        opts = options;
        if !resumed {
            let open = async {
                if let Some(record) = &firmware_job
                    && matches!(source_id.as_str(), "mibsolution" | "mibvault")
                {
                    let target = record.firmware_target()?;
                    let vault = self::plan(&catalog, &package_id, &file_name, "mibvault")?;
                    let primary = (source_id == "mibsolution").then_some(plan.url.as_str());
                    let (url, fallback) = firmware_page(primary, &vault.url, &target).await?;
                    plan.url = url;
                    if fallback {
                        let _ = on_event.send(ImportEventView::Fallback);
                    }
                }
                if let Ok(cmd) = rx.try_recv() {
                    if cmd == Command::Cancel {
                        return Err(CommandError::new("cancelled"));
                    }
                    sender(&app)?
                        .try_send(cmd)
                        .map_err(|_| CommandError::new("import_not_running"))?;
                    return Ok(());
                }
                app.opener()
                    .open_url(&plan.url, None::<&str>)
                    .map_err(|e| CommandError::new("import_open_failed").with("reason", e))
            }
            .await;
            if let Err(error) = open {
                watch.finish();
                return Err(error);
            }
        }
        checkpoint = Some(watch);
    }

    let mut last_progress: Option<Instant> = None;
    let mut progress = |event: ImportEvent| {
        if let ImportEvent::Checking { done, total, .. } = &event {
            let now = Instant::now();
            let due = last_progress.is_none_or(|t| now.duration_since(t) >= PROGRESS_INTERVAL);
            if !due && done != total {
                return;
            }
            last_progress = Some(now);
        }
        let _ = on_event.send(event.into());
    };

    let found = if local {
        vagflash_fetch::import::wait_for_selection(&opts, &mut rx, &mut progress).await
    } else {
        wait_for_download(&opts, &mut rx, &mut progress).await
    };
    if let Some(watch) = checkpoint {
        watch.finish();
    }
    let found = found.map_err(|e| import_error(&e))?;

    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if local_db {
            vagflash_content::station::inspect_ukrainian_base(
                &found.path,
                vagflash_content::station::LogoSize::Mh2p,
            )
            .map_err(|_| CommandError::new("station_invalid_base"))?;
        }
        if !firmware && !local_db {
            let pkg = catalog
                .content
                .packages
                .iter()
                .find(|p| p.id == package_id)
                .ok_or_else(|| CommandError::new("import_unknown_package"))?;
            let _ = on_event.send(ImportEventView::Inspecting);
            crate::prepare::fetch::inspect_archive(&found.path, &file_name, &pkg.expect)?;
            crate::prepare::fetch::preflight(
                &root,
                &found.path,
                &file_name,
                &found.sha256,
                &pkg.identity,
                |_| matches!(rx.try_recv(), Ok(Command::Cancel)),
            )?;
        }
        let mut inspection = None;
        if let Some(record) = firmware_job {
            let _ = on_event.send(ImportEventView::Inspecting);
            if found
                .path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(vagflash_fetch::import::is_temporary)
            {
                return Err(CommandError::new("firmware_incomplete"));
            }
            crate::prepare::commands::validate_recipe(&handle, &record)?;
            let bytes = crate::prepare::stage::inspect_firmware(
                &found.path,
                &found.sha256,
                &record,
                &catalog.content,
                &root,
                &std::sync::atomic::AtomicBool::new(false),
            )?;
            inspection = Some((record.id.clone(), bytes));
            let current = crate::prepare::commands::job(&handle, &record.id)?;
            if current.stage != crate::prepare::record::PrepareStage::Download
                || current.plan != record.plan
            {
                return Err(CommandError::new("firmware_job_changed"));
            }
            crate::prepare::commands::validate_recipe(&handle, &current)?;
            let active = handle.state::<CatalogState>().catalog();
            if crate::prepare::stage::firmware_digest(&active.content, &current.firmware_target()?)
                .is_some_and(|s| !s.eq_ignore_ascii_case(&found.sha256))
            {
                return Err(CommandError::new("firmware_conflict"));
            }
        }
        if let Some(id) = job_id {
            let current = crate::prepare::commands::job(&handle, &id)?;
            if current.stage != crate::prepare::record::PrepareStage::Download
                || current.outcome.is_some()
                || !current
                    .wanted_files()
                    .any(|(p, f)| p == package_id && f == file_name)
                || current.cache_name(&package_id, &file_name) != cache_name
                || handle.state::<CatalogState>().catalog().version != catalog.version
            {
                return Err(CommandError::new("prepare_stage_not_ready"));
            }
            crate::prepare::commands::validate_recipe(&handle, &current)?;
        }
        let lock = handle.state::<CacheLock>();
        let mut result = store(
            &root,
            &package_id,
            &cache_name,
            &found,
            lock.mutex(),
            &mut || matches!(rx.try_recv(), Ok(Command::Cancel)),
        )?;
        if let Some((id, bytes)) = inspection {
            let _guard = lock.lock();
            crate::prepare::commands::save_inspection(&handle, &id, result.sha256.clone(), bytes)?;
        }
        result.file = file_name;
        Ok(result)
    })
    .await
    .map_err(|e| CommandError::new("unknown").with("reason", e))?
}

/// Opens a file picker in the Downloads folder and hands the file to the
/// running import. `false` when the user closed the picker.
#[tauri::command]
#[specta::specta]
pub async fn browser_import_choose_file<R: Runtime>(
    app: AppHandle<R>,
    title: String,
) -> CommandResult<bool> {
    let tx = sender(&app)?;
    let (pick_tx, pick_rx) = tokio::sync::oneshot::channel();
    let mut dialog = app.dialog().file().set_title(title);
    if let Ok(dir) = app.path().download_dir() {
        dialog = dialog.set_directory(dir);
    }
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    dialog.pick_file(move |picked| {
        let _ = pick_tx.send(picked);
    });
    let Some(picked) = pick_rx.await.ok().flatten() else {
        return Ok(false);
    };
    let path = picked
        .into_path()
        .map_err(|e| CommandError::new("import_io").with("reason", e))?;
    tx.send(Command::ChooseFile(path))
        .await
        .map_err(|_| CommandError::new("import_not_running"))?;
    Ok(true)
}

/// Answers the question about a file the catalog has no hash for.
#[tauri::command]
#[specta::specta]
pub async fn browser_import_confirm<R: Runtime>(
    app: AppHandle<R>,
    accept: bool,
) -> CommandResult<()> {
    sender(&app)?
        .send(Command::Confirm(accept))
        .await
        .map_err(|_| CommandError::new("import_not_running"))
}

#[tauri::command]
#[specta::specta]
pub async fn browser_import_cancel<R: Runtime>(app: AppHandle<R>) -> CommandResult<()> {
    if let Ok(tx) = sender(&app) {
        let _ = tx.send(Command::Cancel).await;
    }
    Ok(())
}

async fn firmware_page(
    primary: Option<&str>,
    vault: &str,
    target: &str,
) -> CommandResult<(String, bool)> {
    if let Some(url) = primary
        && page_available(url).await
    {
        return Ok((url.to_owned(), false));
    }
    let url = vault_page(vault, &target.to_ascii_uppercase())?;
    if !page_available(&url).await {
        return Err(CommandError::new("firmware_sources_unavailable"));
    }
    Ok((url, primary.is_some()))
}

fn vault_page(base: &str, train: &str) -> CommandResult<String> {
    let mut url = tauri::Url::parse(base).map_err(|_| CommandError::new("catalog_invalid"))?;
    url.path_segments_mut()
        .map_err(|_| CommandError::new("catalog_invalid"))?
        .pop_if_empty()
        .push(train);
    Ok(url.into())
}

fn accepts_browser_login(status: u16) -> bool {
    (200..300).contains(&status) || matches!(status, 401 | 403 | 405 | 429)
}

async fn page_available(url: &str) -> bool {
    let Ok(client) = vagflash_fetch::client() else {
        return false;
    };
    match client
        .head(url)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
    {
        Ok(response) => accepts_browser_login(response.status().as_u16()),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vagflash_catalog::{CatalogVersion, Content};

    #[tokio::test]
    async fn primary_probe_preserves_login_and_falls_back_on_an_outage() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for (status, available) in [
            (401, true),
            (403, true),
            (405, true),
            (429, true),
            (404, false),
            (503, false),
            (530, false),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let serve = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buffer = [0; 2048];
                let n = stream.read(&mut buffer).await.unwrap();
                let request = String::from_utf8_lossy(&buffer[..n]).to_ascii_lowercase();
                assert!(request.starts_with("head / "));
                assert!(!request.contains("authorization:"));
                stream.write_all(format!("HTTP/1.1 {status} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
            });
            assert_eq!(page_available(&url).await, available);
            serve.await.unwrap();
        }
    }

    #[tokio::test]
    async fn source_choice_stops_at_login_or_probes_the_exact_backup() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for statuses in [&[401][..], &[530, 200], &[503, 404]] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let serve = tokio::spawn(async move {
                for (i, status) in statuses.iter().enumerate() {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    let mut buffer = [0; 2048];
                    let n = stream.read(&mut buffer).await.unwrap();
                    let request = String::from_utf8_lossy(&buffer[..n]);
                    assert!(request.starts_with(if i == 0 {
                        "HEAD /primary "
                    } else {
                        "HEAD /firmware/MHI2_ER_AU57X_K3663 "
                    }));
                    stream.write_all(format!("HTTP/1.1 {status} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
                }
            });
            let primary = format!("{base}/primary");
            let result = firmware_page(
                Some(&primary),
                &format!("{base}/firmware"),
                "MHI2_ER_AU57x_K3663",
            )
            .await;
            match statuses {
                [401] => assert_eq!(result.unwrap(), (primary, false)),
                [530, 200] => assert_eq!(
                    result.unwrap(),
                    (format!("{base}/firmware/MHI2_ER_AU57X_K3663"), true)
                ),
                _ => assert_eq!(result.unwrap_err().code, "firmware_sources_unavailable"),
            }
            serve.await.unwrap();
        }
    }

    #[test]
    fn primary_login_is_not_an_outage_and_vault_uses_the_job_train() {
        assert!(accepts_browser_login(200));
        assert!(accepts_browser_login(401));
        assert!(!accepts_browser_login(530));
        assert!(!accepts_browser_login(503));
        assert_eq!(
            vault_page("https://mibvault.com/firmware/", "MHI2Q_ER_AUG22_P5092").unwrap(),
            "https://mibvault.com/firmware/MHI2Q_ER_AUG22_P5092"
        );
    }

    fn catalog() -> Catalog {
        let source = |id: &str, access: &str| {
            serde_json::json!({
                "id": id, "name": id, "url": format!("https://{id}.example"),
                "kind": "archive", "access": access, "status": "up",
                "checked": "2026-12-05", "robots_allowed": true,
            })
        };
        let sources = serde_json::from_value(serde_json::json!([
            source("vault", "browser"),
            source("mirror", "auto")
        ]))
        .unwrap();
        let packages = serde_json::from_value(serde_json::json!([{
                "id": "pkg",
                "kind": "maps",
                "name": { "en": "Maps", "uk": "Карти" },
                "version": "1",
                "files": [{ "name": "maps.7z", "size": 10, "sha256": "AB".repeat(32) }],
                "sources": [
                    { "source": "vault", "url": "https://vault.example/maps" },
                    { "source": "mirror", "url": "https://mirror.example/maps.7z" },
                    { "source": "gone", "url": "https://gone.example/maps.7z" }
                ],
                "compatible": { "trains": ["MHI2_ER_*"] },
                "medium": { "role": "maps", "filesystem": "fat32", "mode": "format" },
                "citations": [{ "url": "https://example.org" }],
                "checked": "2026-12-05",
        }]))
        .unwrap();
        let content = Content {
            sources,
            packages,
            ..Content::default()
        };
        Catalog::new(CatalogVersion::parse("2026-12-05.1").unwrap(), content)
    }

    #[test]
    fn plan_comes_from_the_catalog() {
        let plan = plan(&catalog(), "pkg", "maps.7z", "vault").unwrap();
        assert_eq!(plan.url, "https://vault.example/maps");
        assert_eq!(plan.expected.size, Some(10));
        assert_eq!(plan.expected.sha256, Some("ab".repeat(32)));
    }

    #[test]
    fn only_browser_sources_are_opened() {
        let c = catalog();
        let code = |r: CommandResult<Plan>| r.unwrap_err().code;
        assert_eq!(
            code(plan(&c, "pkg", "maps.7z", "mirror")),
            "import_not_browser_source"
        );
        assert_eq!(
            code(plan(&c, "pkg", "maps.7z", "gone")),
            "import_not_browser_source"
        );
        assert_eq!(
            code(plan(&c, "pkg", "maps.7z", "other")),
            "import_unknown_source"
        );
        assert_eq!(
            code(plan(&c, "pkg", "x.zip", "vault")),
            "import_unknown_file"
        );
        assert_eq!(
            code(plan(&c, "nope", "maps.7z", "vault")),
            "import_unknown_package"
        );
    }

    fn sha(bytes: &[u8]) -> String {
        use sha2::Digest;
        sha2::Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn found(path: PathBuf, chosen: bool) -> Found {
        let bytes = std::fs::read(&path).unwrap();
        Found {
            size: bytes.len() as u64,
            sha256: sha(&bytes),
            path,
            verified: true,
            chosen,
        }
    }

    fn put(root: &Path, package: &str, file: &str, found: &Found) -> CommandResult<ImportResult> {
        store(
            root,
            package,
            file,
            found,
            &std::sync::Mutex::new(()),
            &mut || false,
        )
    }

    #[test]
    fn cancelling_the_final_check_leaves_no_copy_and_no_entry() {
        let root = tempfile::tempdir().unwrap();
        let picked = root.path().join("picked.zip");
        std::fs::write(&picked, b"picked").unwrap();
        let lock = std::sync::Mutex::new(());
        let error = store(
            root.path(),
            "pkg",
            "file.zip",
            &found(picked.clone(), true),
            &lock,
            &mut || {
                // The lock is free while the file is hashed.
                assert!(lock.try_lock().is_ok());
                true
            },
        )
        .unwrap_err();
        assert_eq!(error.code, "cancelled");
        assert!(picked.exists());
        let (cache, _) = Cache::open(root.path()).unwrap();
        assert!(cache.get("pkg", "file.zip").is_none());
        assert!(!cache.download_path("pkg", "file.zip").unwrap().exists());
    }

    #[test]
    fn a_same_size_replacement_during_confirmation_never_enters_the_cache() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("picked.zip");
        for chosen in [false, true] {
            std::fs::write(&path, b"original").unwrap();
            let candidate = found(path.clone(), chosen);
            std::fs::write(&path, b"switched").unwrap();
            assert_eq!(
                put(root.path(), "pkg", "file.zip", &candidate)
                    .unwrap_err()
                    .code,
                "import_changed"
            );
            assert!(path.exists());
            assert!(
                Cache::open(root.path())
                    .unwrap()
                    .0
                    .get("pkg", "file.zip")
                    .is_none()
            );
        }
    }

    #[test]
    fn downloads_are_moved_and_picked_files_copied() {
        let root = tempfile::tempdir().unwrap();
        let downloads = tempfile::tempdir().unwrap();
        let downloaded = downloads.path().join("maps.7z");
        std::fs::write(&downloaded, b"downloaded").unwrap();
        let result = put(
            root.path(),
            "pkg",
            "maps.7z",
            &found(downloaded.clone(), false),
        )
        .unwrap();
        assert!(!downloaded.exists());
        assert!(result.verified);
        let (cache, _) = Cache::open(root.path()).unwrap();
        assert_eq!(
            cache.get("pkg", "maps.7z").unwrap().verification,
            Verification::Catalog
        );
        drop(cache);

        let picked = downloads.path().join("mine.7z");
        std::fs::write(&picked, b"picked by hand").unwrap();
        let result = put(root.path(), "pkg", "other.7z", &found(picked.clone(), true)).unwrap();
        assert!(picked.exists());
        assert_eq!(result.file, "other.7z");
        let (cache, _) = Cache::open(root.path()).unwrap();
        let entry = cache.get("pkg", "other.7z").unwrap();
        assert_eq!(
            std::fs::read(cache.path_of(entry)).unwrap(),
            b"picked by hand"
        );
        assert_eq!(cache.entries().len(), 2);
    }
}
