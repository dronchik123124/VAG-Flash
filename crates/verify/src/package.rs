//! Re-checks the files of one downloaded package: each against the hash it
//! was stored under, then against the catalog, and, when the catalog has no
//! hash for every file, against the `metainfo2.txt` inside the package
//! archive.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

use crate::archive::{self, ArchiveError, ArchiveSource, Member};
use crate::metainfo::{self, FileCheck, Metainfo, MetainfoError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageFile {
    pub name: String,
    pub path: PathBuf,
    /// The SHA-256 the file was stored under, lowercase.
    pub stored_sha256: String,
    /// The catalog's SHA-256 for this file, lowercase, if it has one.
    pub catalog_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Every file matches its catalog hash.
    Catalog,
    /// Every payload listed in the package's `metainfo2.txt` matches.
    Metainfo { release: Option<String> },
    /// The files are as they were stored, but there is nothing to check
    /// them against.
    Unverified,
    /// A file no longer has the content it was stored with.
    Damaged { file: String },
    /// A file differs from the catalog hash, as after a catalog correction.
    CatalogMismatch { file: String },
    /// `metainfo2.txt` lists payloads that are missing or differ.
    MetainfoMismatch { failures: Vec<FileCheck> },
}

impl Outcome {
    pub fn is_ok(&self) -> bool {
        matches!(
            self,
            Self::Catalog | Self::Metainfo { .. } | Self::Unverified
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Hashing,
    Extracting,
    Checking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub stage: Stage,
    pub done: u64,
    pub total: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Archive(ArchiveError),
    #[error(transparent)]
    Metainfo(#[from] MetainfoError),
    #[error("cancelled")]
    Cancelled,
}

impl PackageError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "package_io",
            Self::Archive(e) => e.code(),
            Self::Metainfo(e) => e.code(),
            Self::Cancelled => "cancelled",
        }
    }
}

impl From<ArchiveError> for PackageError {
    fn from(e: ArchiveError) -> Self {
        match e {
            ArchiveError::Cancelled => Self::Cancelled,
            other => Self::Archive(other),
        }
    }
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> PackageError + '_ {
    move |source| PackageError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Checks `files`. `scratch` is a folder this function may create, fill and
/// delete; the package archive is unpacked there when `metainfo2.txt` has to
/// be checked, which needs free space for the unpacked size.
pub fn verify_package(
    files: &[PackageFile],
    scratch: &Path,
    progress: &mut dyn FnMut(Progress),
    cancel: &AtomicBool,
) -> Result<Outcome, PackageError> {
    let mut sizes = Vec::with_capacity(files.len());
    for f in files {
        sizes.push(fs::metadata(&f.path).map_err(io_err(&f.path))?.len());
    }
    let total = sizes.iter().sum();
    let mut done = 0;
    progress(Progress {
        stage: Stage::Hashing,
        done,
        total,
    });
    for (f, size) in files.iter().zip(&sizes) {
        let sha = sha256_file(&f.path, cancel, &mut |n| {
            progress(Progress {
                stage: Stage::Hashing,
                done: done + n,
                total,
            });
        })?;
        if sha != f.stored_sha256 {
            return Ok(Outcome::Damaged {
                file: f.name.clone(),
            });
        }
        if f.catalog_sha256.as_ref().is_some_and(|c| *c != sha) {
            return Ok(Outcome::CatalogMismatch {
                file: f.name.clone(),
            });
        }
        done += size;
    }
    if !files.is_empty() && files.iter().all(|f| f.catalog_sha256.is_some()) {
        return Ok(Outcome::Catalog);
    }

    let named: Vec<(&str, &Path)> = files
        .iter()
        .map(|f| (f.name.as_str(), f.path.as_path()))
        .collect();
    let Some(mut src) = ArchiveSource::from_files(&named) else {
        return Ok(Outcome::Unverified);
    };
    if src.parts.len() == 1
        && src.kind != archive::ArchiveKind::Tar
        && let Ok(kind) = archive::ArchiveKind::sniff_zip_or_7z(&src.parts[0])
    {
        src.kind = kind;
    }
    let members = archive::list(&src)?;
    let Some(meta) = metainfo_member(&members) else {
        return Ok(Outcome::Unverified);
    };
    remove_dir_if_exists(scratch)?;
    let result = check_metainfo(&src, &meta.path, scratch, progress, cancel);
    // The unpacked copy is only needed for this check, and can be gigabytes.
    let _ = fs::remove_dir_all(scratch);
    result
}

fn check_metainfo(
    src: &ArchiveSource,
    meta: &Path,
    scratch: &Path,
    progress: &mut dyn FnMut(Progress),
    cancel: &AtomicBool,
) -> Result<Outcome, PackageError> {
    archive::extract(
        src,
        scratch,
        &mut |p| {
            progress(Progress {
                stage: Stage::Extracting,
                done: p.done,
                total: p.total,
            });
        },
        cancel,
    )?;
    let path = scratch.join(meta);
    let root = path.parent().unwrap_or(scratch);
    let info = Metainfo::read(&path)?;
    let total = info.total_size();
    let report = info
        .verify_cancellable(
            root,
            &mut |done| {
                progress(Progress {
                    stage: Stage::Checking,
                    done,
                    total,
                });
            },
            cancel,
        )
        .ok_or(PackageError::Cancelled)?;
    if report.files.is_empty() {
        // A metainfo2.txt without payloads vouches for nothing.
        return Ok(Outcome::Unverified);
    }
    if report.is_ok() {
        return Ok(Outcome::Metainfo {
            release: info.release().map(str::to_owned),
        });
    }
    // The unit ignores these hashes too; the stored SHA-256 above still
    // proves the cached archive is the one that was downloaded.
    if info.skips_file_check() {
        return Ok(Outcome::Unverified);
    }
    Ok(Outcome::MetainfoMismatch {
        failures: report.failures().cloned().collect(),
    })
}

/// The `metainfo2.txt` closest to the archive root; packages often wrap
/// everything in one folder named after the release.
fn metainfo_member(members: &[Member]) -> Option<&Member> {
    members
        .iter()
        .filter(|m| {
            !m.is_dir
                && m.path
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case(metainfo::FILE_NAME))
        })
        .min_by_key(|m| m.path.components().count())
}

pub fn sha256_file(
    path: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<String, PackageError> {
    let mut file = File::open(path).map_err(io_err(path))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(PackageError::Cancelled);
        }
        let n = file.read(&mut buf).map_err(io_err(path))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(done);
    }
    Ok(crate::hex(&hasher.finalize()))
}

fn remove_dir_if_exists(path: &Path) -> Result<(), PackageError> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(io_err(path)(e)),
        _ => Ok(()),
    }
}
