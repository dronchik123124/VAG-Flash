//! The tree for one planned drive, built from the cached package files, and
//! the writer job that puts it on the drive the user confirmed.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use vagflash_catalog::Content;
use vagflash_catalog::types::{ContentMark, LogoPackSize};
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
    /// Names at the root of the tree.
    pub top_level: Vec<String>,
    /// What a clean-mode job deletes from the card: the catalog's list, never
    /// what an archive happens to contain.
    pub remove: Vec<String>,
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

pub(crate) fn firmware_digest<'a>(content: &'a Content, target: &str) -> Option<&'a str> {
    content
        .builds
        .iter()
        .find(|b| format!("{}_{}", b.train, b.code()).eq_ignore_ascii_case(target))?
        .firmware
        .as_ref()?
        .sha256
        .as_deref()
}

pub(crate) fn inspect_firmware(
    path: &Path,
    record: &super::record::JobRecord,
    content: &Content,
    root: &Path,
    cancel: &AtomicBool,
) -> CommandResult<u64> {
    let source = ArchiveSource {
        kind: firmware_kind(path)?,
        parts: vec![path.to_owned()],
    };
    let unpack = root.join(format!("inspect-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        archive::extract(&source, &unpack, &mut |_| {}, cancel)
            .map_err(|e| CommandError::new(e.code()))?;
        remove_junk(&unpack)?;
        let inner = if unpack.join("metainfo2.txt").is_file() {
            unpack.clone()
        } else {
            unpack_root(&unpack, Some("*")).map_err(|_| CommandError::new("firmware_manifest"))?
        };
        let name = path.file_name().and_then(|n| n.to_str());
        check_metainfo(
            &inner,
            &record.train_before,
            record.mu_before.as_deref(),
            content,
            record.plan.recipe.target_build.as_ref(),
            name,
        )
    })();
    let _ = fs::remove_dir_all(unpack);
    result
}

fn stock_name(name: &str, release: &str) -> bool {
    let name = name.to_ascii_uppercase();
    if name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| {
            matches!(
                word,
                "AIO" | "PATCH" | "PATCHED" | "MOD" | "MODDED" | "MODIFIED" | "UNLOCKED"
            )
        })
    {
        return false;
    }
    // A numeric revision after the release is distinct from a media part
    // number, a MU label or a browser's " (1)" copy suffix.
    if let Some((_, suffix)) = name.split_once(&release.to_ascii_uppercase()) {
        if suffix.starts_with(|c: char| c.is_ascii_alphanumeric()) {
            return false;
        }
        if let Some(rev) = suffix
            .strip_prefix('_')
            .and_then(|s| s.split(['_', '.', '-', ' ']).next())
            && !rev.is_empty()
            && rev.bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
    }
    true
}

fn check_coverage(
    dir: &Path,
    report: &vagflash_verify::metainfo::VerifyReport,
) -> CommandResult<u64> {
    let listed: std::collections::HashSet<_> = report
        .files
        .iter()
        .map(|file| dir.join(&file.path))
        .collect();
    let mut folders = vec![dir.to_owned()];
    let mut payload = 0u64;
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).map_err(io(&folder))? {
            let path = entry.map_err(io(&folder))?.path();
            if path.is_dir() {
                folders.push(path);
            } else if path != dir.join("metainfo2.txt") {
                if !listed.contains(&path) {
                    return Err(CommandError::new("firmware_unlisted"));
                }
                payload = payload.saturating_add(fs::metadata(&path).map_err(io(&path))?.len());
            }
        }
    }
    if payload == 0 {
        return Err(CommandError::new("firmware_manifest"));
    }
    Ok(payload)
}

fn check_metainfo(
    dir: &Path,
    train: &str,
    mu: Option<&str>,
    content: &Content,
    expected: Option<&vagflash_core::Build>,
    name: Option<&str>,
) -> CommandResult<u64> {
    let path = dir.join("metainfo2.txt");
    let invalid = || CommandError::new("firmware_manifest");
    if !path.is_file() {
        return Err(invalid());
    }
    let bytes = fs::read(&path).map_err(|_| invalid())?;
    let metainfo = Metainfo::parse(&String::from_utf8_lossy(&bytes));
    if !metainfo.odd_lines().is_empty() {
        return Err(invalid());
    }
    if !metainfo.valid_metafile_checksum(&bytes) {
        return Err(CommandError::new("firmware_manifest_hash"));
    }
    use vagflash_core::{MuVersion, status::Refusal};
    let conflict = || CommandError::new("firmware_conflict");
    if name.is_some_and(|n| {
        matches!(
            metainfo.check_name(n),
            vagflash_verify::metainfo::NameCheck::Differs { .. }
        )
    }) {
        return Err(conflict());
    }
    let current = vagflash_core::Train::parse(train).map_err(|_| invalid())?;
    let release = metainfo.release().ok_or_else(invalid)?;
    if name.is_some_and(|n| !stock_name(n, release)) {
        return Err(CommandError::new("firmware_modified"));
    }
    let target = vagflash_core::Train::parse(release).map_err(|_| invalid())?;
    use vagflash_core::Region;
    // The archive may spell the market out instead of using the train token.
    let matches = |region| {
        metainfo
            .accepts(&vagflash_verify::Unit {
                train: &current,
                variant: current.brand().map(vagflash_core::BrandVariant::as_str),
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
    if !accepted
        || !current.base().eq_ignore_ascii_case(&target.base())
        || current.supplier() != target.supplier()
    {
        return Err(CommandError::new("firmware_train")
            .with("train", train)
            .with("release", release));
    }
    let saved = mu
        .map(MuVersion::parse)
        .transpose()
        .map_err(|_| conflict())?;
    let graph = vagflash_catalog::engine::firmware(content);
    let required = graph.step(&current, saved, &target).map_err(|why| {
        let code = match why {
            Refusal::Branch => "firmware_train",
            Refusal::Series => "firmware_series",
            Refusal::Older => "firmware_older",
            Refusal::Conflict => "firmware_conflict",
            Refusal::Unknown | Refusal::Unconfirmed => "recipe_no_upgrade_path",
        };
        CommandError::new(code)
            .with("train", train)
            .with("release", release)
    })?;
    if expected != target.build() {
        return Err(CommandError::new("firmware_job_changed"));
    }
    let actual = metainfo.mu_version().and_then(|v| MuVersion::parse(v).ok());
    if actual != Some(required) {
        return Err(conflict());
    }
    for header in metainfo.sections().iter().filter(|s| s.role().is_none()) {
        for vendor in header.get_all("vendor") {
            use vagflash_core::{Supplier, compat::Brand, status::matches_brand};
            let fits = match vendor.trim().to_ascii_uppercase().as_str() {
                "AUDI" | "AU" => matches_brand(&current, Brand::Audi),
                "VW" | "VOLKSWAGEN" => matches_brand(&current, Brand::Volkswagen),
                "SK" | "SKODA" | "ŠKODA" => matches_brand(&current, Brand::Skoda),
                "SE" | "SEAT" => matches_brand(&current, Brand::Seat),
                "CUPRA" => matches_brand(&current, Brand::Cupra),
                "TECHNISAT" | "PREH" | "TECHNISAT/PREH" => {
                    current.supplier() == Supplier::TechnisatPreh
                }
                "HARMAN" | "AISIN" | "HARMAN/AISIN" => current.supplier() == Supplier::HarmanAisin,
                _ => false,
            };
            if !fits {
                return Err(conflict());
            }
        }
        if header
            .get_all("release")
            .any(|v| !v.eq_ignore_ascii_case(release))
            || header
                .get_all("MUVersion")
                .any(|v| MuVersion::parse(v).ok() != actual)
        {
            return Err(conflict());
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
    Ok(check_coverage(dir, &report)?.saturating_add(bytes.len() as u64))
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

/// Text the catalog expects in the unpacked files. `dir` is the drive root,
/// or an archive root whose only folder is the drive root.
pub(crate) fn check_identity(dir: &Path, marks: &[ContentMark]) -> CommandResult<()> {
    if marks.is_empty() {
        return Ok(());
    }
    let root = if marks.iter().all(|m| locate(dir, &m.path).exists()) {
        dir.to_owned()
    } else {
        unpack_root(dir, Some("*")).unwrap_or_else(|_| dir.to_owned())
    };
    for mark in marks {
        let text = fs::read(locate(&root, &mark.path)).unwrap_or_default();
        if !contains_token(&String::from_utf8_lossy(&text), &mark.contains) {
            return Err(CommandError::new("archive_wrong_release")
                .with("path", &mark.path)
                .with("expected", &mark.contains));
        }
    }
    Ok(())
}

fn locate(dir: &Path, path: &str) -> PathBuf {
    path.split('/').fold(dir.to_owned(), |p, part| p.join(part))
}

/// `V3.6.0` matches `V3.6.0 "QR Edition"` but not `V3.6.01`.
fn contains_token(text: &str, token: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '.';
    text.match_indices(token).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(part)
            && !text[at + token.len()..].chars().next().is_some_and(part)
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
        let mut marks: Vec<ContentMark> = Vec::new();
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
            if firmware != (package.kind == vagflash_catalog::types::PackageKind::Firmware) {
                return Err(CommandError::new("firmware_job_changed"));
            }
            if firmware {
                firmware_version = Some(package.version.as_str());
            }
            logo_pack = logo_pack.or(package.logo_pack);
            marks.extend(package.identity.iter().cloned());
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
                {
                    let hash = vagflash_verify::package::sha256_file(
                        &cache.path_of(entry),
                        cancel,
                        &mut |_| {},
                    )
                    .map_err(|e| CommandError::new(e.code()))?;
                    if hash != entry.sha256
                        || file
                            .sha256
                            .as_ref()
                            .is_some_and(|digest| !digest.eq_ignore_ascii_case(&hash))
                        || (firmware
                            && firmware_digest(content, &record.firmware_target()?)
                                .is_some_and(|digest| !digest.eq_ignore_ascii_case(&hash)))
                        || record.files.iter().any(|r| {
                            r.package == *package_id && r.name == file.name && r.sha256 != hash
                        })
                    {
                        return Err(CommandError::new(if firmware {
                            "firmware_conflict"
                        } else {
                            "archive_corrupt"
                        }));
                    }
                }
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
                if firmware {
                    remove_junk(&unpack)?;
                }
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
            let expected = if version == vagflash_core::compat::IMPORT_VERSION {
                record.plan.recipe.target_build.clone()
            } else {
                vagflash_core::Build::parse(version.trim())
            };
            check_metainfo(
                dir,
                &record.train_before,
                record.mu_before.as_deref(),
                content,
                expected.as_ref(),
                None,
            )?;
        }
        if let Some(size) = logo_pack {
            check_logo_pack(dir, size)?;
        }
        check_expected(dir, &expected)?;
        check_identity(dir, &marks)?;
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
        let remove = clean_scope(drive, content, &top_level)?;
        Ok(Staged {
            dir: dir.to_owned(),
            bytes: manifest.total_file_bytes(),
            manifest,
            top_level,
            remove,
        })
    })();
    let _ = fs::remove_dir_all(&scratch);
    if result.is_err() {
        let _ = fs::remove_dir_all(dir);
    }
    result
}

/// The root entries a clean-mode drive may delete. A staged tree with
/// anything else at its root is refused: an imported archive with an extra
/// `Music/` folder would otherwise wipe the user's own `Music/` on the card.
fn clean_scope(
    drive: &PlannedDrive,
    content: &Content,
    top_level: &[String],
) -> CommandResult<Vec<String>> {
    if drive.mode != MediumMode::Clean {
        return Ok(Vec::new());
    }
    let mut replace: Vec<String> = Vec::new();
    for id in &drive.packages {
        let package = content
            .packages
            .iter()
            .find(|p| &p.id == id)
            .ok_or_else(|| CommandError::new("prepare_unknown_package").with("package", id))?;
        for name in &package.medium.replace {
            if !replace.iter().any(|r| r.eq_ignore_ascii_case(name)) {
                replace.push(name.clone());
            }
        }
    }
    if replace.is_empty() {
        return Err(CommandError::new("prepare_clean_scope"));
    }
    if let Some(extra) = top_level
        .iter()
        .find(|name| !replace.iter().any(|r| r.eq_ignore_ascii_case(name)))
    {
        return Err(CommandError::new("prepare_clean_unexpected").with("path", extra));
    }
    Ok(replace)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Confirm {
    pub capacity_check: bool,
    /// The volume the user confirmed for a clean-mode drive.
    pub identity: Option<Identity>,
    /// The user copied every file of the card to the computer. Clean mode
    /// deletes the old maps, and some units only accept the new ones with
    /// the original OVERALL.NDS put back.
    pub card_backup: bool,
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

/// A drive counts as written only when it holds exactly the staged tree. A
/// stray `._` file is something the unit reads too, so it fails like a
/// missing one.
pub fn written_cleanly(report: &vagflash_elevate::JobReport) -> bool {
    report.verify.is_clean()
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
            let required = if planned
                .roles
                .contains(&vagflash_core::compat::MediumRole::Firmware)
            {
                planned
                    .required_size
                    .max(super::record::firmware_space(staged.bytes))
            } else {
                planned.required_size.max(staged.bytes)
            };
            if drive.size < required {
                return Err(CommandError::new("prepare_drive_too_small")
                    .with("required", required)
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
            if !confirm.card_backup {
                return Err(CommandError::new("prepare_card_backup_required"));
            }
            let identity = confirm
                .identity
                .clone()
                .ok_or_else(|| CommandError::new("prepare_identity_required"))?;
            if identity.size < planned.required_size.max(staged.bytes) {
                return Err(CommandError::new("prepare_drive_too_small")
                    .with("required", planned.required_size.max(staged.bytes))
                    .with("size", identity.size));
            }
            Operation::Clean {
                label: identity.label,
                volume_size: identity.size,
                remove: staged.remove.clone(),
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
        use super::super::{
            plan::{Goal, plan_for},
            record::JobRecord,
        };
        let content = vagflash_catalog::compile::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
        )
        .content;
        let car = crate::garage::Car {
            id: "test".into(),
            name: "test".into(),
            brand: None,
            model: None,
            year: None,
            train: "MHI2_ER_AUG22_S2116".into(),
            mu_version: Some("MU0333".into()),
            hardware_part_number: None,
            hardware_version: None,
            navigation: None,
            nav_button: None,
            component_versions: Default::default(),
            notes: String::new(),
            created: String::new(),
            updated: String::new(),
        };
        let plan = plan_for(&content, &car, &[Goal::Firmware], false).unwrap();
        let mut record = JobRecord::new(
            "id".into(),
            car.id.clone(),
            car.train.clone(),
            vec![Goal::Firmware],
            false,
            plan,
            "",
        );
        record.mu_before = car.mu_version.clone();
        record.validate_recipe(&content, &car).unwrap();
        use std::io::Write;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("download.7z");
        for (region, mu, expected) in [
            ("Europe", "1421", None),
            (
                "Europe",
                "1421\nMetafileChecksum=wrong",
                Some("firmware_manifest_hash"),
            ),
            ("Europe", "1421\nvendor=Audi\nvariant=AUG22", None),
            ("Europe", "1421\nvendor=Delphi", Some("firmware_conflict")),
            (
                "Europe",
                "1421\nvendor=Volkswagen",
                Some("firmware_conflict"),
            ),
            ("Europe", "1421\nvariant=AU57X", Some("firmware_train")),
            ("ER", "MU1421", None),
            ("USA", "1421", Some("firmware_train")),
            ("Europe", "0333", Some("firmware_conflict")),
            ("EU", "1422", Some("firmware_conflict")),
            ("Europe", "", Some("firmware_conflict")),
            ("Europe", "1421\nMUVersion=0333", Some("firmware_conflict")),
            (
                "Europe",
                "1421\nrelease=MHI2_ER_AUG22_K3346",
                Some("firmware_conflict"),
            ),
        ] {
            let manifest = format!(
                "[common]\nrelease=MHI2_ER_AUG22_K2161\nSupportedTrains=MHI2_ER_AUG22_*\nregion={region}\nMUVersion={mu}\n[File]\nFileName=app.bin\nFileSize=3\nCheckSum=a9993e364706816aba3e25717850c26c9cd0d89d\n"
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
            let result = inspect_firmware(
                &path,
                &record,
                &content,
                tmp.path(),
                &AtomicBool::new(false),
            );
            if expected.is_none() {
                let wrong = tmp.path().join("MHI2_ER_AUG22_K3344.7z");
                fs::rename(&path, &wrong).unwrap();
                assert_eq!(
                    inspect_firmware(
                        &wrong,
                        &record,
                        &content,
                        tmp.path(),
                        &AtomicBool::new(false)
                    )
                    .unwrap_err()
                    .code,
                    "firmware_conflict"
                );
                fs::rename(&wrong, &path).unwrap();
                let mut zip = zip::ZipWriter::new_append(
                    fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&path)
                        .unwrap(),
                )
                .unwrap();
                zip.start_file("other.bin", zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(b"unlisted").unwrap();
                zip.finish().unwrap();
                assert_eq!(
                    inspect_firmware(
                        &path,
                        &record,
                        &content,
                        tmp.path(),
                        &AtomicBool::new(false)
                    )
                    .unwrap_err()
                    .code,
                    "firmware_unlisted"
                );
            }
            assert_eq!(
                result.as_ref().err().map(|e| e.code.as_str()),
                expected,
                "{region} {mu}"
            );
            assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn broad_manifest_cannot_authorize_an_unsupported_or_reversed_step() {
        use vagflash_core::Train;
        let content = vagflash_catalog::compile::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
        )
        .content;
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("app.bin"), "abc").unwrap();
        for (installed, release, mu, code) in [
            (
                "MST2_EU_VW_ZR_P0369T",
                "MST2_EU_VW_ZR_P0480T",
                "0480",
                "firmware_series",
            ),
            (
                "MST2_EU_VW_PQ_P0478T",
                "MST2_EU_VW_ZR_P0480T",
                "0480",
                "firmware_train",
            ),
            (
                "MST2_EU_VW_ZR_P0478T",
                "MST2_EU_SK_ZR_P0480T",
                "0480",
                "firmware_train",
            ),
            (
                "MST2_EU_VW_ZR_P0478T",
                "MST2_EU_VW_ZR_P0480T",
                "0478",
                "firmware_conflict",
            ),
            (
                "MHI2Q_ER_AUG22_P5092",
                "MHI2Q_ER_AUG22_P5152",
                "1329",
                "firmware_older",
            ),
            (
                "MHI2Q_ER_AUG22_P5092",
                "MHI2Q_ER_AUG22_P5152",
                "1330",
                "firmware_older",
            ),
            (
                "MHI2_ER_AUG22_K2161",
                "MHI2_ER_AUG22_P3241",
                "0678",
                "firmware_older",
            ),
            (
                "MHI2_ER_VWG11_P2125",
                "MHI2_ER_VWG11_K3342",
                "1427",
                "recipe_no_upgrade_path",
            ),
            (
                "MHI2_ER_VWG11_P2125",
                "MHI2_ER_VWG11_P3301",
                "0814",
                "recipe_no_upgrade_path",
            ),
            (
                "MHI2_ER_SKG11_P3304",
                "MHI2_ER_SKG11_K3343",
                "1433",
                "recipe_no_upgrade_path",
            ),
            (
                "MHI2_ER_AUG22_K3344",
                "MHI2_ER_AUG22_K3346",
                "1438",
                "firmware_conflict",
            ),
        ] {
            let manifest = format!(
                "[common]\nrelease={release}\nSupportedTrains=*\nMUVersion={mu}\n[File]\nFileName=app.bin\nFileSize=3\nCheckSum=a9993e364706816aba3e25717850c26c9cd0d89d\n"
            );
            fs::write(tmp.path().join("metainfo2.txt"), manifest).unwrap();
            let target = Train::parse(release).unwrap();
            let result =
                check_metainfo(tmp.path(), installed, None, &content, target.build(), None);
            assert_eq!(result.unwrap_err().code, code, "{installed} to {release}");
        }
    }

    #[test]
    fn revisions_and_modified_archives_are_not_stock() {
        let target = "MHI2_ER_AU57X_K3663";
        for suffix in [
            "_1_MU1425_AIO.7z",
            "_1.7z",
            "0.7z",
            "_patched.zip",
            "-MOD.zip",
        ] {
            assert!(!stock_name(&format!("{target}{suffix}"), target));
        }
        assert!(stock_name(
            "MHI2_ER_AU57x_K3663_MU1425 (A6-A7) (1).7z",
            target
        ));
        assert!(stock_name(
            "MST2_EU_VW_ZR_P0480T_3G0919360QQ.7z",
            "MST2_EU_VW_ZR_P0480T"
        ));
    }

    #[test]
    fn a_drive_with_extra_files_is_not_verified() {
        use vagflash_media::{Unexpected, VerifyReport};
        let mut report = vagflash_elevate::JobReport::default();
        assert!(written_cleanly(&report));
        report.verify = VerifyReport {
            unexpected: vec![Unexpected {
                path: "._metainfo2.txt".into(),
                is_dir: false,
                os_junk: true,
            }],
            ..VerifyReport::default()
        };
        assert!(!written_cleanly(&report));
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
    fn identity_text_tells_releases_apart() {
        let dir = tempfile::tempdir().unwrap();
        let mark = |contains: &str| ContentMark {
            path: "VERSION".into(),
            contains: contains.into(),
        };
        let root = dir.path().join("M.I.B._More-Incredible-Bash-3.5.0");
        fs::create_dir_all(&root).unwrap();
        // The right structure, the wrong release.
        fs::write(root.join("VERSION"), "V3.5.0 \"Older Edition\"\n").unwrap();
        for d in [dir.path(), root.as_path()] {
            assert_eq!(
                check_identity(d, &[mark("V3.6.0")]).unwrap_err().code,
                "archive_wrong_release"
            );
        }
        fs::write(root.join("VERSION"), "V3.6.01\n").unwrap();
        assert!(check_identity(&root, &[mark("V3.6.0")]).is_err());
        fs::write(root.join("VERSION"), "V3.6.0 \"QR Edition\"\n").unwrap();
        check_identity(dir.path(), &[mark("V3.6.0")]).unwrap();
        check_identity(&root, &[mark("V3.6.0")]).unwrap();
        check_identity(&root, &[]).unwrap();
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
