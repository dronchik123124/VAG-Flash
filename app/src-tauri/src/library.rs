//! The Library page: packages in the download cache, checking them again,
//! showing and deleting them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_opener::OpenerExt;
use vagflash_catalog::Catalog;
use vagflash_catalog::types::{PackageKind, Text};
use vagflash_fetch::{Cache, Entry, Verification};
use vagflash_verify::package::{self, Outcome, PackageError, PackageFile, Stage};

use crate::cache::{self, CacheLock, cache_error};
use crate::catalog::CatalogState;
use crate::error::{CommandError, CommandResult};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// Inside the cache root, so unpacking lands on the volume the user chose
/// for big files.
const SCRATCH_DIR: &str = "verify";
/// Enough to point at the problem without flooding the page.
const MAX_LISTED_FAILURES: usize = 10;

/// The running check, if any: one at a time, since each may unpack gigabytes.
#[derive(Default)]
pub struct VerifyState {
    current: Mutex<Option<(String, Arc<AtomicBool>)>>,
}

impl VerifyState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(String, Arc<AtomicBool>)>> {
        self.current.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn is_checking(&self, package: &str) -> bool {
        self.lock().as_ref().is_some_and(|(id, _)| id == package)
    }
}

pub fn init<R: Runtime>(app: &AppHandle<R>) {
    app.manage(VerifyState::default());
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum VerificationView {
    Unverified,
    Catalog,
    Metainfo,
    Failed,
}

impl From<Verification> for VerificationView {
    fn from(v: Verification) -> Self {
        match v {
            Verification::Unverified => Self::Unverified,
            Verification::Catalog => Self::Catalog,
            Verification::Metainfo => Self::Metainfo,
            Verification::Failed => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct LibraryFile {
    pub name: String,
    #[specta(type = specta_typescript::Number)]
    pub size: u64,
    pub verification: VerificationView,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct LibraryPackage {
    pub id: String,
    /// `None` for packages a catalog update has since removed.
    pub name: Option<Text>,
    pub kind: Option<PackageKind>,
    pub version: Option<String>,
    #[specta(type = specta_typescript::Number)]
    pub size: u64,
    pub files: Vec<LibraryFile>,
    /// Catalog files of this package that are not in the cache.
    pub missing: Vec<String>,
    /// The weakest state of its files.
    pub verification: VerificationView,
    /// Unix seconds of the oldest check behind `verification`.
    #[specta(type = Option<specta_typescript::Number>)]
    pub verified_at: Option<u64>,
    #[specta(type = specta_typescript::Number)]
    pub added: u64,
    #[specta(type = specta_typescript::Number)]
    pub last_used: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct LibraryInfo {
    pub packages: Vec<LibraryPackage>,
    pub path: String,
    /// Everything in the cache folder, partial downloads included.
    #[specta(type = specta_typescript::Number)]
    pub used: u64,
    #[specta(type = Option<specta_typescript::Number>)]
    pub free: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum VerifyStage {
    Hashing,
    Extracting,
    Checking,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct VerifyProgress {
    pub stage: VerifyStage,
    #[specta(type = specta_typescript::Number)]
    pub done: u64,
    #[specta(type = specta_typescript::Number)]
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OutcomeView {
    Catalog,
    Metainfo {
        release: Option<String>,
    },
    Unverified,
    Damaged {
        file: String,
    },
    CatalogMismatch {
        file: String,
    },
    MetainfoMismatch {
        /// The first few failing payload paths.
        files: Vec<String>,
        count: u32,
    },
}

impl From<&Outcome> for OutcomeView {
    fn from(o: &Outcome) -> Self {
        match o {
            Outcome::Catalog => Self::Catalog,
            Outcome::Metainfo { release } => Self::Metainfo {
                release: release.clone(),
            },
            Outcome::Unverified => Self::Unverified,
            Outcome::Damaged { file } => Self::Damaged { file: file.clone() },
            Outcome::CatalogMismatch { file } => Self::CatalogMismatch { file: file.clone() },
            Outcome::MetainfoMismatch { failures } => Self::MetainfoMismatch {
                files: failures
                    .iter()
                    .take(MAX_LISTED_FAILURES)
                    .map(|f| f.path.clone())
                    .collect(),
                count: u32::try_from(failures.len()).unwrap_or(u32::MAX),
            },
        }
    }
}

fn verification_of(outcome: &Outcome) -> Verification {
    match outcome {
        Outcome::Catalog => Verification::Catalog,
        Outcome::Metainfo { .. } => Verification::Metainfo,
        Outcome::Unverified => Verification::Unverified,
        Outcome::Damaged { .. }
        | Outcome::CatalogMismatch { .. }
        | Outcome::MetainfoMismatch { .. } => Verification::Failed,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
pub struct VerifyResult {
    pub outcome: OutcomeView,
    pub library: LibraryInfo,
}

/// A package is only as trusted as its weakest file.
fn rollup(states: impl IntoIterator<Item = Verification>) -> Verification {
    let rank = |v: Verification| match v {
        Verification::Failed => 0,
        Verification::Unverified => 1,
        Verification::Metainfo => 2,
        Verification::Catalog => 3,
    };
    states
        .into_iter()
        .min_by_key(|v| rank(*v))
        .unwrap_or_default()
}

/// One row per cached package, joined with what the catalog says about it.
fn packages(entries: &[Entry], catalog: &Catalog) -> Vec<LibraryPackage> {
    let mut grouped: BTreeMap<&str, Vec<&Entry>> = BTreeMap::new();
    for entry in entries {
        grouped.entry(&entry.package).or_default().push(entry);
    }
    grouped
        .into_iter()
        .map(|(id, mut files)| {
            files.sort_by(|a, b| a.file.cmp(&b.file));
            let pkg = catalog.content.packages.iter().find(|p| p.id == id);
            let missing = pkg
                .map(|p| {
                    p.files
                        .iter()
                        .filter(|f| !files.iter().any(|e| e.file == f.name))
                        .map(|f| f.name.clone())
                        .collect()
                })
                .unwrap_or_default();
            let verification = rollup(files.iter().map(|e| e.verification));
            let verified_at = files.iter().map(|e| e.verified_at).min().flatten();
            LibraryPackage {
                id: id.to_owned(),
                name: pkg.map(|p| p.name.clone()),
                kind: pkg.map(|p| p.kind),
                version: pkg.map(|p| p.version.clone()),
                size: files.iter().map(|e| e.size).sum(),
                missing,
                verification: verification.into(),
                verified_at,
                added: files.iter().map(|e| e.added).min().unwrap_or(0),
                last_used: files.iter().map(|e| e.last_used).max().unwrap_or(0),
                files: files
                    .iter()
                    .map(|e| LibraryFile {
                        name: e.file.clone(),
                        size: e.size,
                        verification: e.verification.into(),
                    })
                    .collect(),
            }
        })
        .collect()
}

fn info_of(cache: &Cache, catalog: &Catalog) -> LibraryInfo {
    LibraryInfo {
        packages: packages(cache.entries(), catalog),
        path: cache.root().to_string_lossy().into_owned(),
        used: cache.usage().total(),
        free: cache.available_space().ok(),
    }
}

/// The package's files as `verify_package` wants them.
fn files_to_check(cache: &Cache, catalog: &Catalog, package: &str) -> Vec<PackageFile> {
    let pkg = catalog.content.packages.iter().find(|p| p.id == package);
    cache
        .entries()
        .iter()
        .filter(|e| e.package == package)
        .map(|e| PackageFile {
            name: e.file.clone(),
            path: cache.path_of(e),
            stored_sha256: e.sha256.clone(),
            catalog_sha256: pkg
                .and_then(|p| p.files.iter().find(|f| f.name == e.file))
                .and_then(|f| f.sha256.as_ref())
                .map(|s| s.to_ascii_lowercase()),
        })
        .collect()
}

fn package_error(e: &PackageError) -> CommandError {
    let base = CommandError::new(e.code());
    match e {
        PackageError::Archive(vagflash_verify::ArchiveError::NoSpace {
            required,
            available,
        }) => base.with("required", required).with("available", available),
        _ => base,
    }
}

/// Runs the check outside the cache lock, which imports also need, and
/// records the result only if the package did not change meanwhile.
fn check_package(
    root: &Path,
    catalog: &Catalog,
    lock: &CacheLock,
    package: &str,
    progress: &mut dyn FnMut(package::Progress),
    cancel: &AtomicBool,
) -> CommandResult<VerifyResult> {
    let files = {
        let _guard = lock.lock();
        let (cache, _) = Cache::open(root).map_err(|e| cache_error(&e))?;
        files_to_check(&cache, catalog, package)
    };
    if files.is_empty() {
        return Err(CommandError::new("library_unknown_package").with("package", package));
    }
    let scratch = root.join(SCRATCH_DIR);
    let outcome = package::verify_package(&files, &scratch, progress, cancel)
        .map_err(|e| package_error(&e))?;

    let _guard = lock.lock();
    let (mut cache, _) = Cache::open(root).map_err(|e| cache_error(&e))?;
    if files_to_check(&cache, catalog, package) != files {
        return Err(CommandError::new("library_package_changed"));
    }
    cache
        .mark(package, None, verification_of(&outcome))
        .map_err(|e| cache_error(&e))?;
    Ok(VerifyResult {
        outcome: (&outcome).into(),
        library: info_of(&cache, catalog),
    })
}

fn stage_view(stage: Stage) -> VerifyStage {
    match stage {
        Stage::Hashing => VerifyStage::Hashing,
        Stage::Extracting => VerifyStage::Extracting,
        Stage::Checking => VerifyStage::Checking,
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| CommandError::new("unknown").with("reason", e))?
}

fn with_cache<R: Runtime, T>(
    app: &AppHandle<R>,
    f: impl FnOnce(&mut Cache, &Catalog) -> CommandResult<T>,
) -> CommandResult<T> {
    let lock = app.state::<CacheLock>();
    let _guard = lock.lock();
    let (root, _) = cache::root(app)?;
    let (mut cache, _) = Cache::open(&root).map_err(|e| cache_error(&e))?;
    let catalog = app.state::<CatalogState>().catalog();
    f(&mut cache, &catalog)
}

#[tauri::command]
#[specta::specta]
pub async fn library_list<R: Runtime>(app: AppHandle<R>) -> CommandResult<LibraryInfo> {
    blocking(move || with_cache(&app, |cache, catalog| Ok(info_of(cache, catalog)))).await
}

/// Clears the running check when the command ends, however it ends.
struct Running<'a>(&'a VerifyState);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        *self.0.lock() = None;
    }
}

/// Checks a package again: every file against the hash it was stored under
/// and the catalog, then the package's own `metainfo2.txt` if it has one.
#[tauri::command]
#[specta::specta]
pub async fn library_verify<R: Runtime>(
    app: AppHandle<R>,
    package_id: String,
    on_progress: Channel<VerifyProgress>,
) -> CommandResult<VerifyResult> {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<VerifyState>();
        let mut current = state.lock();
        if current.is_some() {
            return Err(CommandError::new("library_busy"));
        }
        *current = Some((package_id.clone(), cancel.clone()));
    }
    blocking(move || {
        let state = app.state::<VerifyState>();
        let _running = Running(&state);
        let (root, _) = cache::root(&app)?;
        let catalog = app.state::<CatalogState>().catalog();
        let lock = app.state::<CacheLock>();
        let mut last: Option<(Stage, Instant)> = None;
        let mut progress = |p: package::Progress| {
            let now = Instant::now();
            let due = last.is_none_or(|(stage, at)| {
                stage != p.stage || now.duration_since(at) >= PROGRESS_INTERVAL
            });
            if due || p.done == p.total {
                last = Some((p.stage, now));
                let _ = on_progress.send(VerifyProgress {
                    stage: stage_view(p.stage),
                    done: p.done,
                    total: p.total,
                });
            }
        };
        check_package(&root, &catalog, &lock, &package_id, &mut progress, &cancel)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn library_verify_cancel<R: Runtime>(app: AppHandle<R>) -> CommandResult<()> {
    if let Some((_, cancel)) = app.state::<VerifyState>().lock().as_ref() {
        cancel.store(true, Ordering::Relaxed);
    }
    Ok(())
}

/// Opens the system file manager with the package's first file selected.
#[tauri::command]
#[specta::specta]
pub async fn library_reveal<R: Runtime>(
    app: AppHandle<R>,
    package_id: String,
) -> CommandResult<()> {
    let handle = app.clone();
    let path: PathBuf = blocking(move || {
        with_cache(&handle, |cache, _| {
            cache
                .entries()
                .iter()
                .filter(|e| e.package == package_id)
                .min_by(|a, b| a.file.cmp(&b.file))
                .map(|e| cache.path_of(e))
                .ok_or_else(|| {
                    CommandError::new("library_unknown_package").with("package", &package_id)
                })
        })
    })
    .await?;
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|e| CommandError::new("library_reveal_failed").with("reason", e))
}

#[tauri::command]
#[specta::specta]
pub async fn library_delete<R: Runtime>(
    app: AppHandle<R>,
    package_id: String,
) -> CommandResult<LibraryInfo> {
    if app.state::<VerifyState>().is_checking(&package_id) {
        return Err(CommandError::new("library_busy"));
    }
    blocking(move || {
        with_cache(&app, |cache, catalog| {
            cache
                .remove_package(&package_id)
                .map_err(|e| cache_error(&e))?;
            Ok(info_of(cache, catalog))
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;
    use vagflash_catalog::{CatalogVersion, Content};

    fn sha(bytes: &[u8]) -> String {
        sha2::Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn catalog(files: serde_json::Value) -> Catalog {
        let packages = serde_json::from_value(serde_json::json!([{
            "id": "maps_eu",
            "kind": "maps",
            "name": { "en": "Maps Europe", "uk": "Карти Європи" },
            "version": "2026.1",
            "files": files,
            "sources": [],
            "compatible": { "trains": ["MHI2_ER_*"] },
            "medium": { "role": "maps", "filesystem": "fat32", "mode": "format" },
            "citations": [{ "url": "https://example.org" }],
            "checked": "2026-12-05",
        }]))
        .unwrap();
        let content = Content {
            packages,
            ..Content::default()
        };
        Catalog::new(CatalogVersion::parse("2026-12-05.1").unwrap(), content)
    }

    fn entry(package: &str, file: &str, size: u64, verification: Verification) -> Entry {
        Entry {
            package: package.into(),
            file: file.into(),
            sha256: "a".repeat(64),
            size,
            added: 100,
            last_used: 200 + size,
            verification,
            verified_at: Some(300 + size),
        }
    }

    #[test]
    fn weakest_file_decides() {
        use Verification::*;
        assert_eq!(rollup([Catalog, Catalog]), Catalog);
        assert_eq!(rollup([Catalog, Metainfo]), Metainfo);
        assert_eq!(rollup([Metainfo, Unverified]), Unverified);
        assert_eq!(rollup([Catalog, Failed, Unverified]), Failed);
        assert_eq!(rollup([]), Unverified);
    }

    #[test]
    fn rows_join_the_catalog() {
        let catalog = catalog(serde_json::json!([
            { "name": "maps.7z.001" },
            { "name": "maps.7z.002" },
            { "name": "maps.7z.003" }
        ]));
        let entries = [
            entry("maps_eu", "maps.7z.002", 20, Verification::Catalog),
            entry("maps_eu", "maps.7z.001", 10, Verification::Metainfo),
            entry("retired", "old.zip", 5, Verification::Unverified),
        ];
        let rows = packages(&entries, &catalog);
        assert_eq!(rows.len(), 2);
        let maps = &rows[0];
        assert_eq!(maps.id, "maps_eu");
        assert_eq!(maps.name.as_ref().unwrap().en, "Maps Europe");
        assert_eq!(maps.kind, Some(PackageKind::Maps));
        assert_eq!(maps.version.as_deref(), Some("2026.1"));
        assert_eq!(maps.size, 30);
        assert_eq!(
            maps.files
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>(),
            ["maps.7z.001", "maps.7z.002"]
        );
        assert_eq!(maps.missing, ["maps.7z.003"]);
        assert_eq!(maps.verification, VerificationView::Metainfo);
        assert_eq!(maps.verified_at, Some(310));
        assert_eq!((maps.added, maps.last_used), (100, 220));

        let retired = &rows[1];
        assert_eq!(retired.id, "retired");
        assert!(retired.name.is_none() && retired.kind.is_none());
        assert!(retired.missing.is_empty());
    }

    #[test]
    fn never_checked_file_has_no_check_time() {
        let mut fresh = entry("maps_eu", "a", 1, Verification::Unverified);
        fresh.verified_at = None;
        let rows = packages(
            &[fresh, entry("maps_eu", "b", 2, Verification::Catalog)],
            &catalog(serde_json::json!([])),
        );
        assert_eq!(rows[0].verified_at, None);
    }

    fn cache_with(root: &Path, file: &str, data: &[u8]) -> Entry {
        let scratch = tempfile::tempdir().unwrap();
        let src = scratch.path().join(file);
        std::fs::write(&src, data).unwrap();
        let (mut cache, _) = Cache::open(root).unwrap();
        cache.insert("maps_eu", file, &src, &sha(data)).unwrap()
    }

    #[test]
    fn check_records_the_catalog_result() {
        let root = tempfile::tempdir().unwrap();
        let data = b"map data";
        cache_with(root.path(), "maps.bin", data);
        let catalog = catalog(serde_json::json!([
            { "name": "maps.bin", "sha256": sha(data).to_uppercase() }
        ]));
        let lock = CacheLock::default();
        let result = check_package(
            root.path(),
            &catalog,
            &lock,
            "maps_eu",
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result.outcome, OutcomeView::Catalog);
        assert_eq!(
            result.library.packages[0].verification,
            VerificationView::Catalog
        );
        let (cache, _) = Cache::open(root.path()).unwrap();
        let stored = cache.get("maps_eu", "maps.bin").unwrap();
        assert_eq!(stored.verification, Verification::Catalog);
        assert!(stored.verified_at.is_some());
        assert!(!root.path().join(SCRATCH_DIR).exists());
    }

    #[test]
    fn damaged_file_is_marked_failed() {
        let root = tempfile::tempdir().unwrap();
        let entry = cache_with(root.path(), "maps.bin", b"map data");
        let (cache, _) = Cache::open(root.path()).unwrap();
        std::fs::write(cache.path_of(&entry), b"map dat!").unwrap();
        let result = check_package(
            root.path(),
            &catalog(serde_json::json!([{ "name": "maps.bin" }])),
            &CacheLock::default(),
            "maps_eu",
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(
            result.outcome,
            OutcomeView::Damaged {
                file: "maps.bin".into()
            }
        );
        assert_eq!(
            result.library.packages[0].verification,
            VerificationView::Failed
        );
    }

    #[test]
    fn unknown_package_and_cancel_record_nothing() {
        let root = tempfile::tempdir().unwrap();
        cache_with(root.path(), "maps.bin", b"map data");
        let catalog = catalog(serde_json::json!([]));
        let lock = CacheLock::default();
        let err = check_package(
            root.path(),
            &catalog,
            &lock,
            "nope",
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap_err();
        assert_eq!(err.code, "library_unknown_package");

        let err = check_package(
            root.path(),
            &catalog,
            &lock,
            "maps_eu",
            &mut |_| {},
            &AtomicBool::new(true),
        )
        .unwrap_err();
        assert_eq!(err.code, "cancelled");
        let (cache, _) = Cache::open(root.path()).unwrap();
        assert_eq!(cache.get("maps_eu", "maps.bin").unwrap().verified_at, None);
    }

    #[test]
    fn mismatch_lists_a_few_paths() {
        let failures = (0..15)
            .map(|i| vagflash_verify::FileCheck {
                path: format!("f{i}"),
                section: String::new(),
                status: vagflash_verify::FileStatus::Missing,
            })
            .collect();
        let view = OutcomeView::from(&Outcome::MetainfoMismatch { failures });
        let OutcomeView::MetainfoMismatch { files, count } = view else {
            panic!("{view:?}");
        };
        assert_eq!(files.len(), MAX_LISTED_FAILURES);
        assert_eq!(count, 15);
    }
}
