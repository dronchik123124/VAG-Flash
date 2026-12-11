//! The tree for one planned drive, built from the cached package files, and
//! the writer job that puts it on the drive the user confirmed.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use vagflash_catalog::Content;
use vagflash_catalog::types::LogoPackSize;
use vagflash_content::logopack;
use vagflash_content::station::LogoSize;
use vagflash_core::compat::{Filesystem, MediumMode, PackageKind};
use vagflash_core::media_plan::{PlannedDrive, role_label};
use vagflash_elevate::{Identity, Job, Operation, Target};
use vagflash_fetch::Cache;
use vagflash_media::{
    DEFAULT_CLUSTER_SIZE, DriveInfo, Manifest, TreeTarget, hash_tree, plan_tree_for,
};
use vagflash_verify::archive::{self, ArchiveSource};
use vagflash_verify::metainfo::Metainfo;

use super::plan::writable;
use crate::error::{CommandError, CommandResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    pub dir: PathBuf,
    pub manifest: Manifest,
    /// Names at the root of the tree; clean mode replaces exactly these.
    pub top_level: Vec<String>,
    pub bytes: u64,
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> CommandError + '_ {
    move |e| {
        tracing::warn!(path = %path.display(), "staging: {e}");
        CommandError::new("prepare_staging_io")
    }
}

/// Finder and archive tools on macOS add these; they are not package
/// content, and the unit can choke on them.
fn is_os_junk(name: &str) -> bool {
    name == "__MACOSX" || name == ".DS_Store" || name.starts_with("._")
}

fn remove_junk(dir: &Path) -> CommandResult<()> {
    for entry in fs::read_dir(dir).map_err(io(dir))? {
        let entry = entry.map_err(io(dir))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().map_err(io(&path))?.is_dir();
        if is_os_junk(&name) {
            if is_dir {
                fs::remove_dir_all(&path).map_err(io(&path))?;
            } else {
                fs::remove_file(&path).map_err(io(&path))?;
            }
        } else if is_dir {
            remove_junk(&path)?;
        }
    }
    Ok(())
}

/// Moves everything inside `from` into `to`, merging folders. Two packages
/// that bring the same file are a catalog mistake, so that is refused.
fn merge_into(from: &Path, to: &Path) -> CommandResult<()> {
    fs::create_dir_all(to).map_err(io(to))?;
    for entry in fs::read_dir(from).map_err(io(from))? {
        let entry = entry.map_err(io(from))?;
        let src = entry.path();
        let dest = to.join(entry.file_name());
        let src_is_dir = entry.file_type().map_err(io(&src))?.is_dir();
        if dest.exists() {
            if src_is_dir && dest.is_dir() {
                merge_into(&src, &dest)?;
                continue;
            }
            return Err(CommandError::new("prepare_file_conflict")
                .with("path", entry.file_name().to_string_lossy()));
        }
        fs::rename(&src, &dest).map_err(io(&src))?;
    }
    Ok(())
}

/// The folder whose contents go to the drive root.
fn unpack_root(extracted: &Path, root: Option<&str>) -> CommandResult<PathBuf> {
    match root {
        None => Ok(extracted.to_owned()),
        Some("*") => {
            let entries: Vec<_> = fs::read_dir(extracted)
                .map_err(io(extracted))?
                .filter_map(Result::ok)
                .filter(|e| !is_os_junk(&e.file_name().to_string_lossy()))
                .collect();
            match entries.as_slice() {
                [only] if only.path().is_dir() => Ok(only.path()),
                _ => Err(CommandError::new("prepare_unpack_root").with("root", "*")),
            }
        }
        Some(path) => {
            let inner = extracted.join(path);
            if inner.is_dir() {
                Ok(inner)
            } else {
                Err(CommandError::new("prepare_unpack_root").with("root", path))
            }
        }
    }
}

fn check_metainfo(dir: &Path) -> CommandResult<()> {
    let path = dir.join("metainfo2.txt");
    if !path.is_file() {
        return Ok(());
    }
    let metainfo = Metainfo::read(&path).map_err(|e| CommandError::new(e.code()))?;
    let report = metainfo.verify(dir);
    if let Some(first) = report.failures().next() {
        return Err(CommandError::new("prepare_metainfo_mismatch")
            .with("path", &first.path)
            .with("count", report.failures().count()));
    }
    Ok(())
}

fn check_logo_pack(dir: &Path, size: LogoPackSize) -> CommandResult<()> {
    let size = match size {
        LogoPackSize::Mib2 => LogoSize::Mib2,
        LogoPackSize::Mh2p => LogoSize::Mh2p,
    };
    logopack::validate_card(dir, size).map(drop).map_err(|e| {
        let error = CommandError::new(e.code()).with("count", e.problems().len().max(1));
        match e.problems().first() {
            Some(first) => error.with("first", first),
            None => error,
        }
    })
}

/// Bundles from web builders have no fixed checksum; the paths the catalog
/// expects show at least that the right kind of file was picked.
fn check_expected(dir: &Path, expected: &[(&str, &str)]) -> CommandResult<()> {
    for (package, path) in expected {
        let full = path.split('/').fold(dir.to_owned(), |p, part| p.join(part));
        if !full.exists() {
            return Err(CommandError::new("prepare_bundle_incomplete")
                .with("package", package)
                .with("path", path));
        }
    }
    Ok(())
}

/// Builds the drive's tree in `dir`, which must not exist yet. Archives are
/// unpacked, other files copied, OS junk dropped, and a firmware package's
/// `metainfo2.txt` checked against the unpacked files before anything is
/// written to a drive.
pub fn stage_drive(
    drive: &PlannedDrive,
    kinds: &dyn Fn(&str) -> Option<PackageKind>,
    content: &Content,
    cache: &Cache,
    dir: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> CommandResult<Staged> {
    if dir.exists() {
        fs::remove_dir_all(dir).map_err(io(dir))?;
    }
    fs::create_dir_all(dir).map_err(io(dir))?;
    let scratch = dir.with_extension("unpack");
    let result = (|| {
        let mut has_firmware = false;
        let mut logo_pack = None;
        let mut expected: Vec<(&str, &str)> = Vec::new();
        for package_id in &drive.packages {
            has_firmware |= kinds(package_id) == Some(PackageKind::Firmware);
            let package = content
                .packages
                .iter()
                .find(|p| &p.id == package_id)
                .ok_or_else(|| {
                    CommandError::new("prepare_unknown_package").with("package", package_id)
                })?;
            logo_pack = logo_pack.or(package.logo_pack);
            expected.extend(
                package
                    .expect
                    .iter()
                    .map(|p| (package.id.as_str(), p.as_str())),
            );
            let mut files = Vec::new();
            for file in &package.files {
                let entry = cache.get(package_id, &file.name).ok_or_else(|| {
                    CommandError::new("prepare_file_missing")
                        .with("package", package_id)
                        .with("file", &file.name)
                })?;
                files.push((file.name.as_str(), cache.path_of(entry)));
            }
            let named: Vec<(&str, &Path)> = files.iter().map(|(n, p)| (*n, p.as_path())).collect();
            if let Some(source) = ArchiveSource::from_files(&named) {
                let unpack = scratch.join(package_id);
                archive::extract(&source, &unpack, &mut |p| progress(p.done, p.total), cancel)
                    .map_err(|e| CommandError::new(e.code()))?;
                let root = package.files.first().and_then(|f| f.unpack_root.as_deref());
                merge_into(&unpack_root(&unpack, root)?, dir)?;
            } else {
                for (name, path) in &files {
                    let dest = dir.join(name);
                    if dest.exists() {
                        return Err(CommandError::new("prepare_file_conflict").with("path", name));
                    }
                    fs::copy(path, &dest).map_err(io(path))?;
                }
            }
        }
        remove_junk(dir)?;
        if has_firmware {
            check_metainfo(dir)?;
        }
        if let Some(size) = logo_pack {
            check_logo_pack(dir, size)?;
        }
        check_expected(dir, &expected)?;
        let target = match drive.filesystem {
            Filesystem::Fat32 => TreeTarget::Fat32,
            Filesystem::Exfat | Filesystem::Ntfs => TreeTarget::Exfat,
        };
        let plan = plan_tree_for(dir, target).map_err(|e| CommandError::new(e.code()))?;
        let manifest = hash_tree(&plan).map_err(|e| CommandError::new(e.code()))?;
        let mut top_level: Vec<String> = fs::read_dir(dir)
            .map_err(io(dir))?
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        top_level.sort();
        Ok(Staged {
            dir: dir.to_owned(),
            bytes: manifest.total_file_bytes(),
            manifest,
            top_level,
        })
    })();
    let _ = fs::remove_dir_all(&scratch);
    if result.is_err() {
        let _ = fs::remove_dir_all(dir);
    }
    result
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Confirm {
    pub capacity_check: bool,
    /// The volume the user confirmed for a clean-mode drive.
    pub identity: Option<Identity>,
}

pub struct JobInput<'a> {
    pub planned: &'a PlannedDrive,
    pub drive: &'a DriveInfo,
    pub staged: &'a Staged,
    pub confirm: &'a Confirm,
    pub backup_markers: Vec<String>,
    pub saved_backup: Option<PathBuf>,
    pub volume_id: u32,
}

pub fn drive_job(input: JobInput<'_>) -> CommandResult<Job> {
    let JobInput {
        planned,
        drive,
        staged,
        confirm,
        ..
    } = input;
    if !writable(planned) {
        return Err(CommandError::new("prepare_manual_drive"));
    }
    let operation = match planned.mode {
        MediumMode::Format => {
            if drive.size < planned.required_size.max(staged.bytes) {
                return Err(CommandError::new("prepare_drive_too_small")
                    .with("required", planned.required_size.max(staged.bytes))
                    .with("size", drive.size));
            }
            if let Some(max) = planned.max_size.filter(|max| drive.size > *max) {
                return Err(CommandError::new("prepare_drive_too_large")
                    .with("max", max)
                    .with("size", drive.size));
            }
            let label = planned
                .label
                .clone()
                .or_else(|| planned.roles.first().map(|r| role_label(*r).to_owned()))
                .ok_or_else(|| CommandError::new("prepare_no_label"))?;
            if planned.filesystem == Filesystem::Exfat {
                return Ok(Job {
                    target: Target::of(drive),
                    operation: Operation::FormatExfat {
                        label,
                        backup_markers: input.backup_markers,
                        saved_backup: input.saved_backup,
                    },
                    staging: staged.dir.clone(),
                    manifest: staged.manifest.clone(),
                });
            }
            Operation::Format {
                label,
                cluster_size: planned.cluster_size.unwrap_or(DEFAULT_CLUSTER_SIZE),
                volume_id: input.volume_id,
                backup_markers: input.backup_markers,
                saved_backup: input.saved_backup,
                capacity_check: confirm.capacity_check,
            }
        }
        MediumMode::Clean => {
            let identity = confirm
                .identity
                .clone()
                .ok_or_else(|| CommandError::new("prepare_identity_required"))?;
            if identity.size < staged.bytes {
                return Err(CommandError::new("prepare_drive_too_small")
                    .with("required", staged.bytes)
                    .with("size", identity.size));
            }
            Operation::Clean {
                label: identity.label,
                volume_size: identity.size,
                remove: staged.top_level.clone(),
            }
        }
    };
    Ok(Job {
        target: Target::of(drive),
        operation,
        staging: staged.dir.clone(),
        manifest: staged.manifest.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_junk_names() {
        for name in ["__MACOSX", ".DS_Store", "._metainfo2.txt"] {
            assert!(is_os_junk(name), "{name}");
        }
        for name in ["metainfo2.txt", "backup", "Toolbox", ".hidden"] {
            assert!(!is_os_junk(name), "{name}");
        }
    }

    #[test]
    fn expected_paths_must_exist() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("Meta")).unwrap();
        fs::write(dir.path().join("Meta/auto.mnf"), b"{}").unwrap();
        check_expected(dir.path(), &[("kit", "Meta/auto.mnf"), ("kit", "Meta")]).unwrap();
        let err = check_expected(dir.path(), &[("kit", "Data")]).unwrap_err();
        assert_eq!(err.code, "prepare_bundle_incomplete");
    }

    #[test]
    fn star_root_needs_exactly_one_folder() {
        let dir = tempfile::tempdir().unwrap();
        let only = dir.path().join("Repo-1.0");
        fs::create_dir_all(only.join("apps")).unwrap();
        fs::create_dir_all(dir.path().join("__MACOSX")).unwrap();
        assert_eq!(unpack_root(dir.path(), Some("*")).unwrap(), only);
        fs::write(dir.path().join("README"), b"x").unwrap();
        assert_eq!(
            unpack_root(dir.path(), Some("*")).unwrap_err().code,
            "prepare_unpack_root"
        );
        assert_eq!(unpack_root(dir.path(), None).unwrap(), dir.path());
        assert_eq!(
            unpack_root(dir.path(), Some("Repo-1.0/apps")).unwrap(),
            only.join("apps")
        );
    }

    #[test]
    fn merging_folders_and_refusing_duplicate_files() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, to) = (
            dir.path().join("a"),
            dir.path().join("b"),
            dir.path().join("to"),
        );
        fs::create_dir_all(a.join("shared")).unwrap();
        fs::write(a.join("shared/one"), b"1").unwrap();
        fs::create_dir_all(b.join("shared")).unwrap();
        fs::write(b.join("shared/two"), b"2").unwrap();
        merge_into(&a, &to).unwrap();
        merge_into(&b, &to).unwrap();
        assert!(to.join("shared/one").is_file() && to.join("shared/two").is_file());
        fs::create_dir_all(a.join("shared")).unwrap();
        fs::write(a.join("shared/one"), b"again").unwrap();
        assert_eq!(
            merge_into(&a, &to).unwrap_err().code,
            "prepare_file_conflict"
        );
    }
}
