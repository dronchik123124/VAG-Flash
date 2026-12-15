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
pub(super) fn unpack_root(extracted: &Path, root: Option<&str>) -> CommandResult<PathBuf> {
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

fn firmware_kind(path: &Path) -> CommandResult<archive::ArchiveKind> {
    archive::ArchiveKind::sniff_zip_or_7z(path).map_err(|_| CommandError::new("firmware_manifest"))
}

pub(crate) fn inspect_firmware(
    path: &Path,
    train: &str,
    mu: Option<&str>,
    root: &Path,
) -> CommandResult<vagflash_core::Build> {
    let source = ArchiveSource {
        kind: firmware_kind(path)?,
        parts: vec![path.to_owned()],
    };
    let unpack = root.join(format!("inspect-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        archive::extract(&source, &unpack, &mut |_| {}, &AtomicBool::new(false))
            .map_err(|e| CommandError::new(e.code()))?;
        let inner = if unpack.join("metainfo2.txt").is_file() {
            unpack.clone()
        } else {
            unpack_root(&unpack, Some("*"))?
        };
        check_metainfo(&inner, train, mu)
    })();
    let _ = fs::remove_dir_all(unpack);
    result
}

fn check_metainfo(
    dir: &Path,
    train: &str,
    mu: Option<&str>,
) -> CommandResult<vagflash_core::Build> {
    let path = dir.join("metainfo2.txt");
    let invalid = || CommandError::new("firmware_manifest");
    if !path.is_file() {
        return Err(invalid());
    }
    let metainfo = Metainfo::read(&path).map_err(|_| invalid())?;
    let current = vagflash_core::Train::parse(train).map_err(|_| invalid())?;
    let release = metainfo.release().ok_or_else(invalid)?;
    let target = vagflash_core::Train::parse(release).map_err(|_| invalid())?;
    use vagflash_core::Region;
    // The archive may spell the market out instead of using the train token.
    let matches = |region| {
        metainfo
            .accepts(&vagflash_verify::Unit {
                train: &current,
                variant: None,
                region,
            })
            .verdict
            == vagflash_verify::Verdict::Accepted
    };
    let markets: &[&str] = match current.region() {
        Some(Region::Eu | Region::Er) => &["Europe", "EU", "ER", "ECE"],
        Some(Region::Us | Region::Nar) => &["North America", "US", "NAR", "USA"],
        _ => &[],
    };
    let accepted =
        matches(current.region().map(Region::as_str)) || markets.iter().any(|m| matches(Some(m)));
    if !accepted || current.base() != target.base() || current.supplier() != target.supplier() {
        return Err(CommandError::new("firmware_train")
            .with("train", train)
            .with("release", release));
    }
    let before = current.build().ok_or_else(invalid)?;
    let after = target.build().ok_or_else(invalid)?;
    if before.suffix() != after.suffix() || after.number() <= before.number() {
        return Err(CommandError::new("firmware_older")
            .with("train", train)
            .with("release", release));
    }
    if let Some(current_mu) = mu {
        let before = vagflash_core::MuVersion::parse(current_mu).map_err(|_| invalid())?;
        let target_mu = metainfo
            .mu_version()
            .and_then(|m| vagflash_core::MuVersion::parse(m).ok());
        if target_mu.is_none_or(|m| m <= before) {
            return Err(CommandError::new("firmware_mu").with("mu", current_mu));
        }
    }
    let report = metainfo.verify(dir);
    if report.files.is_empty() {
        return Err(invalid());
    }
    if let Some(first) = report.failures().next() {
        return Err(CommandError::new("prepare_metainfo_mismatch")
            .with("path", &first.path)
            .with("count", report.failures().count()));
    }
    Ok(after.clone())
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
    record: &super::record::JobRecord,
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
        let mut firmware_version = None;
        let mut logo_pack = None;
        let mut expected: Vec<(&str, &str)> = Vec::new();
        for package_id in &drive.packages {
            let firmware = record
                .plan
                .recipe
                .packages
                .iter()
                .any(|p| p.id == *package_id && p.kind == PackageKind::Firmware);

            let package = content
                .packages
                .iter()
                .find(|p| &p.id == package_id)
                .ok_or_else(|| {
                    CommandError::new("prepare_unknown_package").with("package", package_id)
                })?;
            if firmware {
                firmware_version = Some(package.version.as_str());
            }
            logo_pack = logo_pack.or(package.logo_pack);
            expected.extend(
                package
                    .expect
                    .iter()
                    .map(|p| (package.id.as_str(), p.as_str())),
            );
            let mut files = Vec::new();
            for file in &package.files {
                let entry = cache
                    .get(package_id, &record.cache_name(package_id, &file.name))
                    .ok_or_else(|| {
                        CommandError::new("prepare_file_missing")
                            .with("package", package_id)
                            .with("file", &file.name)
                    })?;
                files.push((file.name.as_str(), cache.path_of(entry)));
            }
            let named: Vec<(&str, &Path)> = files.iter().map(|(n, p)| (*n, p.as_path())).collect();
            if let Some(mut source) = ArchiveSource::from_files(&named) {
                if firmware && package.version == vagflash_core::compat::IMPORT_VERSION {
                    source.kind = firmware_kind(&source.parts[0])?;
                }
                let unpack = scratch.join(package_id);
                archive::extract(&source, &unpack, &mut |p| progress(p.done, p.total), cancel)
                    .map_err(|e| CommandError::new(e.code()))?;
                let root = package.files.first().and_then(|f| f.unpack_root.as_deref());
                let root = if (firmware
                    || package
                        .expect
                        .iter()
                        .any(|path| path.eq_ignore_ascii_case("metainfo2.txt")))
                    && root.is_none()
                    && !unpack.join("metainfo2.txt").is_file()
                {
                    Some("*")
                } else {
                    root
                };
                let folder = unpack_root(&unpack, root)?;
                if let Some(size) = package.logo_pack
                    && folder.join(logopack::PROVENANCE_FILE).is_file()
                {
                    let size = match size {
                        LogoPackSize::Mib2 => LogoSize::Mib2,
                        LogoPackSize::Mh2p => LogoSize::Mh2p,
                    };
                    let selection = record
                        .logo_files
                        .as_deref()
                        .ok_or_else(|| CommandError::new("logos_empty"))?;
                    let card = scratch.join("card");
                    logopack::build_selection(&folder, &card, size, Some(selection)).map_err(
                        |e| {
                            CommandError::new(e.code())
                                .with("count", 1)
                                .with("first", e)
                        },
                    )?;
                    merge_into(&card, dir)?;
                } else {
                    merge_into(&folder, dir)?;
                }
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
        if expected.iter().any(|(_, path)| *path == "VW_STL_DB.sqlite") {
            vagflash_content::station::inspect_ukrainian_base(
                &dir.join("VW_STL_DB.sqlite"),
                LogoSize::Mh2p,
            )
            .map_err(|_| CommandError::new("station_invalid_base"))?;
        }
        if let Some(version) = firmware_version {
            let build = check_metainfo(dir, &record.train_before, record.mu_before.as_deref())?;
            let expected = if version == vagflash_core::compat::IMPORT_VERSION {
                record.plan.recipe.target_build.clone()
            } else {
                vagflash_core::Build::parse(version.trim())
            };
            if expected.as_ref() != Some(&build) {
                return Err(CommandError::new("firmware_manifest"));
            }
        }
        if let Some(size) = logo_pack {
            check_logo_pack(dir, size)?;
        }
        check_expected(dir, &expected)?;
        if drive
            .packages
            .iter()
            .any(|p| p == super::radio::AUDI_PACKAGE)
        {
            super::radio::apply_audi_database(cache, record, dir)?;
        }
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
    fn import_checks_region_and_saved_mu_before_accepting_a_higher_build() {
        use std::io::Write;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("download.7z");
        for (region, mu, expected) in [
            ("Europe", "1330", None),
            ("ER", "MU1330", None),
            ("USA", "1330", Some("firmware_train")),
            ("Europe", "1329", Some("firmware_mu")),
            ("EU", "1328", Some("firmware_mu")),
            ("Europe", "", Some("firmware_mu")),
        ] {
            let manifest = format!(
                "[common]\nrelease=MHI2Q_ER_AUG22_P5152\nSupportedTrains=MHI2Q_ER_AUG22_*\nregion={region}\nMUVersion={mu}\n[File]\nFileName=app.bin\nFileSize=3\nCheckSum=a9993e364706816aba3e25717850c26c9cd0d89d\n"
            );
            let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
            for (name, data) in [
                ("metainfo2.txt", manifest.as_bytes()),
                ("app.bin", b"abc".as_slice()),
            ] {
                zip.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
            let result =
                inspect_firmware(&path, "MHI2Q_ER_AUG22_P5092", Some("MU1329"), tmp.path());
            assert_eq!(
                result.as_ref().err().map(|e| e.code.as_str()),
                expected,
                "{region} {mu}"
            );
            assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
        }
    }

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
