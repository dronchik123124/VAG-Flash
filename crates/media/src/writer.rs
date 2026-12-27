use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::block::BlockDevice;
use crate::error::{MediaError, NameError};
use crate::fat::Volume;
use crate::manifest::{EntryKind, Manifest, ManifestEntry};

/// FAT32 stores file sizes in 32 bits.
pub const MAX_FILE_SIZE: u64 = u32::MAX as u64;

/// The filesystem a staging tree is planned for. Name rules are the same for
/// both; exFAT has no practical file size limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeTarget {
    Fat32,
    Exfat,
}

impl TreeTarget {
    fn max_file_size(self) -> u64 {
        match self {
            Self::Fat32 => MAX_FILE_SIZE,
            Self::Exfat => u64::MAX,
        }
    }
}

const BUFFER_SIZE: usize = 1 << 20;

/// A staging tree that passed every check and can be written as is.
#[derive(Debug, Clone)]
pub struct TreePlan {
    entries: Vec<PlannedEntry>,
    total_bytes: u64,
}

#[derive(Debug, Clone)]
pub(crate) enum PlannedEntry {
    Dir {
        path: String,
    },
    File {
        path: String,
        source: PathBuf,
        size: u64,
    },
}

impl TreePlan {
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }

    /// Room the tree takes with this cluster size, a cluster per directory.
    pub fn bytes_in_clusters(&self, cluster: u64) -> u64 {
        self.entries
            .iter()
            .map(|entry| match entry {
                PlannedEntry::File { size, .. } => size.next_multiple_of(cluster),
                PlannedEntry::Dir { .. } => cluster,
            })
            .sum()
    }

    pub(crate) fn entries(&self) -> &[PlannedEntry] {
        &self.entries
    }

    /// Volume paths in write order, with whether each is a directory.
    pub(crate) fn paths(&self) -> impl Iterator<Item = (&str, bool)> {
        self.entries.iter().map(|e| match e {
            PlannedEntry::Dir { path } => (path.as_str(), true),
            PlannedEntry::File { path, .. } => (path.as_str(), false),
        })
    }
}

/// Checks a name against what FAT long file names allow.
pub fn check_name(name: &str) -> Result<(), NameError> {
    if name.is_empty() || name == "." || name == ".." {
        return Err(NameError::Reserved);
    }
    if name.encode_utf16().count() > 255 {
        return Err(NameError::TooLong);
    }
    // fatfs only writes BMP characters into long names.
    let invalid = |c: char| c < ' ' || c == '\u{7F}' || c > '\u{FFFF}' || "\"*/:<>?\\|".contains(c);
    if name.chars().any(invalid) {
        return Err(NameError::InvalidCharacter);
    }
    if name.ends_with(' ') || name.ends_with('.') {
        return Err(NameError::TrailingSpaceOrDot);
    }
    Ok(())
}

/// Walks the staging directory and refuses the whole tree if anything in it
/// cannot be written to FAT32 exactly, so a job never stops halfway.
pub fn plan_tree(staging: &Path) -> Result<TreePlan, MediaError> {
    plan_tree_for(staging, TreeTarget::Fat32)
}

/// [`plan_tree`] for a given filesystem.
pub fn plan_tree_for(staging: &Path, target: TreeTarget) -> Result<TreePlan, MediaError> {
    let mut plan = TreePlan {
        entries: Vec::new(),
        total_bytes: 0,
    };
    walk(staging, "", target, &mut plan)?;
    Ok(plan)
}

fn walk(
    dir: &Path,
    prefix: &str,
    target: TreeTarget,
    plan: &mut TreePlan,
) -> Result<(), MediaError> {
    let mut children = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let source = entry.path();
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| MediaError::InvalidName {
                path: source.clone(),
                reason: NameError::NotUnicode,
            })?;
        check_name(&name).map_err(|reason| MediaError::InvalidName {
            path: source.clone(),
            reason,
        })?;
        children.push((name, source));
    }
    children.sort();

    let mut folded: HashMap<String, &str> = HashMap::new();
    for (name, _) in &children {
        if let Some(other) = folded.insert(name.to_uppercase(), name) {
            return Err(MediaError::NameCollision {
                path: join(prefix, name),
                other: join(prefix, other),
            });
        }
    }

    for (name, source) in &children {
        let path = join(prefix, name);
        // symlink_metadata so a link in staging is refused, not followed.
        let meta = std::fs::symlink_metadata(source)?;
        if meta.is_dir() {
            plan.entries.push(PlannedEntry::Dir { path: path.clone() });
            walk(source, &path, target, plan)?;
        } else if meta.is_file() {
            let size = meta.len();
            if size > target.max_file_size() {
                return Err(MediaError::FileTooLarge { path, size });
            }
            plan.total_bytes += size;
            plan.entries.push(PlannedEntry::File {
                path,
                source: source.clone(),
                size,
            });
        } else {
            return Err(MediaError::UnsupportedFileType {
                path: source.clone(),
            });
        }
    }
    Ok(())
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    }
}

/// The manifest the planned tree will produce, hashed from the staging
/// files. The app builds it before a job so the writer can prove the drive
/// holds what was staged.
pub fn hash_tree(plan: &TreePlan) -> Result<Manifest, MediaError> {
    let mut manifest = Manifest::default();
    let mut buf = vec![0u8; BUFFER_SIZE];
    for entry in &plan.entries {
        let (path, kind) = match entry {
            PlannedEntry::Dir { path } => (path, EntryKind::Dir),
            PlannedEntry::File { path, source, size } => {
                let mut input = File::open(source)?;
                let mut hasher = Sha256::new();
                let mut read = 0u64;
                loop {
                    let n = input.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    read += n as u64;
                    hasher.update(&buf[..n]);
                }
                if read != *size {
                    return Err(MediaError::SourceChanged { path: path.clone() });
                }
                let sha256 = hasher.finalize().into();
                (
                    path,
                    EntryKind::File {
                        size: *size,
                        sha256,
                    },
                )
            }
        };
        manifest.entries.push(ManifestEntry {
            path: path.clone(),
            kind,
        });
    }
    Ok(manifest)
}

/// Writes the planned tree into the volume and returns the manifest of what
/// was written, hashed from the bytes streamed. `progress` gets bytes written
/// so far and the total.
pub fn write_tree<D: BlockDevice>(
    volume: &Volume<D>,
    plan: &TreePlan,
    mut progress: impl FnMut(u64, u64),
) -> Result<Manifest, MediaError> {
    let root = volume.root_dir();
    let mut manifest = Manifest::default();
    let mut buf = vec![0u8; BUFFER_SIZE];
    let mut done = 0u64;
    progress(0, plan.total_bytes);
    for entry in &plan.entries {
        match entry {
            PlannedEntry::Dir { path } => {
                root.create_dir(path)?;
                manifest.entries.push(ManifestEntry {
                    path: path.clone(),
                    kind: EntryKind::Dir,
                });
            }
            PlannedEntry::File { path, source, size } => {
                // A plain File read: std::fs::copy would carry macOS extended
                // attributes along, which end up as ._ files on FAT.
                let mut input = File::open(source)?;
                let mut output = root.create_file(path)?;
                output.truncate()?;
                let mut hasher = Sha256::new();
                let mut written = 0u64;
                loop {
                    let n = input.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    written += n as u64;
                    if written > *size {
                        return Err(MediaError::SourceChanged { path: path.clone() });
                    }
                    output.write_all(&buf[..n])?;
                    hasher.update(&buf[..n]);
                    done += n as u64;
                    progress(done, plan.total_bytes);
                }
                if written != *size {
                    return Err(MediaError::SourceChanged { path: path.clone() });
                }
                output.flush()?;
                manifest.entries.push(ManifestEntry {
                    path: path.clone(),
                    kind: EntryKind::File {
                        size: *size,
                        sha256: hasher.finalize().into(),
                    },
                });
            }
        }
    }
    // Empties the sector cache too, so the check that follows reads the card.
    volume.flush()?;
    Ok(manifest)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::block::{ImageFile, MemoryDevice};
    use crate::cache::tests::Counting;
    use crate::fat::tests::{extract_partition, fsck};
    use crate::fat::{
        FormatOptions, VolumeLabel, format_fat32, open_volume, open_volume_for_reading,
    };
    use crate::mbr::{Partition, write_partition_table};
    use crate::verify::verify_volume;

    const GIB: u64 = 1 << 30;

    pub(crate) fn formatted(size: u64) -> (MemoryDevice, Partition) {
        let mut device = MemoryDevice::new(size, 512).unwrap();
        let partition = write_partition_table(&mut device, [1, 2, 3, 4]).unwrap();
        let options = FormatOptions::new(VolumeLabel::new("VFLASH_TB").unwrap(), 7);
        format_fat32(&mut device, &partition, &options).unwrap();
        (device, partition)
    }

    fn put(root: &Path, path: &str, data: &[u8]) {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, data).unwrap();
    }

    pub(crate) fn sample_tree(root: &Path) {
        put(root, "metainfo2.txt", b"[common]\n");
        put(root, "Readme.TXT", b"mixed case");
        put(root, "lower.txt", b"lower");
        put(root, "empty.bin", b"");
        put(
            root,
            "a/very long directory name with spaces/and.many.dots.in.it/file name that is much longer than eight dot three.dat",
            &[0xAB; 70_000],
        );
        let deep: Vec<String> = (0..20).map(|i| format!("level{i:02}")).collect();
        put(root, &format!("{}/deep.bin", deep.join("/")), b"deep");
        put(root, "Toolbox/ÜBER ünïcödé.txt", "текст".as_bytes());
        std::fs::create_dir_all(root.join("emptydir/inner")).unwrap();
    }

    fn read_back<D: BlockDevice>(volume: &Volume<D>, path: &str) -> Vec<u8> {
        let mut data = Vec::new();
        volume
            .root_dir()
            .open_file(path)
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        data
    }

    fn names<D: BlockDevice>(volume: &Volume<D>, dir: &str) -> Vec<String> {
        let root = volume.root_dir();
        let dir = if dir.is_empty() {
            root
        } else {
            root.open_dir(dir).unwrap()
        };
        let mut names: Vec<String> = dir
            .iter()
            .map(|e| e.unwrap().file_name())
            .filter(|n| n != "." && n != "..")
            .collect();
        names.sort();
        names
    }

    #[test]
    fn file_data_and_fat_updates_reach_the_device_in_long_runs() {
        let staging = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..8u32 << 20).map(|i| (i % 251) as u8).collect();
        put(staging.path(), "Big/payload.bin", &data);
        put(staging.path(), "metainfo2.txt", b"[common]\n");
        let plan = plan_tree(staging.path()).unwrap();
        let small = |writes: &[usize]| writes.iter().filter(|&&n| n < 32 * 1024).count();

        // Writes passed straight through, as before the cache: every new
        // 32 KiB cluster costs four 512-byte FAT writes.
        let (device, partition) = formatted(4 * GIB);
        let mut device = Counting::new(device);
        let volume = open_volume_for_reading(&mut device, &partition).unwrap();
        write_tree(&volume, &plan, |_, _| {}).unwrap();
        volume.unmount().unwrap();
        assert!(small(&device.writes) > 1000, "{}", small(&device.writes));

        let (device, partition) = formatted(4 * GIB);
        let mut device = Counting::new(device);
        let volume = open_volume(&mut device, &partition).unwrap();
        let written = write_tree(&volume, &plan, |_, _| {}).unwrap();
        assert!(
            verify_volume(&volume, &written, |_, _| {})
                .unwrap()
                .is_clean()
        );
        volume.unmount().unwrap();
        assert!(small(&device.writes) <= 32, "{:?}", device.writes);
        let volume = open_volume(&mut device.inner, &partition).unwrap();
        assert_eq!(read_back(&volume, "Big/payload.bin"), data);
    }

    #[test]
    fn hash_tree_predicts_the_written_manifest() {
        let staging = tempfile::tempdir().unwrap();
        sample_tree(staging.path());
        let plan = plan_tree(staging.path()).unwrap();
        let predicted = hash_tree(&plan).unwrap();
        let (mut device, partition) = formatted(4 * GIB);
        let volume = open_volume(&mut device, &partition).unwrap();
        assert_eq!(write_tree(&volume, &plan, |_, _| {}).unwrap(), predicted);
    }

    #[test]
    fn generated_tree_round_trips_with_exact_names() {
        let staging = tempfile::tempdir().unwrap();
        sample_tree(staging.path());
        let plan = plan_tree(staging.path()).unwrap();
        let (mut device, partition) = formatted(4 * GIB);
        let volume = open_volume(&mut device, &partition).unwrap();
        let mut seen = Vec::new();
        let manifest = write_tree(&volume, &plan, |done, total| seen.push((done, total))).unwrap();

        assert_eq!(seen.first(), Some(&(0, plan.total_bytes())));
        assert_eq!(seen.last(), Some(&(plan.total_bytes(), plan.total_bytes())));
        assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0));
        assert_eq!(manifest.total_file_bytes(), plan.total_bytes());

        assert_eq!(
            names(&volume, ""),
            [
                "Readme.TXT",
                "Toolbox",
                "a",
                "empty.bin",
                "emptydir",
                "level00",
                "lower.txt",
                "metainfo2.txt"
            ]
        );
        assert_eq!(names(&volume, "Toolbox"), ["ÜBER ünïcödé.txt"]);
        assert_eq!(names(&volume, "emptydir"), ["inner"]);
        assert_eq!(read_back(&volume, "Readme.TXT"), b"mixed case");
        assert_eq!(read_back(&volume, "empty.bin"), b"");
        assert_eq!(
            read_back(&volume, "Toolbox/ÜBER ünïcödé.txt"),
            "текст".as_bytes()
        );
        let deep: Vec<String> = (0..20).map(|i| format!("level{i:02}")).collect();
        assert_eq!(
            read_back(&volume, &format!("{}/deep.bin", deep.join("/"))),
            b"deep"
        );
        let long = read_back(
            &volume,
            "a/very long directory name with spaces/and.many.dots.in.it/file name that is much longer than eight dot three.dat",
        );
        assert_eq!(long, vec![0xAB; 70_000]);
        volume.unmount().unwrap();
    }

    #[test]
    fn written_image_passes_the_system_fat_checker() {
        let dir = tempfile::tempdir().unwrap();
        let staging = dir.path().join("staging");
        sample_tree(&staging);
        let image_path = dir.path().join("disk.img");
        let mut image = ImageFile::create(&image_path, GIB, 512).unwrap();
        let partition = write_partition_table(&mut image, [1, 2, 3, 4]).unwrap();
        let mut options = FormatOptions::new(VolumeLabel::new("VFLASH_MAP").unwrap(), 9);
        options.cluster_size = 4096;
        format_fat32(&mut image, &partition, &options).unwrap();
        let volume = open_volume(&mut image, &partition).unwrap();
        write_tree(&volume, &plan_tree(&staging).unwrap(), |_, _| {}).unwrap();
        volume.unmount().unwrap();
        drop(image);

        let extracted = dir.path().join("volume.img");
        extract_partition(&image_path, &partition, &extracted);
        let ran = fsck(&extracted);
        if cfg!(target_os = "macos") {
            assert!(ran > 0, "fsck_msdos not found");
        }
    }

    #[test]
    fn largest_fat32_file_is_written() {
        let staging = tempfile::tempdir().unwrap();
        let file = File::create(staging.path().join("big.bin")).unwrap();
        file.set_len(MAX_FILE_SIZE).unwrap();
        drop(file);
        let plan = plan_tree(staging.path()).unwrap();
        let (mut device, partition) = formatted(8 * GIB);
        let volume = open_volume(&mut device, &partition).unwrap();
        let manifest = write_tree(&volume, &plan, |_, _| {}).unwrap();
        let entry = volume
            .root_dir()
            .iter()
            .map(|e| e.unwrap())
            .find(|e| e.file_name() == "big.bin")
            .unwrap();
        assert_eq!(entry.len(), MAX_FILE_SIZE);
        assert!(matches!(
            manifest.entries[0].kind,
            EntryKind::File {
                size: MAX_FILE_SIZE,
                ..
            }
        ));
        volume.unmount().unwrap();
    }

    #[test]
    fn over_limit_file_is_refused_before_anything_is_written() {
        let staging = tempfile::tempdir().unwrap();
        put(staging.path(), "a_small.txt", b"x");
        let file = File::create(staging.path().join("huge.bin")).unwrap();
        file.set_len(MAX_FILE_SIZE + 1).unwrap();
        drop(file);
        match plan_tree(staging.path()) {
            Err(MediaError::FileTooLarge { path, size }) => {
                assert_eq!(path, "huge.bin");
                assert_eq!(size, 4 * GIB);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn invalid_names_are_refused_up_front() {
        for (name, reason) in [
            ("a?b", NameError::InvalidCharacter),
            ("a:b", NameError::InvalidCharacter),
            ("a*b", NameError::InvalidCharacter),
            ("a\"b", NameError::InvalidCharacter),
            ("a<b>", NameError::InvalidCharacter),
            ("a|b", NameError::InvalidCharacter),
            ("a\\b", NameError::InvalidCharacter),
            ("tab\there", NameError::InvalidCharacter),
            ("emoji\u{1F600}", NameError::InvalidCharacter),
            ("trailing.", NameError::TrailingSpaceOrDot),
            ("trailing ", NameError::TrailingSpaceOrDot),
            ("..", NameError::Reserved),
            ("", NameError::Reserved),
        ] {
            assert_eq!(check_name(name), Err(reason), "{name:?}");
        }
        assert_eq!(check_name(&"x".repeat(256)), Err(NameError::TooLong));
        assert_eq!(check_name(&"x".repeat(255)), Ok(()));
        assert_eq!(check_name(".hidden"), Ok(()));

        #[cfg(unix)]
        {
            let staging = tempfile::tempdir().unwrap();
            put(staging.path(), "ok/fine.txt", b"x");
            put(staging.path(), "ok/what?.txt", b"x");
            assert!(matches!(
                plan_tree(staging.path()),
                Err(MediaError::InvalidName {
                    reason: NameError::InvalidCharacter,
                    ..
                })
            ));
        }
    }

    #[test]
    fn names_that_differ_only_in_case_are_refused() {
        let staging = tempfile::tempdir().unwrap();
        put(staging.path(), "dir/Map.txt", b"1");
        if std::fs::write(staging.path().join("dir/MAP.TXT"), b"2").is_err()
            || std::fs::read_dir(staging.path().join("dir"))
                .unwrap()
                .count()
                < 2
        {
            return; // case-insensitive host filesystem: cannot be staged at all
        }
        assert!(matches!(
            plan_tree(staging.path()),
            Err(MediaError::NameCollision { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_refused() {
        let staging = tempfile::tempdir().unwrap();
        put(staging.path(), "real.txt", b"x");
        std::os::unix::fs::symlink("real.txt", staging.path().join("link.txt")).unwrap();
        assert!(matches!(
            plan_tree(staging.path()),
            Err(MediaError::UnsupportedFileType { .. })
        ));
    }

    #[test]
    fn source_changed_after_planning_is_an_error() {
        let staging = tempfile::tempdir().unwrap();
        put(staging.path(), "f.bin", b"12345");
        let plan = plan_tree(staging.path()).unwrap();
        put(staging.path(), "f.bin", b"123");
        let (mut device, partition) = formatted(4 * GIB);
        let volume = open_volume(&mut device, &partition).unwrap();
        assert!(matches!(
            write_tree(&volume, &plan, |_, _| {}),
            Err(MediaError::SourceChanged { .. })
        ));
    }
}
