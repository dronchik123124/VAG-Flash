//! Writing through a volume the operating system has mounted, for
//! filesystems VAG Flash cannot format itself (exFAT). The OS formats and
//! mounts; this module copies the tree, sweeps what the OS added and reads
//! everything back.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::error::MediaError;
use crate::manifest::{EntryKind, Manifest, ManifestEntry};
use crate::verify::{Mismatch, MismatchKind, Unexpected, VerifyReport, is_os_junk};
use crate::writer::{PlannedEntry, TreePlan};

const BUFFER_SIZE: usize = 1 << 20;

fn host(root: &Path, path: &str) -> std::path::PathBuf {
    path.split('/')
        .fold(root.to_owned(), |out, part| out.join(part))
}

/// Copies the planned tree under `root` and returns the manifest of what was
/// written, hashed from the bytes streamed. Every file is new and synced
/// before the next one starts.
pub fn copy_tree(
    plan: &TreePlan,
    root: &Path,
    mut progress: impl FnMut(u64, u64),
) -> Result<Manifest, MediaError> {
    let mut manifest = Manifest::default();
    let mut buf = vec![0u8; BUFFER_SIZE];
    let total = plan.total_bytes();
    let mut done = 0u64;
    progress(0, total);
    for entry in plan.entries() {
        match entry {
            PlannedEntry::Dir { path } => {
                fs::create_dir(host(root, path))?;
                manifest.entries.push(ManifestEntry {
                    path: path.clone(),
                    kind: EntryKind::Dir,
                });
            }
            PlannedEntry::File { path, source, size } => {
                // A plain read and write: std::fs::copy carries macOS
                // extended attributes along, which become ._ files.
                let mut input = File::open(source)?;
                let mut output = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(host(root, path))?;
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
                    progress(done, total);
                }
                if written != *size {
                    return Err(MediaError::SourceChanged { path: path.clone() });
                }
                output.sync_all()?;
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
    Ok(manifest)
}

fn remove_junk_entry(path: &Path) -> io::Result<bool> {
    // Spotlight and fseventsd can unlink a file between read_dir and removal.
    let result = fs::symlink_metadata(path).and_then(|meta| {
        if meta.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        }
    });
    match result {
        Ok(()) => Ok(true),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// Deletes the files and folders operating systems add on their own, at any
/// depth, and returns their paths. Windows keeps `System Volume Information`
/// locked; an entry the OS refuses to delete stays and shows up in
/// verification as OS junk.
pub fn sweep_junk(root: &Path) -> Result<Vec<String>, MediaError> {
    fn sweep(dir: &Path, prefix: &str, removed: &mut Vec<String>) -> Result<(), MediaError> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            if is_os_junk(&name) {
                if remove_junk_entry(&path)? {
                    removed.push(rel);
                }
            } else if entry.file_type()?.is_dir() {
                sweep(&path, &rel, removed)?;
            }
        }
        Ok(())
    }
    let mut removed = Vec::new();
    sweep(root, "", &mut removed)?;
    removed.sort();
    Ok(removed)
}

/// Reads every file under `root` back and compares the tree with the
/// manifest, the way [`crate::verify_volume`] does for FAT32.
pub fn verify_tree(
    root: &Path,
    manifest: &Manifest,
    mut progress: impl FnMut(u64, u64),
) -> Result<VerifyReport, MediaError> {
    let mut expected: BTreeMap<String, &EntryKind> = BTreeMap::new();
    for entry in &manifest.entries {
        let mut rest = entry.path.as_str();
        while let Some((parent, _)) = rest.rsplit_once('/') {
            expected.entry(parent.to_owned()).or_insert(&EntryKind::Dir);
            rest = parent;
        }
        expected.insert(entry.path.clone(), &entry.kind);
    }
    let mut walk = Walk {
        expected,
        report: VerifyReport::default(),
        total: manifest.total_file_bytes(),
        done: 0,
        buf: vec![0u8; BUFFER_SIZE],
    };
    progress(0, walk.total);
    walk.dir(root, "", &mut progress)?;
    let mut report = walk.report;
    report.missing = walk.expected.into_keys().collect();
    Ok(report)
}

struct Walk<'m> {
    expected: BTreeMap<String, &'m EntryKind>,
    report: VerifyReport,
    total: u64,
    done: u64,
    buf: Vec<u8>,
}

impl Walk<'_> {
    fn dir(
        &mut self,
        dir: &Path,
        prefix: &str,
        progress: &mut impl FnMut(u64, u64),
    ) -> Result<(), MediaError> {
        let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let meta = fs::symlink_metadata(entry.path())?;
            let Some(kind) = self.expected.remove(&path) else {
                self.report.unexpected.push(Unexpected {
                    os_junk: is_os_junk(&name),
                    is_dir: meta.is_dir(),
                    path,
                });
                continue;
            };
            match (kind, meta.is_dir(), meta.is_file()) {
                (EntryKind::Dir, true, _) => self.dir(&entry.path(), &path, progress)?,
                (EntryKind::Dir, false, _) => self.mismatch(path, MismatchKind::ExpectedDir),
                (EntryKind::File { .. }, _, false) => {
                    self.mismatch(path, MismatchKind::ExpectedFile)
                }
                (EntryKind::File { size, sha256 }, _, true) => {
                    let mut file = File::open(entry.path())?;
                    let mut hasher = Sha256::new();
                    let mut read = 0u64;
                    loop {
                        let n = file.read(&mut self.buf)?;
                        if n == 0 {
                            break;
                        }
                        hasher.update(&self.buf[..n]);
                        read += n as u64;
                        self.done += n as u64;
                        progress(self.done, self.total);
                    }
                    let digest: [u8; 32] = hasher.finalize().into();
                    if read != *size {
                        self.mismatch(
                            path,
                            MismatchKind::Size {
                                expected: *size,
                                actual: read,
                            },
                        );
                    } else if digest != *sha256 {
                        self.mismatch(path, MismatchKind::Hash);
                    }
                }
            }
        }
        Ok(())
    }

    fn mismatch(&mut self, path: String, problem: MismatchKind) {
        self.report.mismatched.push(Mismatch { path, problem });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writer::tests::sample_tree;
    use crate::writer::{TreeTarget, hash_tree, plan_tree, plan_tree_for};

    fn copied() -> (tempfile::TempDir, tempfile::TempDir, Manifest) {
        let staging = tempfile::tempdir().unwrap();
        sample_tree(staging.path());
        let volume = tempfile::tempdir().unwrap();
        let plan = plan_tree(staging.path()).unwrap();
        let manifest = copy_tree(&plan, volume.path(), |_, _| {}).unwrap();
        assert_eq!(manifest, hash_tree(&plan).unwrap());
        (staging, volume, manifest)
    }

    #[test]
    fn a_copied_tree_verifies_clean() {
        let (_staging, volume, manifest) = copied();
        let mut last = (0, 0);
        let report = verify_tree(volume.path(), &manifest, |d, t| last = (d, t)).unwrap();
        assert!(report.is_clean(), "{report:?}");
        assert_eq!(last.0, manifest.total_file_bytes());
    }

    #[test]
    fn copying_refuses_to_overwrite() {
        let staging = tempfile::tempdir().unwrap();
        std::fs::write(staging.path().join("a.txt"), b"new").unwrap();
        let volume = tempfile::tempdir().unwrap();
        std::fs::write(volume.path().join("a.txt"), b"old").unwrap();
        let plan = plan_tree(staging.path()).unwrap();
        assert!(copy_tree(&plan, volume.path(), |_, _| {}).is_err());
        assert_eq!(std::fs::read(volume.path().join("a.txt")).unwrap(), b"old");
    }

    #[test]
    fn disappearing_junk_is_harmless_but_the_volume_is_required() {
        let volume = tempfile::tempdir().unwrap();
        let path = volume.path().join(".fseventsd");
        fs::create_dir(&path).unwrap();
        assert!(remove_junk_entry(&path).unwrap());
        assert!(!remove_junk_entry(&path).unwrap());
        assert!(sweep_junk(&path).is_err());
    }

    #[test]
    fn junk_is_swept_at_any_depth_and_content_stays() {
        let (_staging, volume, manifest) = copied();
        let root = volume.path();
        std::fs::create_dir_all(root.join(".fseventsd")).unwrap();
        std::fs::write(root.join(".fseventsd/no_log"), b"").unwrap();
        std::fs::create_dir_all(root.join(".Spotlight-V100/Store-V2")).unwrap();
        std::fs::write(root.join(".metadata_never_index"), b"").unwrap();
        std::fs::write(root.join("._metainfo2.txt"), b"xattr").unwrap();
        std::fs::write(root.join("Toolbox/.DS_Store"), b"ds").unwrap();

        let report = verify_tree(root, &manifest, |_, _| {}).unwrap();
        assert_eq!(report.unexpected.len(), 5);
        assert!(report.unexpected.iter().all(|u| u.os_junk), "{report:?}");

        let removed = sweep_junk(root).unwrap();
        assert_eq!(
            removed,
            [
                ".Spotlight-V100",
                "._metainfo2.txt",
                ".fseventsd",
                ".metadata_never_index",
                "Toolbox/.DS_Store"
            ]
        );
        assert!(verify_tree(root, &manifest, |_, _| {}).unwrap().is_clean());
    }

    #[test]
    fn changes_on_the_volume_are_reported() {
        let (_staging, volume, manifest) = copied();
        let root = volume.path();
        std::fs::write(root.join("lower.txt"), b"LOWER").unwrap();
        std::fs::write(root.join("Readme.TXT"), b"short").unwrap();
        std::fs::remove_file(root.join("empty.bin")).unwrap();
        std::fs::write(root.join("extra.bin"), b"x").unwrap();
        let report = verify_tree(root, &manifest, |_, _| {}).unwrap();
        assert_eq!(report.missing, ["empty.bin"]);
        let problems: Vec<_> = report
            .mismatched
            .iter()
            .map(|m| (m.path.as_str(), &m.problem))
            .collect();
        assert_eq!(
            problems,
            [
                (
                    "Readme.TXT",
                    &MismatchKind::Size {
                        expected: 10,
                        actual: 5
                    }
                ),
                ("lower.txt", &MismatchKind::Hash),
            ]
        );
        assert_eq!(report.unexpected.len(), 1);
        assert!(!report.unexpected[0].os_junk);
    }

    #[test]
    fn exfat_trees_allow_files_over_4_gib() {
        let staging = tempfile::tempdir().unwrap();
        let big = File::create(staging.path().join("big.bin")).unwrap();
        big.set_len(crate::MAX_FILE_SIZE + 1).unwrap();
        assert!(matches!(
            plan_tree(staging.path()),
            Err(MediaError::FileTooLarge { .. })
        ));
        let plan = plan_tree_for(staging.path(), TreeTarget::Exfat).unwrap();
        assert_eq!(plan.total_bytes(), crate::MAX_FILE_SIZE + 1);
    }
}
