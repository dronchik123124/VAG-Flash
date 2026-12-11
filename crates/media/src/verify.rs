use std::collections::BTreeMap;
use std::io::Read;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::block::BlockDevice;
use crate::error::MediaError;
use crate::fat::Volume;
use crate::manifest::{EntryKind, Manifest};

/// Names macOS and Windows create on their own when they mount a volume.
pub(crate) const OS_JUNK: &[&str] = &[
    ".DS_Store",
    ".metadata_never_index",
    ".Spotlight-V100",
    ".fseventsd",
    ".Trashes",
    ".TemporaryItems",
    "System Volume Information",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyReport {
    pub missing: Vec<String>,
    pub mismatched: Vec<Mismatch>,
    pub unexpected: Vec<Unexpected>,
}

impl VerifyReport {
    pub fn is_clean(&self) -> bool {
        self.missing.is_empty() && self.mismatched.is_empty() && self.unexpected.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mismatch {
    pub path: String,
    pub problem: MismatchKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MismatchKind {
    ExpectedFile,
    ExpectedDir,
    Size { expected: u64, actual: u64 },
    Hash,
}

/// An entry on the volume the job did not put there. Directories are
/// reported once, without their contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unexpected {
    pub path: String,
    pub is_dir: bool,
    /// Created by an operating system that mounted the volume.
    pub os_junk: bool,
}

pub(crate) fn is_os_junk(name: &str) -> bool {
    name.starts_with("._") || OS_JUNK.iter().any(|j| j.eq_ignore_ascii_case(name))
}

/// Reads the whole volume back and compares it with the manifest. `progress`
/// gets file bytes read so far and the manifest's total.
pub fn verify_volume<D: BlockDevice>(
    volume: &Volume<D>,
    manifest: &Manifest,
    progress: impl FnMut(u64, u64),
) -> Result<VerifyReport, MediaError> {
    verify_with_kept(volume, manifest, &BTreeMap::new(), progress)
}

/// An entry that was on the volume before a clean-mode job and must still be
/// there, unchanged in kind and size, afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kept {
    Dir,
    File { size: u64 },
}

/// Like [`verify_volume`], but entries in `kept` are allowed on the volume and
/// reported missing or mismatched if they are gone or changed size. Kept OS
/// junk is still reported as unexpected.
pub(crate) fn verify_with_kept<D: BlockDevice>(
    volume: &Volume<D>,
    manifest: &Manifest,
    kept: &BTreeMap<String, Kept>,
    mut progress: impl FnMut(u64, u64),
) -> Result<VerifyReport, MediaError> {
    let mut expected: BTreeMap<&str, &EntryKind> = BTreeMap::new();
    for entry in &manifest.entries {
        expected.insert(&entry.path, &entry.kind);
    }
    // Parents of listed entries are expected even when not listed themselves.
    let mut parents = Vec::new();
    for path in expected.keys() {
        let mut rest = *path;
        while let Some((parent, _)) = rest.rsplit_once('/') {
            parents.push(parent);
            rest = parent;
        }
    }
    for parent in parents {
        expected.entry(parent).or_insert(&EntryKind::Dir);
    }

    let mut walk = Walk {
        expected,
        kept: kept.iter().map(|(p, k)| (p.as_str(), *k)).collect(),
        report: VerifyReport::default(),
        total: manifest.total_file_bytes(),
        done: 0,
        buf: vec![0u8; 1 << 20],
    };
    progress(0, walk.total);
    walk.dir(volume.root_dir(), "", &mut progress)?;
    let mut report = walk.report;
    report.missing = walk
        .expected
        .keys()
        .chain(walk.kept.keys())
        .map(|p| (*p).to_owned())
        .collect();
    report.missing.sort();
    Ok(report)
}

struct Walk<'m> {
    expected: BTreeMap<&'m str, &'m EntryKind>,
    kept: BTreeMap<&'m str, Kept>,
    report: VerifyReport,
    total: u64,
    done: u64,
    buf: Vec<u8>,
}

impl Walk<'_> {
    fn dir<D: BlockDevice>(
        &mut self,
        dir: crate::fat::VolumeDir<'_, D>,
        prefix: &str,
        progress: &mut impl FnMut(u64, u64),
    ) -> Result<(), MediaError> {
        for entry in dir.iter() {
            let entry = entry?;
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let kept = self.kept.remove(path.as_str());
            let Some(kind) = self.expected.remove(path.as_str()) else {
                let os_junk = is_os_junk(&name);
                match kept {
                    Some(kept) if !os_junk => self.kept(entry, kept, path, progress)?,
                    _ => self.report.unexpected.push(Unexpected {
                        os_junk,
                        is_dir: entry.is_dir(),
                        path,
                    }),
                }
                continue;
            };
            match (kind, entry.is_dir()) {
                (EntryKind::Dir, true) => self.dir(entry.to_dir(), &path, progress)?,
                (EntryKind::Dir, false) => self.mismatch(path, MismatchKind::ExpectedDir),
                (EntryKind::File { .. }, true) => self.mismatch(path, MismatchKind::ExpectedFile),
                (EntryKind::File { size, sha256 }, false) => {
                    if entry.len() != *size {
                        let actual = entry.len();
                        self.mismatch(
                            path,
                            MismatchKind::Size {
                                expected: *size,
                                actual,
                            },
                        );
                        continue;
                    }
                    let mut file = entry.to_file();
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

    fn kept<D: BlockDevice>(
        &mut self,
        entry: crate::fat::VolumeEntry<'_, D>,
        kept: Kept,
        path: String,
        progress: &mut impl FnMut(u64, u64),
    ) -> Result<(), MediaError> {
        match (kept, entry.is_dir()) {
            (Kept::Dir, true) => self.dir(entry.to_dir(), &path, progress)?,
            (Kept::Dir, false) => self.mismatch(path, MismatchKind::ExpectedDir),
            (Kept::File { .. }, true) => self.mismatch(path, MismatchKind::ExpectedFile),
            (Kept::File { size }, false) if entry.len() != size => {
                let actual = entry.len();
                self.mismatch(
                    path,
                    MismatchKind::Size {
                        expected: size,
                        actual,
                    },
                );
            }
            (Kept::File { .. }, false) => {}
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
    use crate::fat::open_volume;
    use crate::manifest::ManifestEntry;
    use crate::writer::tests::{formatted, sample_tree};
    use crate::writer::{plan_tree, write_tree};
    use std::io::Write;

    const GIB: u64 = 1 << 30;

    type TestDir<'a, 'd> = crate::fat::VolumeDir<'a, &'d mut crate::block::MemoryDevice>;

    /// Writes the sample tree, then lets `tamper` change the volume, and
    /// verifies against the manifest of the original write.
    fn run(tamper: impl for<'a, 'd> FnOnce(&TestDir<'a, 'd>)) -> (VerifyReport, Manifest) {
        let staging = tempfile::tempdir().unwrap();
        sample_tree(staging.path());
        let plan = plan_tree(staging.path()).unwrap();
        let (mut device, partition) = formatted(4 * GIB);
        let manifest = {
            let volume = open_volume(&mut device, &partition).unwrap();
            let manifest = write_tree(&volume, &plan, |_, _| {}).unwrap();
            tamper(&volume.root_dir());
            volume.unmount().unwrap();
            manifest
        };
        let volume = open_volume(&mut device, &partition).unwrap();
        let report = verify_volume(&volume, &manifest, |_, _| {}).unwrap();
        (report, manifest)
    }

    fn rewrite(root: &TestDir<'_, '_>, path: &str, data: &[u8]) {
        let mut file = root.open_file(path).unwrap();
        file.truncate().unwrap();
        file.write_all(data).unwrap();
        file.flush().unwrap();
    }

    #[test]
    fn untouched_volume_is_clean() {
        let (report, manifest) = run(|_| {});
        assert!(report.is_clean(), "{report:?}");
        assert!(manifest.entries.len() > 20);
    }

    #[test]
    fn progress_covers_every_byte() {
        let staging = tempfile::tempdir().unwrap();
        sample_tree(staging.path());
        let plan = plan_tree(staging.path()).unwrap();
        let (mut device, partition) = formatted(4 * GIB);
        let volume = open_volume(&mut device, &partition).unwrap();
        let manifest = write_tree(&volume, &plan, |_, _| {}).unwrap();
        let mut last = (1, 0);
        verify_volume(&volume, &manifest, |done, total| last = (done, total)).unwrap();
        assert_eq!(last, (plan.total_bytes(), plan.total_bytes()));
    }

    #[test]
    fn missing_file_and_directory() {
        let (report, _) = run(|root| {
            root.remove("lower.txt").unwrap();
            root.remove("emptydir/inner").unwrap();
        });
        assert_eq!(report.missing, ["emptydir/inner", "lower.txt"]);
        assert!(report.mismatched.is_empty() && report.unexpected.is_empty());
    }

    #[test]
    fn size_and_content_mismatches() {
        let (report, _) = run(|root| {
            rewrite(root, "metainfo2.txt", b"[common]\nextra\n");
            rewrite(root, "Readme.TXT", b"MIXED CASE");
        });
        assert!(report.missing.is_empty() && report.unexpected.is_empty());
        assert_eq!(
            report.mismatched,
            [
                Mismatch {
                    path: "Readme.TXT".into(),
                    problem: MismatchKind::Hash
                },
                Mismatch {
                    path: "metainfo2.txt".into(),
                    problem: MismatchKind::Size {
                        expected: 9,
                        actual: 15
                    }
                },
            ]
        );
    }

    #[test]
    fn file_where_a_directory_belongs_and_back() {
        let (report, _) = run(|root| {
            root.remove("emptydir/inner").unwrap();
            root.create_file("emptydir/inner").unwrap();
            root.remove("empty.bin").unwrap();
            root.create_dir("empty.bin").unwrap();
        });
        assert!(report.missing.is_empty() && report.unexpected.is_empty());
        let problems: Vec<_> = report
            .mismatched
            .iter()
            .map(|m| (m.path.as_str(), &m.problem))
            .collect();
        assert!(problems.contains(&("empty.bin", &MismatchKind::ExpectedFile)));
        assert!(problems.contains(&("emptydir/inner", &MismatchKind::ExpectedDir)));
    }

    #[test]
    fn each_kind_of_os_junk_is_reported() {
        let (report, _) = run(|root| {
            root.create_file("._metainfo2.txt").unwrap();
            root.create_file("Toolbox/._ÜBER ünïcödé.txt").unwrap();
            root.create_file(".DS_Store").unwrap();
            root.create_file("a/.DS_Store").unwrap();
            for dir in [
                ".Spotlight-V100",
                ".fseventsd",
                ".Trashes",
                ".TemporaryItems",
                "System Volume Information",
            ] {
                root.create_dir(dir).unwrap();
            }
            root.create_file(".fseventsd/fseventsd-uuid").unwrap();
        });
        assert!(report.missing.is_empty() && report.mismatched.is_empty());
        let mut junk: Vec<_> = report
            .unexpected
            .iter()
            .map(|u| (u.path.as_str(), u.is_dir, u.os_junk))
            .collect();
        junk.sort();
        let mut expected = vec![
            ("._metainfo2.txt", false, true),
            (".DS_Store", false, true),
            (".Spotlight-V100", true, true),
            (".TemporaryItems", true, true),
            (".Trashes", true, true),
            (".fseventsd", true, true),
            ("System Volume Information", true, true),
            ("Toolbox/._ÜBER ünïcödé.txt", false, true),
            ("a/.DS_Store", false, true),
        ];
        expected.sort();
        assert_eq!(junk, expected);
    }

    #[test]
    fn anything_else_not_in_the_manifest_is_unexpected() {
        let (report, _) = run(|root| {
            root.create_file("notes.txt").unwrap();
            root.create_dir("Extra").unwrap();
            root.create_dir("Extra/Sub").unwrap();
        });
        assert_eq!(
            report.unexpected,
            [
                Unexpected {
                    path: "notes.txt".into(),
                    is_dir: false,
                    os_junk: false
                },
                Unexpected {
                    path: "Extra".into(),
                    is_dir: true,
                    os_junk: false
                },
            ]
        );
    }

    #[test]
    fn letter_case_must_match_exactly() {
        let (report, _) = run(|root| {
            root.remove("lower.txt").unwrap();
            let mut file = root.create_file("LOWER.TXT").unwrap();
            file.write_all(b"lower").unwrap();
        });
        assert_eq!(report.missing, ["lower.txt"]);
        assert_eq!(report.unexpected.len(), 1);
        assert_eq!(report.unexpected[0].path, "LOWER.TXT");
    }

    #[test]
    fn parents_of_listed_entries_are_expected() {
        let (mut device, partition) = formatted(4 * GIB);
        let volume = open_volume(&mut device, &partition).unwrap();
        volume.root_dir().create_dir("A").unwrap();
        volume.root_dir().create_dir("A/B").unwrap();
        volume.root_dir().create_file("A/B/c.txt").unwrap();
        let manifest = Manifest {
            entries: vec![ManifestEntry {
                path: "A/B/c.txt".into(),
                kind: EntryKind::File {
                    size: 0,
                    sha256: Sha256::digest(b"").into(),
                },
            }],
        };
        let report = verify_volume(&volume, &manifest, |_, _| {}).unwrap();
        assert!(report.is_clean(), "{report:?}");
    }
}
