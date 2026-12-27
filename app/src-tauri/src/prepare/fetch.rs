//! Getting every file of a recipe into the download cache: files already
//! there are reused, the rest are downloaded from `access: auto` sources in
//! the order of their recorded health. Files only a browser can fetch are
//! handed back to the wizard, which runs the browser-assisted import.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::watch;
use vagflash_catalog::Content;
use vagflash_catalog::types::ContentMark;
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
    pub expect: Vec<String>,
    pub identity: Vec<ContentMark>,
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
    cancel: &AtomicBool,
) -> CommandResult<(Vec<FileRecord>, Vec<Missing>)> {
    let mut present = Vec::new();
    let mut missing = Vec::new();
    // A hash cut short by Cancel must not read as a bad file that needs
    // downloading again.
    let stopped = || cancel.load(Ordering::Relaxed);
    for (package_id, name) in record.wanted_files() {
        if stopped() {
            return Err(CommandError::new("download_cancelled"));
        }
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
        let mut cached = cache
            .get(package_id, &record.cache_name(package_id, name))
            .filter(|e| {
                if e.verification == Verification::Failed
                    || expected.as_ref().is_some_and(|sha| *sha != e.sha256)
                    || file.size.is_some_and(|size| size != e.size)
                {
                    return false;
                }
                let path = cache.path_of(e);
                let hash = vagflash_verify::package::sha256_file(&path, cancel, &mut |_| {});
                hash.is_ok_and(|hash| hash == e.sha256)
                    && (package.kind == vagflash_catalog::types::PackageKind::Firmware
                        || inspect_archive(&path, name, &package.expect).is_ok())
            });
        if stopped() {
            return Err(CommandError::new("download_cancelled"));
        }
        if let Some(entry) = cached {
            let path = cache.path_of(entry);
            let checked = if package.kind == vagflash_catalog::types::PackageKind::Firmware {
                if record
                    .firmware_inspection
                    .as_ref()
                    .is_some_and(|(digest, _)| *digest == entry.sha256)
                {
                    Ok(())
                } else {
                    super::stage::inspect_firmware(
                        &path,
                        &entry.sha256,
                        record,
                        content,
                        cache.root(),
                        cancel,
                    )
                    .map(|_| ())
                }
            } else {
                preflight(
                    cache.root(),
                    &path,
                    name,
                    &entry.sha256,
                    &package.identity,
                    |_| stopped(),
                )
            };
            if stopped() {
                return Err(CommandError::new("download_cancelled"));
            }
            if let Err(error) = checked {
                if computer_side(&error.code) {
                    return Err(error);
                }
                cached = None;
            }
        }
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
                expect: package.expect.clone(),
                identity: package.identity.clone(),
                order: order_sources(package, &content.sources, failures, now_secs()),
            }),
        }
    }
    Ok((present, missing))
}

pub(crate) fn inspect_archive(path: &Path, name: &str, expected: &[String]) -> CommandResult<()> {
    use vagflash_verify::archive::{self, ArchiveSource};
    let Some(src) = ArchiveSource::from_files(&[(name, path)]) else {
        return Ok(());
    };
    if src.kind != archive::ArchiveKind::Tar
        && archive::ArchiveKind::sniff_zip_or_7z(path).ok() != Some(src.kind)
    {
        return Err(CommandError::new("archive_corrupt"));
    }
    let members = archive::list(&src).map_err(|e| CommandError::new(e.code()))?;
    if !members.iter().any(|m| !m.is_dir && m.size > 0)
        || expected.iter().any(|item| {
            !members.iter().any(|m| {
                let member = m
                    .path
                    .to_string_lossy()
                    .replace('\\', "/")
                    .to_ascii_lowercase();
                let part = item.to_ascii_lowercase();
                member == part
                    || member.starts_with(&format!("{part}/"))
                    || member.ends_with(&format!("/{part}"))
                    || member.contains(&format!("/{part}/"))
            })
        })
    {
        return Err(CommandError::new("archive_corrupt"));
    }
    Ok(())
}

/// Read every compressed stream before offering media. A digest receipt
/// avoids repeating a large trial extraction after rehashing the same file.
/// Staging still performs its own extraction and layout checks.
pub(crate) fn preflight(
    root: &Path,
    path: &Path,
    name: &str,
    digest: &str,
    identity: &[ContentMark],
    mut cancelled: impl FnMut(vagflash_verify::archive::Progress) -> bool,
) -> CommandResult<()> {
    use vagflash_verify::archive::{self, ArchiveSource};
    let Some(src) = ArchiveSource::from_files(&[(name, path)]) else {
        return Ok(());
    };
    let receipt = root
        .join("downloads")
        .join(format!("extracted-v1-{:?}-{digest}", src.kind));
    // The receipt only proves the archive unpacks; identity text is read
    // from the unpacked files each time.
    if receipt.is_file() && identity.is_empty() {
        return Ok(());
    }
    let dir = tempfile::tempdir_in(root).map_err(|_| CommandError::new("archive_io"))?;
    let stop = AtomicBool::new(false);
    archive::extract(
        &src,
        dir.path(),
        &mut |p| {
            if cancelled(p) {
                stop.store(true, Ordering::Relaxed);
            }
        },
        &stop,
    )
    .map_err(|e| CommandError::new(e.code()))?;
    if stop.load(Ordering::Relaxed) {
        return Err(CommandError::new("cancelled"));
    }
    super::stage::check_identity(dir.path(), identity)?;
    if let Some(parent) = receipt.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(receipt, []);
    Ok(())
}

/// Failures of this computer, not of the file being checked.
fn computer_side(code: &str) -> bool {
    matches!(code, "archive_no_space" | "archive_io" | "cancelled")
}

/// Firmware is stored per job, because each job checks it against its own
/// car. A second job for the same release starts from the copy the first one
/// downloaded.
pub fn reuse_firmware(cache: &mut Cache, record: &JobRecord, others: &[JobRecord]) {
    let Ok(target) = record.firmware_target() else {
        return;
    };
    for (package, file) in record.wanted_files() {
        let name = record.cache_name(package, file);
        if name == file || cache.get(package, &name).is_some() {
            continue;
        }
        for other in others.iter().filter(|o| o.id != record.id) {
            let theirs = other.cache_name(package, file);
            if theirs != file
                && other.firmware_target().is_ok_and(|t| t == target)
                && cache.get(package, &theirs).is_some()
                && cache.link(package, &theirs, &name).unwrap_or(false)
            {
                break;
            }
        }
    }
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
    for (index, candidate) in item.order.fetch.iter().enumerate() {
        let dest = {
            let _guard = lock(cache_lock);
            let result = Cache::open(root).and_then(|(cache, _)| {
                let dest = cache.download_path(&item.package, &item.file)?;
                if let Some(size) = item.size {
                    cache.ensure_space(size.saturating_sub(cache.downloaded(&dest)))?;
                }
                Ok(dest)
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
        match downloader
            .download_from(&request, control, progress, index)
            .await
        {
            Ok(done) => {
                let (path, name, expect, identity) = (
                    done.path.clone(),
                    item.file.clone(),
                    item.expect.clone(),
                    item.identity.clone(),
                );
                let (base, hash, ctl, tx) = (
                    root.to_owned(),
                    done.sha256.clone(),
                    control.clone(),
                    progress.clone(),
                );
                if let Err(error) = tokio::task::spawn_blocking(move || {
                    inspect_archive(&path, &name, &expect)?;
                    let mut last = std::time::Instant::now();
                    preflight(&base, &path, &name, &hash, &identity, |p| {
                        if p.done == 0 || p.done == p.total || last.elapsed().as_millis() >= 250 {
                            last = std::time::Instant::now();
                            tx.send_replace(Progress {
                                source_index: index,
                                phase: vagflash_fetch::Phase::Verifying,
                                done: p.done,
                                total: Some(p.total),
                            });
                        }
                        ctl.cancelled()
                    })
                })
                .await
                .unwrap_or_else(|_| Err(CommandError::new("archive_corrupt")))
                {
                    // The file itself is whole; only the trial unpacking
                    // could not finish. Keep it, so freeing some space does
                    // not cost another 20 GB download.
                    if control.cancelled() || computer_side(&error.code) {
                        let _guard = lock(cache_lock);
                        let _ = Cache::open(root).and_then(|(mut cache, _)| {
                            cache.insert(&item.package, &item.file, &done.path, &done.sha256)
                        });
                        return Fetched::Failed(error);
                    }
                    let _ = tokio::fs::remove_file(&done.path).await;
                    last = Some(error);
                    continue;
                }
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
    if last.is_none() && !item.order.browser.is_empty() {
        return Fetched::NeedsBrowser;
    }
    Fetched::Failed(last.unwrap_or_else(|| {
        CommandError::new("prepare_no_source")
            .with("package", &item.package)
            .with("file", &item.file)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_login_pages_and_unrelated_archives() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("browser (1).zip");
        std::fs::write(&path, b"<html>Login</html>").unwrap();
        for name in ["x.zip", "x.7z"] {
            assert!(inspect_archive(&path, name, &[]).is_err());
        }
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        z.start_file(
            "wrapper/Data/file",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        z.write_all(b"example").unwrap();
        z.finish().unwrap();
        inspect_archive(&path, "x.zip", &["Data".into()]).unwrap();
        assert!(inspect_archive(&path, "x.zip", &["Meta".into()]).is_err());
        preflight(dir.path(), &path, "x.zip", "digest", &[], |_| false).unwrap();
        assert!(
            dir.path()
                .join("downloads/extracted-v1-Zip-digest")
                .is_file(),
            "the receipt must be written"
        );
        // The receipt is reused: no extraction runs, so nothing can cancel it.
        preflight(dir.path(), &path, "x.zip", "digest", &[], |_| true).unwrap();
        let mark = |contains: &str| ContentMark {
            path: "Data/file".into(),
            contains: contains.into(),
        };
        preflight(
            dir.path(),
            &path,
            "x.zip",
            "digest",
            &[mark("example")],
            |_| false,
        )
        .unwrap();
        assert_eq!(
            preflight(
                dir.path(),
                &path,
                "x.zip",
                "digest",
                &[mark("V3.6.0")],
                |_| false
            )
            .unwrap_err()
            .code,
            "archive_wrong_release"
        );
        assert!(preflight(dir.path(), &path, "x.zip", "other", &[], |_| true).is_err());
        let mut bytes = std::fs::read(&path).unwrap();
        let offset = bytes.windows(7).position(|s| s == b"example").unwrap();
        bytes[offset] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        inspect_archive(&path, "x.zip", &[]).unwrap();
        assert!(preflight(dir.path(), &path, "x.zip", "corrupt", &[], |_| false).is_err());
    }
}
