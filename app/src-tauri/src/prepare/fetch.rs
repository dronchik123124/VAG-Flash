//! Getting every file of a recipe into the download cache: files already
//! there are reused, the rest are downloaded from `access: auto` sources in
//! the order of their recorded health. Files only a browser can fetch are
//! handed back to the wizard, which runs the browser-assisted import.

use std::path::Path;
use std::sync::Mutex;

use tokio::sync::watch;
use vagflash_catalog::Content;
use vagflash_fetch::{
    Cache, Control, DownloadError, Downloader, FailureLog, Progress, Request, SourceOrder,
    Verification, order_sources,
};

use super::record::{FileRecord, JobRecord};
use crate::cache::cache_error;
use crate::error::{CommandError, CommandResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub package: String,
    pub file: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
    pub order: SourceOrder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetched {
    Done(FileRecord),
    /// No automatic source worked; these sources need the browser.
    NeedsBrowser,
    Failed(CommandError),
}

fn lock(mutex: &Mutex<()>) -> std::sync::MutexGuard<'_, ()> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Splits the recipe's files into ones the cache already holds with the
/// right content and ones still to fetch.
pub fn check_cache(
    record: &JobRecord,
    content: &Content,
    cache: &Cache,
    failures: &FailureLog,
) -> CommandResult<(Vec<FileRecord>, Vec<Missing>)> {
    let mut present = Vec::new();
    let mut missing = Vec::new();
    for (package_id, name) in record.wanted_files() {
        let package = content
            .packages
            .iter()
            .find(|p| p.id == package_id)
            .ok_or_else(|| {
                CommandError::new("prepare_unknown_package").with("package", package_id)
            })?;
        let file = package
            .files
            .iter()
            .find(|f| f.name == name)
            .ok_or_else(|| {
                CommandError::new("prepare_unknown_package").with("package", package_id)
            })?;
        let mut expected = file.sha256.as_ref().map(|s| s.to_ascii_lowercase());
        if package.kind == vagflash_catalog::types::PackageKind::Firmware
            && package.version == vagflash_core::compat::IMPORT_VERSION
            && let Some(digest) = super::stage::firmware_digest(content, &record.firmware_target()?)
        {
            expected = Some(digest.to_ascii_lowercase());
        }
        let cached = cache
            .get(package_id, &record.cache_name(package_id, name))
            .filter(|e| {
                e.verification != Verification::Failed
                    && expected.as_ref().is_none_or(|sha| *sha == e.sha256)
                    && file.size.is_none_or(|size| size == e.size)
                    // A corrupt blob can retain its size. Offer re-import on retry.
                    && (package.kind != vagflash_catalog::types::PackageKind::Firmware
                        || vagflash_verify::package::sha256_file(
                            &cache.path_of(e), &std::sync::atomic::AtomicBool::new(false), &mut |_| {}
                        ).is_ok_and(|hash| hash == e.sha256))
            });
        match cached {
            Some(entry) => present.push(FileRecord {
                package: package_id.to_owned(),
                name: name.to_owned(),
                size: entry.size,
                sha256: entry.sha256.clone(),
                verified: expected.is_some(),
            }),
            None => missing.push(Missing {
                package: package_id.to_owned(),
                file: name.to_owned(),
                size: file.size,
                sha256: expected,
                order: order_sources(package, &content.sources, failures, now_secs()),
            }),
        }
    }
    Ok((present, missing))
}

fn download_error(error: &DownloadError) -> CommandError {
    let base = CommandError::new(error.code());
    match error {
        DownloadError::Status { status, .. } => base.with("status", status),
        DownloadError::RateLimited { seconds, .. } => base.with("seconds", seconds),
        _ => base,
    }
}

/// Tries each automatic source in turn. A source that fails is recorded in
/// `failures` so the next attempt starts with a better one.
pub async fn fetch(
    downloader: &Downloader,
    root: &Path,
    cache_lock: &Mutex<()>,
    item: &Missing,
    failures: &Mutex<FailureLog>,
    control: &Control,
    progress: &watch::Sender<Progress>,
) -> Fetched {
    let mut last = None;
    for candidate in &item.order.fetch {
        let dest = {
            let _guard = lock(cache_lock);
            let result = Cache::open(root).and_then(|(cache, _)| {
                if let Some(size) = item.size {
                    cache.ensure_space(size)?;
                }
                cache.download_path(&item.package, &item.file)
            });
            match result {
                Ok(dest) => dest,
                Err(e) => return Fetched::Failed(cache_error(&e)),
            }
        };
        let request = Request {
            url: candidate.url.clone(),
            dest,
            expected_len: item.size,
            expected_sha256: item.sha256.clone(),
        };
        match downloader.download(&request, control, progress).await {
            Ok(done) => {
                let _guard = lock(cache_lock);
                let stored = Cache::open(root).and_then(|(mut cache, _)| {
                    cache.insert(&item.package, &item.file, &done.path, &done.sha256)?;
                    if item.sha256.is_some() {
                        cache.mark(&item.package, Some(&item.file), Verification::Catalog)?;
                    }
                    Ok(())
                });
                return match stored {
                    Ok(()) => Fetched::Done(FileRecord {
                        package: item.package.clone(),
                        name: item.file.clone(),
                        size: done.len,
                        sha256: done.sha256,
                        verified: item.sha256.is_some(),
                    }),
                    Err(e) => Fetched::Failed(cache_error(&e)),
                };
            }
            Err(DownloadError::Cancelled) => {
                return Fetched::Failed(CommandError::new("download_cancelled"));
            }
            Err(e) => {
                tracing::warn!(source = %candidate.source, code = e.code(), "download failed: {e}");
                failures
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .record(&candidate.source, now_secs());
                last = Some(download_error(&e));
            }
        }
    }
    if !item.order.browser.is_empty() {
        return Fetched::NeedsBrowser;
    }
    Fetched::Failed(last.unwrap_or_else(|| {
        CommandError::new("prepare_no_source")
            .with("package", &item.package)
            .with("file", &item.file)
    }))
}
