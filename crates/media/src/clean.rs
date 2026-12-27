use std::collections::BTreeMap;

use crate::block::BlockDevice;
use crate::error::MediaError;
use crate::fat::{Volume, VolumeDir, open_volume, open_volume_recounted};
use crate::manifest::Manifest;
use crate::mbr::{Partition, read_partition};
use crate::verify::{Kept, VerifyReport, is_os_junk, verify_with_kept};
use crate::writer::{PlannedEntry, TreePlan, check_name, write_tree};

/// What the user confirmed about an existing volume before a clean-mode job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeIdentity {
    pub label: String,
    /// Partition size in bytes.
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanStage {
    Write,
    Verify,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanReport {
    /// Paths deleted, as they were spelled on the volume.
    pub removed: Vec<String>,
    pub manifest: Manifest,
    /// Entries that were on the volume and are not part of the job count as
    /// expected; a missing or resized one is reported.
    pub verify: VerifyReport,
}

/// Reads the label and size of the FAT32 volume on the device, for the user
/// to confirm before a clean-mode job.
pub fn read_identity<D: BlockDevice>(mut device: D) -> Result<VolumeIdentity, MediaError> {
    let partition = read_partition(&mut device)?;
    let volume = open_volume(&mut device, &partition)?;
    identity(&volume, &partition)
}

fn identity<D: BlockDevice>(
    volume: &Volume<D>,
    partition: &Partition,
) -> Result<VolumeIdentity, MediaError> {
    // Windows and macOS show the root directory label and only fall back to
    // the boot sector copy when there is none.
    let label = match volume.read_volume_label_from_root_dir()? {
        Some(label) => label,
        None => volume.volume_label(),
    };
    Ok(VolumeIdentity {
        label,
        size: partition.len(),
    })
}

/// Updates an existing FAT32 volume without reformatting it: deletes the
/// listed paths (directories with their contents) and whatever operating
/// systems left on the card, writes the planned tree and verifies the
/// result. Everything else on the volume is left alone.
///
/// Nothing is changed if the volume is not the confirmed one, a listed path
/// is invalid, or the tree would land on an entry the job does not remove.
pub fn clean_volume<D: BlockDevice>(
    mut device: D,
    expected: &VolumeIdentity,
    remove: &[String],
    plan: &TreePlan,
    mut progress: impl FnMut(CleanStage, u64, u64),
) -> Result<CleanReport, MediaError> {
    for path in remove {
        check_remove_path(path)?;
    }
    let partition = read_partition(&mut device)?;
    let volume = open_volume_recounted(&mut device, &partition)?;
    let actual = identity(&volume, &partition)?;
    if actual != *expected {
        return Err(MediaError::VolumeMismatch {
            expected_label: expected.label.clone(),
            expected_size: expected.size,
            actual_label: actual.label,
            actual_size: actual.size,
        });
    }

    let mut existing = BTreeMap::new();
    snapshot(volume.root_dir(), "", &mut existing)?;
    let (targets, kept) = split(&existing, remove);
    check_plan(plan, &kept)?;
    check_space(&volume, &existing, &targets, &kept, plan)?;

    for path in &targets {
        remove_all(&volume.root_dir(), path, existing[path] == Kept::Dir)?;
    }
    let manifest = write_tree(&volume, plan, |done, total| {
        progress(CleanStage::Write, done, total)
    })?;
    let verify = verify_with_kept(&volume, &manifest, &kept, |done, total| {
        progress(CleanStage::Verify, done, total)
    })?;
    volume.unmount()?;
    Ok(CleanReport {
        removed: targets,
        manifest,
        verify,
    })
}

fn check_remove_path(path: &str) -> Result<(), MediaError> {
    for part in path.split('/') {
        check_name(part).map_err(|reason| MediaError::InvalidRemovePath {
            path: path.to_owned(),
            reason,
        })?;
    }
    Ok(())
}

fn snapshot<D: BlockDevice>(
    dir: VolumeDir<'_, D>,
    prefix: &str,
    out: &mut BTreeMap<String, Kept>,
) -> Result<(), MediaError> {
    for entry in dir.iter() {
        let entry = entry?;
        let name = entry.file_name();
        if name == "." || name == ".." {
            continue;
        }
        let path = join(prefix, &name);
        if entry.is_dir() {
            out.insert(path.clone(), Kept::Dir);
            snapshot(entry.to_dir(), &path, out)?;
        } else {
            out.insert(path, Kept::File { size: entry.len() });
        }
    }
    Ok(())
}

// FAT looks names up without regard to letter case, so the job's paths match
// the volume's the same way.
fn fold(path: &str) -> String {
    path.to_uppercase()
}

fn is_within(path: &str, ancestor: &str) -> bool {
    path == ancestor
        || path
            .strip_prefix(ancestor)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Splits the volume's entries into the topmost ones to delete and the ones
/// that stay. Files the OS left behind (`.fseventsd`, `._` files, `System
/// Volume Information`) go too: any card that was once in a computer has
/// them, and the read-back counts them as a failed write.
fn split(
    existing: &BTreeMap<String, Kept>,
    remove: &[String],
) -> (Vec<String>, BTreeMap<String, Kept>) {
    let remove: Vec<String> = remove.iter().map(|p| fold(p)).collect();
    let mut targets: Vec<String> = Vec::new();
    let mut kept = BTreeMap::new();
    // Sorted keys put every entry after its parent, so a deleted folder is
    // already in `targets` when its contents come up.
    for (path, kind) in existing {
        let folded = fold(path);
        if targets.iter().any(|t| is_within(&folded, &fold(t))) {
            continue;
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        if is_os_junk(name) || remove.iter().any(|r| is_within(&folded, r)) {
            targets.push(path.clone());
        } else {
            kept.insert(path.clone(), *kind);
        }
    }
    (targets, kept)
}

/// Refuses a plan that would write over or into an entry the job keeps,
/// except into a kept directory of exactly the same name.
fn check_plan(plan: &TreePlan, kept: &BTreeMap<String, Kept>) -> Result<(), MediaError> {
    let folded: BTreeMap<String, (&str, Kept)> = kept
        .iter()
        .map(|(path, kind)| (fold(path), (path.as_str(), *kind)))
        .collect();
    for (path, is_dir) in plan.paths() {
        let Some(&(existing, kind)) = folded.get(&fold(path)) else {
            continue;
        };
        if !(is_dir && kind == Kept::Dir && existing == path) {
            return Err(MediaError::Occupied {
                path: path.to_owned(),
                existing: existing.to_owned(),
            });
        }
    }
    Ok(())
}

/// Refuses a job that would not fit once the removals are done. Deleting the
/// old maps and running out of room halfway through the new ones would leave
/// the card with neither.
fn check_space<D: BlockDevice>(
    volume: &Volume<D>,
    existing: &BTreeMap<String, Kept>,
    targets: &[String],
    kept: &BTreeMap<String, Kept>,
    plan: &TreePlan,
) -> Result<(), MediaError> {
    let cluster = u64::from(volume.cluster_size());
    let clusters = |bytes: u64| bytes.div_ceil(cluster);
    // Only file data counts as freed; directory clusters are left out so the
    // estimate errs on the side of refusing.
    let freed: u64 = existing
        .iter()
        .filter(|(path, _)| targets.iter().any(|t| is_within(path, t)))
        .map(|(_, kind)| match kind {
            Kept::File { size } => clusters(*size),
            Kept::Dir => 0,
        })
        .sum();
    let free = u64::from(volume.stats()?.free_clusters()) + freed;

    let folded: BTreeMap<String, Kept> = kept.iter().map(|(p, k)| (fold(p), *k)).collect();
    let needed = needed_clusters(plan, cluster, |dir| folded.contains_key(&fold(dir)));
    if needed > free {
        return Err(MediaError::VolumeFull {
            needed: needed * cluster,
            available: free * cluster,
        });
    }
    Ok(())
}

/// Clusters `plan` takes on a volume, directories included. `exists` says
/// which directories are already there.
pub(crate) fn needed_clusters(plan: &TreePlan, cluster: u64, exists: impl Fn(&str) -> bool) -> u64 {
    let clusters = |bytes: u64| bytes.div_ceil(cluster);
    // Each long name takes one 32-byte entry per 13 UTF-16 units plus the
    // short entry.
    let entry_bytes = |path: &str| {
        let name = path.rsplit('/').next().unwrap_or(path);
        32 * (1 + (name.encode_utf16().count() as u64).div_ceil(13))
    };
    let parent = |path: &str| path.rsplit_once('/').map_or("", |(p, _)| p).to_owned();
    let mut listing: BTreeMap<String, u64> = BTreeMap::new();
    let mut needed = 0u64;
    for entry in plan.entries() {
        let path = match entry {
            PlannedEntry::Dir { path } => path,
            PlannedEntry::File { path, size, .. } => {
                needed += clusters(*size);
                path
            }
        };
        *listing.entry(parent(path)).or_default() += entry_bytes(path);
    }
    for (dir, bytes) in &listing {
        if dir.is_empty() || exists(dir) {
            // An existing directory may have to grow by this much.
            needed += clusters(*bytes);
        } else {
            // A new directory also holds its "." and ".." entries.
            needed += clusters(bytes + 64).max(1);
        }
    }
    for entry in plan.entries() {
        if let PlannedEntry::Dir { path } = entry
            && !listing.contains_key(path)
            && !exists(path)
        {
            needed += 1;
        }
    }
    needed
}

fn remove_all<D: BlockDevice>(
    root: &VolumeDir<'_, D>,
    path: &str,
    is_dir: bool,
) -> Result<(), MediaError> {
    if is_dir {
        let mut children = Vec::new();
        for entry in root.open_dir(path)?.iter() {
            let entry = entry?;
            let name = entry.file_name();
            if name != "." && name != ".." {
                children.push((name, entry.is_dir()));
            }
        }
        for (name, is_dir) in children {
            remove_all(root, &join(path, &name), is_dir)?;
        }
    }
    root.remove(path)?;
    Ok(())
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::{ImageFile, MemoryDevice};
    use crate::fat::tests::{extract_partition, fsck};
    use crate::fat::{FormatOptions, VolumeLabel, format_fat32};
    use crate::mbr::write_partition_table;
    use crate::verify::{Mismatch, MismatchKind, Unexpected};
    use crate::writer::plan_tree;
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    use std::path::Path;

    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;

    fn card<D: BlockDevice>(device: &mut D, cluster_size: u32) -> Partition {
        let partition = write_partition_table(device, [5, 6, 7, 8]).unwrap();
        let mut options = FormatOptions::new(VolumeLabel::new("VW_MAP").unwrap(), 42);
        options.cluster_size = cluster_size;
        format_fat32(&mut *device, &partition, &options).unwrap();
        partition
    }

    /// A map card as the dealer left it: the map data the job replaces, plus
    /// files the job knows nothing about.
    fn populate<D: BlockDevice>(device: &mut D, partition: &Partition) {
        let volume = open_volume(device, partition).unwrap();
        let root = volume.root_dir();
        let files: &[(&str, &[u8])] = &[
            ("Navigation/Data/old_map.dat", &[0x11; 50_000]),
            ("Navigation/Data/sub/region.idx", b"region"),
            ("Navigation/version.txt", b"old"),
            ("metainfo2.txt", b"[common]\nold\n"),
            ("Personal/notes.txt", b"keep me"),
            (
                "Personal/very long name of a personal file.bin",
                &[0x22; 9_000],
            ),
            ("Navigation/Keep/user.cfg", b"user settings"),
            ("Readme.TXT", b"mixed case"),
        ];
        for dir in [
            "Navigation",
            "Navigation/Data",
            "Navigation/Data/sub",
            "Navigation/Keep",
            "Personal",
            "Personal/Empty",
        ] {
            root.create_dir(dir).unwrap();
        }
        for (path, data) in files {
            root.create_file(path).unwrap().write_all(data).unwrap();
        }
        drop(root);
        volume.unmount().unwrap();
    }

    fn put(root: &Path, path: &str, data: &[u8]) {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, data).unwrap();
    }

    fn new_maps(staging: &Path) {
        put(staging, "Navigation/Data/new_map.dat", &[0x33; 80_000]);
        put(staging, "Navigation/version.txt", b"new");
        put(staging, "metainfo2.txt", b"[common]\nnew\n");
    }

    fn remove_list() -> Vec<String> {
        // Different letter case on purpose: FAT matches names regardless of it.
        ["NAVIGATION/data", "Navigation/version.txt", "metainfo2.txt"]
            .map(String::from)
            .to_vec()
    }

    /// Every entry with its file hash, for before/after comparison.
    fn contents<D: BlockDevice>(
        device: &mut D,
        partition: &Partition,
    ) -> BTreeMap<String, Option<[u8; 32]>> {
        fn walk<D: BlockDevice>(
            dir: VolumeDir<'_, D>,
            prefix: &str,
            out: &mut BTreeMap<String, Option<[u8; 32]>>,
        ) {
            for entry in dir.iter() {
                let entry = entry.unwrap();
                let name = entry.file_name();
                if name == "." || name == ".." {
                    continue;
                }
                let path = join(prefix, &name);
                if entry.is_dir() {
                    out.insert(path.clone(), None);
                    walk(entry.to_dir(), &path, out);
                } else {
                    let mut data = Vec::new();
                    entry.to_file().read_to_end(&mut data).unwrap();
                    out.insert(path, Some(Sha256::digest(&data).into()));
                }
            }
        }
        let volume = open_volume(device, partition).unwrap();
        let mut out = BTreeMap::new();
        walk(volume.root_dir(), "", &mut out);
        out
    }

    fn setup() -> (MemoryDevice, Partition, tempfile::TempDir, TreePlan) {
        let mut device = MemoryDevice::new(4 * GIB, 512).unwrap();
        let partition = card(&mut device, 32 * 1024);
        populate(&mut device, &partition);
        let staging = tempfile::tempdir().unwrap();
        new_maps(staging.path());
        let plan = plan_tree(staging.path()).unwrap();
        (device, partition, staging, plan)
    }

    fn confirmed(partition: &Partition) -> VolumeIdentity {
        VolumeIdentity {
            label: "VW_MAP".into(),
            size: partition.len(),
        }
    }

    #[test]
    fn identity_is_the_label_and_partition_size() {
        let (mut device, partition, _staging, _plan) = setup();
        assert_eq!(read_identity(&mut device).unwrap(), confirmed(&partition));
    }

    #[test]
    fn files_outside_the_job_survive_untouched() {
        let (mut device, partition, _staging, plan) = setup();
        let before = contents(&mut device, &partition);
        let mut stages = Vec::new();
        let report = clean_volume(
            &mut device,
            &confirmed(&partition),
            &remove_list(),
            &plan,
            |stage, done, total| stages.push((stage, done, total)),
        )
        .unwrap();

        assert!(report.verify.is_clean(), "{:?}", report.verify);
        assert_eq!(
            report.removed,
            ["Navigation/Data", "Navigation/version.txt", "metainfo2.txt"]
        );
        let total = plan.total_bytes();
        assert_eq!(stages.first(), Some(&(CleanStage::Write, 0, total)));
        assert!(stages.contains(&(CleanStage::Write, total, total)));
        assert_eq!(stages.last(), Some(&(CleanStage::Verify, total, total)));

        let after = contents(&mut device, &partition);
        for (path, hash) in &before {
            let replaced = path.starts_with("Navigation/Data")
                || path == "Navigation/version.txt"
                || path == "metainfo2.txt";
            if !replaced {
                assert_eq!(after.get(path), Some(hash), "{path} changed");
            }
        }
        assert!(!after.contains_key("Navigation/Data/old_map.dat"));
        assert!(!after.contains_key("Navigation/Data/sub"));
        assert_eq!(
            after["Navigation/version.txt"],
            Some(Sha256::digest(b"new").into())
        );
        assert!(after.contains_key("Navigation/Data/new_map.dat"));
        assert_eq!(after.len(), before.len() - 3 + 1);
    }

    #[test]
    fn cleaned_image_passes_the_system_fat_checker() {
        let dir = tempfile::tempdir().unwrap();
        let image_path = dir.path().join("card.img");
        let mut image = ImageFile::create(&image_path, 512 * MIB, 512).unwrap();
        let partition = card(&mut image, 4096);
        populate(&mut image, &partition);
        let staging = dir.path().join("staging");
        new_maps(&staging);
        let plan = plan_tree(&staging).unwrap();
        let report = clean_volume(
            &mut image,
            &confirmed(&partition),
            &remove_list(),
            &plan,
            |_, _, _| {},
        )
        .unwrap();
        assert!(report.verify.is_clean(), "{:?}", report.verify);
        drop(image);
        let volume = dir.path().join("volume.img");
        extract_partition(&image_path, &partition, &volume);
        let ran = fsck(&volume);
        if cfg!(target_os = "macos") {
            assert!(ran > 0, "fsck_msdos not found");
        }
    }

    #[test]
    fn a_different_volume_is_refused_untouched() {
        let (mut device, partition, _staging, plan) = setup();
        let before = contents(&mut device, &partition);
        let wrong = [
            VolumeIdentity {
                label: "OTHER".into(),
                size: partition.len(),
            },
            VolumeIdentity {
                label: "VW_MAP".into(),
                size: partition.len() - MIB,
            },
        ];
        for expected in wrong {
            let err = clean_volume(&mut device, &expected, &remove_list(), &plan, |_, _, _| {})
                .unwrap_err();
            assert!(matches!(err, MediaError::VolumeMismatch { .. }), "{err}");
        }
        assert_eq!(contents(&mut device, &partition), before);
    }

    #[test]
    fn not_fat32_is_refused() {
        let staging = tempfile::tempdir().unwrap();
        new_maps(staging.path());
        let plan = plan_tree(staging.path()).unwrap();

        let mut blank = MemoryDevice::new(64 * MIB, 512).unwrap();
        let identity = VolumeIdentity {
            label: "VW_MAP".into(),
            size: 63 * MIB,
        };
        let err = clean_volume(&mut blank, &identity, &[], &plan, |_, _, _| {}).unwrap_err();
        assert!(matches!(err, MediaError::NoPartition), "{err}");

        let mut fat16 = MemoryDevice::new(64 * MIB, 512).unwrap();
        let partition = write_partition_table(&mut fat16, [1, 2, 3, 4]).unwrap();
        let range = crate::aligned::DeviceRange::new(
            crate::aligned::Aligned::new(&mut fat16),
            partition.offset(),
            partition.len(),
        )
        .unwrap();
        fatfs::format_volume(
            &mut fatfs::StdIoWrapper::new(range),
            fatfs::FormatVolumeOptions::new().fat_type(fatfs::FatType::Fat16),
        )
        .unwrap();
        let err = clean_volume(&mut fat16, &identity, &[], &plan, |_, _, _| {}).unwrap_err();
        assert!(matches!(err, MediaError::NotFat32), "{err}");
    }

    #[test]
    fn writing_over_a_kept_entry_is_refused_untouched() {
        let (mut device, partition, _staging, _plan) = setup();
        let before = contents(&mut device, &partition);
        let cases: &[(&str, &str)] = &[
            // Would overwrite a file the job does not list for removal.
            ("Personal/notes.txt", "Personal/notes.txt"),
            // Same directory in other letter case: the manifest would not match.
            ("PERSONAL/new.txt", "Personal"),
            // A file where a kept directory is.
            ("Personal/Empty", "Personal/Empty"),
        ];
        for (path, existing) in cases {
            let staging = tempfile::tempdir().unwrap();
            put(staging.path(), path, b"x");
            let plan = plan_tree(staging.path()).unwrap();
            let err = clean_volume(
                &mut device,
                &confirmed(&partition),
                &remove_list(),
                &plan,
                |_, _, _| {},
            )
            .unwrap_err();
            match err {
                MediaError::Occupied { existing: e, .. } => assert_eq!(e, *existing, "{path}"),
                other => panic!("{path}: {other}"),
            }
        }
        assert_eq!(contents(&mut device, &partition), before);
    }

    #[test]
    fn a_job_that_does_not_fit_leaves_the_old_maps_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let mut image = ImageFile::create(&dir.path().join("card.img"), 512 * MIB, 512).unwrap();
        let partition = card(&mut image, 4096);
        populate(&mut image, &partition);
        let before = contents(&mut image, &partition);
        let free = {
            let volume = open_volume(&mut image, &partition).unwrap();
            u64::from(volume.stats().unwrap().free_clusters()) * 4096
        };

        // More than is free even after the old maps are gone.
        let staging = dir.path().join("staging");
        put(&staging, "Navigation/version.txt", b"new");
        let big = std::fs::File::create(staging.join("Navigation/Data.bin")).unwrap();
        big.set_len(free + MIB).unwrap();
        drop(big);
        let plan = plan_tree(&staging).unwrap();
        let err = clean_volume(
            &mut image,
            &confirmed(&partition),
            &remove_list(),
            &plan,
            |_, _, _| {},
        )
        .unwrap_err();
        assert!(matches!(err, MediaError::VolumeFull { .. }), "{err}");
        assert_eq!(contents(&mut image, &partition), before);
    }

    #[test]
    fn a_wrong_free_space_count_on_the_card_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let mut image = ImageFile::create(&dir.path().join("card.img"), 512 * MIB, 512).unwrap();
        let partition = card(&mut image, 4096);
        populate(&mut image, &partition);
        let staging = dir.path().join("staging");
        put(&staging, "Navigation/version.txt", b"new");
        let plan = plan_tree(&staging).unwrap();
        // The sector after the boot sector, where the count is kept.
        let set_count = |image: &mut ImageFile, count: u32| {
            let at = partition.offset() + 512;
            let mut sector = [0u8; 512];
            image.read_at(at, &mut sector).unwrap();
            sector[488..492].copy_from_slice(&count.to_le_bytes());
            image.write_at(at, &sector).unwrap();
        };
        set_count(&mut image, 0);
        clean_volume(
            &mut image,
            &confirmed(&partition),
            &remove_list(),
            &plan,
            |_, _, _| {},
        )
        .unwrap();

        let big = std::fs::File::create(staging.join("Navigation/Data.bin")).unwrap();
        big.set_len(600 * MIB).unwrap();
        drop(big);
        let plan = plan_tree(&staging).unwrap();
        let before = contents(&mut image, &partition);
        set_count(&mut image, 130_000);
        let err = clean_volume(
            &mut image,
            &confirmed(&partition),
            &remove_list(),
            &plan,
            |_, _, _| {},
        )
        .unwrap_err();
        assert!(matches!(err, MediaError::VolumeFull { .. }), "{err}");
        assert_eq!(contents(&mut image, &partition), before);
    }

    #[test]
    fn invalid_remove_paths_are_refused_untouched() {
        let (mut device, partition, _staging, plan) = setup();
        let before = contents(&mut device, &partition);
        for path in [
            "",
            "/Navigation",
            "Navigation/",
            "Navigation/../Personal",
            "a\\b",
        ] {
            let err = clean_volume(
                &mut device,
                &confirmed(&partition),
                &[path.to_owned()],
                &plan,
                |_, _, _| {},
            )
            .unwrap_err();
            assert!(
                matches!(err, MediaError::InvalidRemovePath { .. }),
                "{path:?}: {err}"
            );
        }
        assert_eq!(contents(&mut device, &partition), before);
    }

    #[test]
    fn junk_from_earlier_computers_is_removed_before_the_read_back() {
        let (mut device, partition, _staging, plan) = setup();
        {
            let volume = open_volume(&mut device, &partition).unwrap();
            let root = volume.root_dir();
            for dir in [
                ".fseventsd",
                ".Spotlight-V100",
                ".Spotlight-V100/Store-V2",
                "System Volume Information",
            ] {
                root.create_dir(dir).unwrap();
            }
            for file in [
                ".fseventsd/fseventsd-uuid",
                ".Spotlight-V100/Store-V2/store.db",
                "System Volume Information/IndexerVolumeGuid",
                "Personal/._notes.txt",
                "Personal/.DS_Store",
            ] {
                root.create_file(file).unwrap().write_all(b"x").unwrap();
            }
            drop(root);
            volume.unmount().unwrap();
        }
        let report = clean_volume(
            &mut device,
            &confirmed(&partition),
            &remove_list(),
            &plan,
            |_, _, _| {},
        )
        .unwrap();
        assert!(report.verify.is_clean(), "{:?}", report.verify);
        assert_eq!(
            report.removed,
            [
                ".Spotlight-V100",
                ".fseventsd",
                "Navigation/Data",
                "Navigation/version.txt",
                "Personal/.DS_Store",
                "Personal/._notes.txt",
                "System Volume Information",
                "metainfo2.txt"
            ]
        );
        let after = contents(&mut device, &partition);
        assert!(after.contains_key("Personal/notes.txt"));
        assert!(!after.keys().any(|p| p.contains("Spotlight")));
    }

    #[test]
    fn absent_remove_paths_are_skipped() {
        let (mut device, partition, _staging, plan) = setup();
        let mut remove = remove_list();
        remove.push("Navigation/Data/sub".into());
        remove.push("NotThere/file.bin".into());
        let report = clean_volume(
            &mut device,
            &confirmed(&partition),
            &remove,
            &plan,
            |_, _, _| {},
        )
        .unwrap();
        assert_eq!(
            report.removed,
            ["Navigation/Data", "Navigation/version.txt", "metainfo2.txt"]
        );
        assert!(report.verify.is_clean(), "{:?}", report.verify);
    }

    #[test]
    fn verification_reports_lost_or_resized_kept_entries_and_junk() {
        let (mut device, partition, _staging, _plan) = setup();
        let mut existing = BTreeMap::new();
        {
            let volume = open_volume(&mut device, &partition).unwrap();
            snapshot(volume.root_dir(), "", &mut existing).unwrap();
            let root = volume.root_dir();
            root.remove("Personal/notes.txt").unwrap();
            let mut cfg = root.open_file("Navigation/Keep/user.cfg").unwrap();
            cfg.truncate().unwrap();
            cfg.write_all(b"!").unwrap();
            drop(cfg);
            root.create_file("Personal/.DS_Store").unwrap();
            drop(root);
            volume.unmount().unwrap();
        }
        // Junk the volume already had stays a finding even though it is kept.
        existing.insert("Personal/.DS_Store".into(), Kept::File { size: 0 });

        let volume = open_volume(&mut device, &partition).unwrap();
        let report = verify_with_kept(&volume, &Manifest::default(), &existing, |_, _| {}).unwrap();
        assert_eq!(report.missing, ["Personal/notes.txt"]);
        assert_eq!(
            report.mismatched,
            [Mismatch {
                path: "Navigation/Keep/user.cfg".into(),
                problem: MismatchKind::Size {
                    expected: 13,
                    actual: 1
                }
            }]
        );
        assert_eq!(
            report.unexpected,
            [Unexpected {
                path: "Personal/.DS_Store".into(),
                is_dir: false,
                os_junk: true
            }]
        );
    }
}
