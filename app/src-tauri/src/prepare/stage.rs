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
    DriveInfo, Manifest, TreeTarget, fitting_cluster_size, hash_tree, plan_tree_for,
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

/// The train and MU the unit runs when `package` is installed. A recipe that
/// chains several firmware packages starts each one from the build the
/// previous one installed, not from the unit's original build.
fn firmware_start(
    recipe: &vagflash_core::compat::Recipe,
    content: &Content,
    train: &str,
    mu: Option<&str>,
    package: &str,
) -> CommandResult<(String, Option<String>)> {
    let changed = || CommandError::new("firmware_job_changed");
    let base = vagflash_core::Train::parse(train)
        .map_err(|_| changed())?
        .base();
    let mut current = (train.to_owned(), mu.map(str::to_owned));
    for step in recipe
        .packages
        .iter()
        .filter(|p| p.kind == PackageKind::Firmware)
    {
        if step.id == package {
            return Ok(current);
        }
        if step.version == vagflash_core::compat::IMPORT_VERSION {
            return Err(changed());
        }
        let build = vagflash_core::Build::parse(step.version.trim()).ok_or_else(changed)?;
        let next = format!("{base}_{build}");
        let release = content
            .builds
            .iter()
            .find(|b| format!("{}_{}", b.train, b.code()).eq_ignore_ascii_case(&next))
            .ok_or_else(changed)?;
        current = (next, release.mu_version.clone());
    }
    Err(changed())
}

/// `sha256` is the archive's own hash. When it is the catalog's pinned hash
/// for the target, the archive is the original release byte for byte.
pub(crate) fn inspect_firmware(
    path: &Path,
    sha256: &str,
    record: &super::record::JobRecord,
    content: &Content,
    root: &Path,
    cancel: &AtomicBool,
) -> CommandResult<u64> {
    let pinned = firmware_digest(content, &record.firmware_target()?)
        .is_some_and(|digest| digest.eq_ignore_ascii_case(sha256));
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
            pinned,
        )
    })();
    let _ = fs::remove_dir_all(unpack);
    result
}

fn stock_name(name: &str, release: &str) -> bool {
    let name = name.to_ascii_uppercase();
    // https://mibvault.com/files/MST2%20-TechniSat%20Preh/Firmware/VW_PQ/EU
    if release.to_ascii_uppercase().starts_with("MST2_") {
        let compact: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
        if name.matches("MST2_").count() > 1
            || ["FIXPREP", "ALLFEC", "FECALL", "CPOFF", "CIDOFF"]
                .iter()
                .any(|marker| compact.contains(marker))
        {
            return false;
        }
    }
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

/// Harman releases ship files their manifest never lists: the `scriptPre` and
/// `scriptPost` tools (checked by a SHA-1 in the header instead), IOC images
/// for other platforms, `img_ver.txt`. K2161 has 15 of them. `pinned` allows
/// them, because then the whole archive matched the catalog's hash.
fn check_coverage(
    dir: &Path,
    report: &vagflash_verify::metainfo::VerifyReport,
    pinned: bool,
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
                if !pinned && !listed.contains(&path) {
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
    pinned: bool,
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
    if *target.prefix() == vagflash_core::Prefix::Mst2 {
        crate::manifest::validate_header(&metainfo, &target)?;
    }
    if !lists_train(&metainfo, &current)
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
            // K2161 says `HARMAN (HAD)`; the bracket names the Harman division.
            let vendor = vendor.split('(').next().unwrap_or(vendor);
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
    if let Some(expected) = vagflash_catalog::engine::listed_build(content, release)
        .and_then(|b| b.firmware.as_ref()?.metainfo_sha256.as_deref())
        && !expected.eq_ignore_ascii_case(&crate::manifest::digest(&bytes))
    {
        return Err(conflict());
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
    Ok(check_coverage(dir, &report, pinned)?.saturating_add(bytes.len() as u64))
}

/// Harman manifests list hardware variants (`FM2-H-N-EU-AU-MLE`) in `variant`,
/// which the app cannot know, so the brand token is compared only with
/// variants shaped like one (`AU57X`).
pub(crate) fn lists_train(metainfo: &Metainfo, current: &vagflash_core::Train) -> bool {
    use vagflash_core::Region;
    use vagflash_verify::{Check, Verdict};
    let brand = current.brand().map(vagflash_core::BrandVariant::as_str);
    // TechniSat lists numeric hardware variants (37201 in MST2_EU_SK_ZR_P0480T),
    // which are not brand tokens.
    let variant = brand.filter(|_| {
        metainfo.variants().iter().any(|v| {
            (2..=8).contains(&v.len())
                && v.bytes().all(|b| b.is_ascii_alphanumeric())
                && v.bytes().any(|b| b.is_ascii_alphabetic())
        })
    });
    // The archive may spell the market out instead of using the train token.
    // TechniSat manifests carry no SupportedTrains; their Release, which the
    // caller compares with the installed train, is the only train evidence.
    let matches = |region| {
        let found = metainfo.accepts(&vagflash_verify::Unit {
            train: current,
            variant,
            region,
        });
        found.verdict == Verdict::Accepted
            || (found.verdict == Verdict::Unknown && found.train == Check::NotListed)
    };
    let markets: &[&str] = match current.region() {
        Some(Region::Eu | Region::Er) => &["Europe", "EU", "ER", "ECE"],
        Some(Region::Us | Region::Nar) => &["North America", "US", "NAR", "USA"],
        _ => &[],
    };
    matches(current.region().map(Region::as_str)) || markets.iter().any(|m| matches(Some(m)))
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
        let mut firmware_package = None;
        let mut firmware_pinned = false;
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
                firmware_package = Some((package.id.as_str(), package.version.as_str()));
                // The hash checks below refuse any file that differs from these pins.
                firmware_pinned = package.files.iter().all(|f| f.sha256.is_some())
                    || (package.version == vagflash_core::compat::IMPORT_VERSION
                        && firmware_digest(content, &record.firmware_target()?).is_some());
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
                            && package.version == vagflash_core::compat::IMPORT_VERSION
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
        if let Some((id, version)) = firmware_package {
            let expected = if version == vagflash_core::compat::IMPORT_VERSION {
                record.plan.recipe.target_build.clone()
            } else {
                vagflash_core::Build::parse(version.trim())
            };
            let (train, mu) = firmware_start(
                &record.plan.recipe,
                content,
                &record.train_before,
                record.mu_before.as_deref(),
                id,
            )?;
            check_metainfo(
                dir,
                &train,
                mu.as_deref(),
                content,
                expected.as_ref(),
                None,
                firmware_pinned,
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
/// missing one. The exception is `System Volume Information` at the root:
/// Windows recreates it whenever it mounts the volume and keeps it open, so
/// no drive written on Windows is without it.
pub fn written_cleanly(report: &vagflash_elevate::JobReport) -> bool {
    let verify = &report.verify;
    verify.missing.is_empty()
        && verify.mismatched.is_empty()
        && verify
            .unexpected
            .iter()
            .all(|u| u.os_junk && u.path.eq_ignore_ascii_case("System Volume Information"))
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
                cluster_size: planned
                    .cluster_size
                    .unwrap_or_else(|| fitting_cluster_size(drive.size, 512)),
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
                "",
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
                        "",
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
                        "",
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

    // Header shape copied from the original MHI2_ER_AUG22_K2161_MU1421 archive:
    // hardware variants, two regions, vendor with a division, signature trailer.
    fn k2161_manifest() -> String {
        use sha1::Digest;
        let variants = [
            "FM2-H-N-EU-AU-MLE",
            "FM2-H-TNL-EU-AU-MLE",
            "FM2-H-ND-EU-AU-MLE",
            "FM2-H-TNDL-EU-AU-MLE",
            "FM2-P-N-EU-AU-MLE",
            "FM2-P-TNL-EU-AU-MLE",
            "FM2-P-ND-EU-AU-MLE",
            "FM2-P-TNDL-EU-AU-MLE",
            "FM2-H-N-RW-AU-MLE",
            "FM2-H-ND-RW-AU-MLE",
            "FM2-H-TNL-RW-AU-MLE",
            "FM2-H-TNDL-RW-AU-MLE",
            "FM2-P-N-RW-AU-MLE",
            "FM2-P-ND-RW-AU-MLE",
            "FM2-P-TNL-RW-AU-MLE",
            "FM2-P-TNDL-RW-AU-MLE",
        ];
        let trains = [
            "P1056", "S1056", "P1064", "S1064", "P2116", "S2116", "P2133", "S2133", "K2140",
            "S2140", "P2148", "S2148", "K2150", "K2152", "K2154", "K2155", "K2156", "S2156",
            "K2159", "K2161",
        ]
        .map(|b| format!("MHI2_ER_AUG22_{b}*"))
        .join(",");
        let mut head = String::from(
            "#####\r\n# This is the description file for the Software Update of Audi components\r\n#####\r\n\r\n[common]\r\nrelease = \"MHI2_ER_AUG22_K2161\"\r\nMUVersion = \"1421\"\r\nvendor = \"HARMAN (HAD)\"\r\n",
        );
        for (i, v) in variants.iter().enumerate() {
            let n = if i == 0 {
                String::new()
            } else {
                (i + 1).to_string()
            };
            head.push_str(&format!("variant{n} = \"{v}\"\r\n"));
        }
        head.push_str(&format!(
            "region = \"Europe\"\r\nregion2 = \"RoW\"\r\nMaxParallelDevices = \"2\"\r\nSupportedTrains = \"{trains}\"\r\n\r\n"
        ));
        let tail = "\r\n[File]\r\nFileName = \"app.bin\"\r\nFileSize = \"3\"\r\nCheckSum = \"a9993e364706816aba3e25717850c26c9cd0d89d\"\r\n";
        let hash = sha1::Sha1::digest(format!("{head}{tail}").as_bytes());
        let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        let mut text = format!("{head}MetafileChecksum = \"{hex}\"\r\n{tail}[Signature]\r\n");
        for i in 1..=8 {
            text.push_str(&format!("signature{i} = \"{}\"\r\n", "0f".repeat(16)));
        }
        text
    }

    // The header of the original MST2_EU_SK_ZR_P0480T archive (SHA-256 pinned
    // in the catalog), with one synthetic file entry.
    fn p0480t_manifest(release: &str, region: &str, variant: &str) -> String {
        use sha1::Digest;
        let mut head = format!(
            "[common]\r\nRelease = \"{release}\"\r\nMUVersion = \"0480\"\r\nVendor = \"TechniSat\"\r\nMaxParallelDevices = \"20\"\r\nExclusiveUpdate = \"inic\"\r\nTsdBuildNumber = \"1\"\r\nVariant = \"{variant}\"\r\n"
        );
        for (n, v) in [37202, 37204, 37205, 37206, 37207].iter().enumerate() {
            head.push_str(&format!("Variant{} = \"{v}\"\r\n", n + 2));
        }
        head.push_str(&format!(
            "Region = \"{region}\"\r\nRegion2 = \"RoW\"\r\nSkipFileCopyChecksum = \"false\"\r\nDelMmeBackups = \"true\"\r\nCheckAllUpdates = \"false\"\r\nCheckIfNotEqual = \"false\"\r\n"
        ));
        let tail = "\r\n[File]\r\nFileName = \"app.bin\"\r\nFileSize = \"3\"\r\nCheckSum = \"a9993e364706816aba3e25717850c26c9cd0d89d\"\r\n";
        let hash = sha1::Sha1::digest(format!("{head}{tail}").as_bytes());
        let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        format!("{head}MetafileChecksum = \"{hex}\"\r\n{tail}")
    }

    #[test]
    fn technisat_manifest_without_supported_trains_imports_for_its_own_train() {
        use super::super::{
            plan::{Goal, plan_for},
            record::JobRecord,
        };
        use std::io::Write;
        let mut content = vagflash_catalog::compile::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
        )
        .content;
        let reference = p0480t_manifest("MST2_EU_SK_ZR_P0480T", "Europe", "37201");
        let build = content
            .builds
            .iter_mut()
            .find(|b| b.train == "MST2_EU_SK_ZR" && b.code() == "P0480T")
            .unwrap();
        build.firmware.as_mut().unwrap().metainfo_sha256 =
            Some(crate::manifest::digest(reference.as_bytes()));
        let car = crate::garage::Car {
            id: "test".into(),
            name: "test".into(),
            brand: None,
            model: None,
            year: None,
            train: "MST2_EU_SK_ZR_P0478T".into(),
            mu_version: Some("MU0478".into()),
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
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("MST2_EU_SK_ZR_P0480T.zip");
        for (release, region, variant, expected) in [
            ("MST2_EU_SK_ZR_P0480T", "Europe", "37201", None),
            (
                "MST2_EU_SK_ZR_P0480T",
                "Europe",
                "17214",
                Some("firmware_conflict"),
            ),
            (
                "MST2_EU_VW_ZR_P0480T",
                "Europe",
                "37201",
                Some("firmware_conflict"),
            ),
            (
                "MST2_EU_SK_ZR_P0480T",
                "North America",
                "37201",
                Some("firmware_train"),
            ),
            (
                "MST2_EU_SK_ZR_P0480T",
                "Europe",
                "VW",
                Some("firmware_train"),
            ),
        ] {
            let manifest = p0480t_manifest(release, region, variant);
            let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
            for (name, data) in [
                ("MST2_EU_SK_ZR_P0480T/metainfo2.txt", manifest.as_bytes()),
                ("MST2_EU_SK_ZR_P0480T/app.bin", b"abc".as_slice()),
            ] {
                zip.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
            let result = inspect_firmware(
                &path,
                "",
                &record,
                &content,
                tmp.path(),
                &AtomicBool::new(false),
            );
            assert_eq!(
                result.as_ref().err().map(|e| e.code.as_str()),
                expected,
                "{release} {region} {variant}"
            );
        }
    }

    #[test]
    fn harman_manifest_accepts_listed_trains_whatever_the_hardware_variant() {
        let manifest = k2161_manifest();
        let metainfo = Metainfo::parse(&manifest);
        assert!(metainfo.valid_metafile_checksum(manifest.as_bytes()));
        let lists = |t: &str| lists_train(&metainfo, &vagflash_core::Train::parse(t).unwrap());
        for train in [
            "MHI2_ER_AUG22_S2116",
            "MHI2_ER_AUG22_P2116",
            "MHI2_ER_AUG22_K2156",
            "MHI2_ER_AUG22_K2161",
        ] {
            assert!(lists(train), "{train}");
        }
        assert!(!lists("MHI2_ER_AUG22_K3346"));
        assert!(!lists("MHI2_ER_AU57X_K2161"));
        assert!(!lists("MHI2_US_AUG22_S2116"));
        let brand = Metainfo::parse(&manifest.replace("FM2-H-N-EU-AU-MLE", "AU57X"));
        let brand_lists = |t: &str| lists_train(&brand, &vagflash_core::Train::parse(t).unwrap());
        assert!(!brand_lists("MHI2_ER_AUG22_S2116"));
    }

    #[test]
    #[ignore = "requires metainfo2.txt from the original K2161 archive in VAG_K2161_MANIFEST"]
    fn original_k2161_manifest_lists_s2116_p2116_and_k2156() {
        let path = std::path::PathBuf::from(std::env::var_os("VAG_K2161_MANIFEST").unwrap());
        let bytes = fs::read(path).unwrap();
        let metainfo = Metainfo::parse(&String::from_utf8_lossy(&bytes));
        assert!(metainfo.odd_lines().is_empty());
        assert!(metainfo.valid_metafile_checksum(&bytes));
        for train in [
            "MHI2_ER_AUG22_S2116",
            "MHI2_ER_AUG22_P2116",
            "MHI2_ER_AUG22_K2156",
        ] {
            assert!(
                lists_train(&metainfo, &vagflash_core::Train::parse(train).unwrap()),
                "{train}"
            );
        }
    }

    #[test]
    #[ignore = "requires the unpacked original K2161 tree in VAG_K2161_DIR"]
    fn original_k2161_tree_is_accepted_only_when_pinned() {
        let dir = std::path::PathBuf::from(std::env::var_os("VAG_K2161_DIR").unwrap());
        let metainfo = Metainfo::read(&dir.join("metainfo2.txt")).unwrap();
        let report = metainfo.verify(&dir);
        assert!(report.is_ok());
        let listed: std::collections::HashSet<_> =
            report.files.iter().map(|f| dir.join(&f.path)).collect();
        let mut unlisted = Vec::new();
        let mut folders = vec![dir.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path != dir.join("metainfo2.txt") && !listed.contains(&path) {
                    unlisted.push(path.strip_prefix(&dir).unwrap().to_owned());
                }
            }
        }
        assert_eq!(unlisted.len(), 15, "{unlisted:#?}");
        check_coverage(&dir, &report, true).unwrap();
        assert_eq!(
            check_coverage(&dir, &report, false).unwrap_err().code,
            "firmware_unlisted"
        );
    }

    #[test]
    fn original_k2161_header_imports_for_s2116() {
        use super::super::{
            plan::{Goal, plan_for},
            record::JobRecord,
        };
        use std::io::Write;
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
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp
            .path()
            .join("MHI2_ER_AUG22_K2161_MU1421 (A4-A5-Q5-Q7).zip");
        for (manifest, expected) in [
            (k2161_manifest(), None),
            (
                k2161_manifest().replace("HARMAN (HAD)", "Delphi"),
                Some("firmware_manifest_hash"),
            ),
        ] {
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
                "",
                &record,
                &content,
                tmp.path(),
                &AtomicBool::new(false),
            );
            assert_eq!(result.as_ref().err().map(|e| e.code.as_str()), expected);
        }
        let manifest = k2161_manifest();
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for (name, data) in [
            ("metainfo2.txt", manifest.as_bytes()),
            ("app.bin", b"abc".as_slice()),
            (
                "IOC/Main/21/default/V850app_MQB.bin",
                b"not listed".as_slice(),
            ),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
        let pin = firmware_digest(&content, "MHI2_ER_AUG22_K2161").unwrap();
        let inspect = |sha: &str| {
            inspect_firmware(
                &path,
                sha,
                &record,
                &content,
                tmp.path(),
                &AtomicBool::new(false),
            )
        };
        assert_eq!(inspect("").unwrap_err().code, "firmware_unlisted");
        assert_eq!(
            inspect(&"0".repeat(64)).unwrap_err().code,
            "firmware_unlisted"
        );
        inspect(&pin.to_ascii_uppercase()).unwrap();
    }

    #[test]
    fn each_chained_firmware_starts_from_the_build_before_it() {
        let content = vagflash_catalog::compile::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
        )
        .content;
        let package = |id: &str, version: &str| {
            serde_json::json!({
                "id": id, "kind": "firmware", "version": version, "reason": "goal",
                "files": [], "medium": {"role": "firmware", "filesystem": "fat32", "mode": "format"}
            })
        };
        let recipe: vagflash_core::compat::Recipe = serde_json::from_value(serde_json::json!({
            "packages": [package("a", "P0249T"), package("b", "P0252T"), package("c", "P0253T")],
            "procedures": [],
            "warnings": []
        }))
        .unwrap();
        let start = |id| {
            firmware_start(
                &recipe,
                &content,
                "MST2_EU_VW_ZR_P0245T",
                Some("MU0245"),
                id,
            )
        };
        assert_eq!(
            start("a").unwrap(),
            ("MST2_EU_VW_ZR_P0245T".into(), Some("MU0245".into()))
        );
        assert_eq!(
            start("b").unwrap(),
            ("MST2_EU_VW_ZR_P0249T".into(), Some("MU0249".into()))
        );
        assert_eq!(
            start("c").unwrap(),
            ("MST2_EU_VW_ZR_P0252T".into(), Some("MU0252".into()))
        );
        assert_eq!(start("missing").unwrap_err().code, "firmware_job_changed");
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
            let result = check_metainfo(
                tmp.path(),
                installed,
                None,
                &content,
                target.build(),
                None,
                false,
            );
            assert_eq!(result.unwrap_err().code, code, "{installed} to {release}");
        }
    }

    #[test]
    fn revisions_and_modified_archives_are_not_stock() {
        let mst = "MST2_EU_VW_PQ_P0480T";
        for name in [
            "00-00_FIX_PREP_MST2_EU_VW_PQ_P0480T.zip",
            "MST2_EU_VW_PQ_P0480T_allFEC_CPoff.7z",
            "MST2_EU_VW_PQ_P0480T_FEC_ALL_CID_OFF_CP_OFF.7z",
            "MST2_EU_VW_PQ_P0480T_MST2_EU_VW_ZR_P0480T.zip",
        ] {
            assert!(!stock_name(name, mst), "{name}");
        }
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
    fn system_volume_information_at_the_root_is_tolerated() {
        use vagflash_media::{Unexpected, VerifyReport};
        let with = |path: &str| vagflash_elevate::JobReport {
            verify: VerifyReport {
                unexpected: vec![Unexpected {
                    path: path.into(),
                    is_dir: true,
                    os_junk: true,
                }],
                ..VerifyReport::default()
            },
            ..vagflash_elevate::JobReport::default()
        };
        assert!(written_cleanly(&with("System Volume Information")));
        assert!(!written_cleanly(&with("Toolbox/System Volume Information")));
        assert!(!written_cleanly(&with(".Spotlight-V100")));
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

    fn gracenote_marks(version: &str) -> Vec<ContentMark> {
        let content = vagflash_catalog::compile::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
        )
        .content;
        let id = format!("mhi2_gracenote2_eu_{version}");
        content
            .packages
            .into_iter()
            .find(|p| p.id == id)
            .unwrap()
            .identity
    }

    #[test]
    fn gracenote_releases_are_told_apart_by_their_own_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // The two files as they are in the v25 archive.
        fs::create_dir_all(root.join("Gracenote2/Database/0/default")).unwrap();
        fs::create_dir_all(root.join("Gracenote2/Version/0/default")).unwrap();
        fs::write(
            root.join("Gracenote2/Database/0/default/rev.txt"),
            "Revision gdb-EU-0010-1.1.1.3392-20241019 GNSDK4Auto.\n",
        )
        .unwrap();
        fs::write(
            root.join("Gracenote2/Version/0/default/gracenote.json"),
            "{\n\t\"gracenote\":{\n\t\t\"version\":25,\n\t\t\"sparePartNumber\":\"V03959800GL\",\n\t}\n}\n",
        )
        .unwrap();
        check_identity(root, &gracenote_marks("v25")).unwrap();
        for other in ["v24", "v26"] {
            let marks = gracenote_marks(other);
            assert_eq!(marks.len(), 2, "{other}");
            assert_eq!(
                check_identity(root, &marks).unwrap_err().code,
                "archive_wrong_release",
                "{other}"
            );
        }
        fs::remove_file(root.join("Gracenote2/Version/0/default/gracenote.json")).unwrap();
        assert!(check_identity(root, &gracenote_marks("v25")).is_err());
    }

    #[test]
    fn gracenote_v26_is_found_inside_its_wrapping_folder() {
        let dir = tempfile::tempdir().unwrap();
        // v26 puts everything under one folder named after the archive;
        // v24 and v25 start at the archive root.
        let top = dir
            .path()
            .join("GN2_gdb-EU-v26-EU-0010-1.1.1.3664-20251025_V03959800GM");
        fs::create_dir_all(top.join("Gracenote2/Database/0/default")).unwrap();
        fs::create_dir_all(top.join("Gracenote2/Version/0/default")).unwrap();
        fs::write(top.join("metainfo2.txt"), "[common]\n").unwrap();
        fs::write(
            top.join("Gracenote2/Database/0/default/rev.txt"),
            "Revision gdb-EU-0010-1.1.1.3664-20251025 GNSDK4Auto.\n",
        )
        .unwrap();
        fs::write(
            top.join("Gracenote2/Version/0/default/gracenote.json"),
            "{\n\t\"gracenote\":{\n\t\t\"version\":26,\n\t\t\"sparePartNumber\":\"V03959800GM\",\n\t}\n}\n",
        )
        .unwrap();
        check_identity(dir.path(), &gracenote_marks("v26")).unwrap();
        assert_eq!(
            check_identity(dir.path(), &gracenote_marks("v25"))
                .unwrap_err()
                .code,
            "archive_wrong_release"
        );
        let folder = unpack_root(dir.path(), Some("*")).unwrap();
        assert!(folder.join("metainfo2.txt").is_file());
    }

    #[test]
    #[ignore = "requires an original Gracenote archive in VAG_GRACENOTE_ZIP and its version (v24, v25, v26) in VAG_GRACENOTE_VERSION"]
    fn original_gracenote_archive_matches_its_catalog_marks() {
        let path = std::path::PathBuf::from(std::env::var_os("VAG_GRACENOTE_ZIP").unwrap());
        let version = std::env::var("VAG_GRACENOTE_VERSION").unwrap();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let root = tempfile::tempdir().unwrap();
        crate::prepare::fetch::preflight(
            root.path(),
            &path,
            &name,
            &"0".repeat(64),
            &gracenote_marks(&version),
            |_| false,
        )
        .unwrap();
        let other = if version == "v24" { "v25" } else { "v24" };
        assert_eq!(
            crate::prepare::fetch::preflight(
                root.path(),
                &path,
                &name,
                &"1".repeat(64),
                &gracenote_marks(other),
                |_| false,
            )
            .unwrap_err()
            .code,
            "archive_wrong_release"
        );
    }

    #[test]
    #[ignore = "requires the original activator ZIP from MIB Vault in VAG_CONGO_ZIP"]
    fn original_congo_activator_matches_its_catalog_entry() {
        let path = std::path::PathBuf::from(std::env::var_os("VAG_CONGO_ZIP").unwrap());
        let content = vagflash_catalog::compile::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
        )
        .content;
        let package = content
            .packages
            .iter()
            .find(|p| p.id == "congo_activator")
            .unwrap();
        let file = &package.files[0];
        let name = path.file_name().unwrap().to_str().unwrap();
        assert!(vagflash_fetch::import::name_matches(&file.name, name));
        let digest =
            vagflash_verify::package::sha256_file(&path, &AtomicBool::new(false), &mut |_| {})
                .unwrap();
        assert_eq!(Some(digest.as_str()), file.sha256.as_deref());

        let dir = tempfile::tempdir().unwrap();
        let src = ArchiveSource::from_files(&[(name, path.as_path())]).unwrap();
        archive::extract(&src, dir.path(), &mut |_| {}, &AtomicBool::new(false)).unwrap();
        let root = unpack_root(dir.path(), file.unpack_root.as_deref()).unwrap();
        let expected: Vec<_> = package
            .expect
            .iter()
            .map(|e| (package.id.as_str(), e.as_str()))
            .collect();
        check_expected(&root, &expected).unwrap();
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
