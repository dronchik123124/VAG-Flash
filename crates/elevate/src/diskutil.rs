//! The exFAT host on macOS: `diskutil` formats, mounts and ejects. Erasing
//! an external disk needs no administrator rights, so no password prompt.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use vagflash_media::{MediaError, check_backup_saved_mounted, list_drives};

use crate::exfat::ExfatHost;
use crate::job::{Job, JobError, validate};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct List {
    all_disks_and_partitions: Vec<Entry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Entry {
    device_identifier: String,
    #[serde(default)]
    partitions: Vec<Entry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Info {
    #[serde(default)]
    mount_point: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    filesystem_type: Option<String>,
}

fn run(args: &[&str]) -> Result<Vec<u8>, JobError> {
    let output = Command::new("/usr/sbin/diskutil").args(args).output()?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        let message = if message.trim().is_empty() {
            String::from_utf8_lossy(&output.stdout).into_owned()
        } else {
            message.into_owned()
        };
        return Err(JobError::OsFormat(format!(
            "diskutil {}: {}",
            args.join(" "),
            message.trim()
        )));
    }
    Ok(output.stdout)
}

fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, JobError> {
    plist::from_bytes(bytes).map_err(|e| JobError::OsFormat(format!("diskutil output: {e}")))
}

/// The single partition `eraseDisk` made on `disk`.
fn only_partition(list: &List, disk: &str) -> Result<String, JobError> {
    let entry = list
        .all_disks_and_partitions
        .iter()
        .find(|e| e.device_identifier == disk)
        .ok_or_else(|| JobError::OsFormat(format!("{disk} is not listed after erasing")))?;
    match entry.partitions.as_slice() {
        [only] => Ok(only.device_identifier.clone()),
        other => Err(JobError::OsFormat(format!(
            "{disk} has {} partitions after erasing, expected one",
            other.len()
        ))),
    }
}

fn mount_point(info: &Info) -> Option<PathBuf> {
    info.mount_point
        .as_deref()
        .filter(|m| !m.is_empty())
        .map(PathBuf::from)
}

/// The partitions of `disk`, or the disk itself when it has no partition
/// table.
fn volume_ids(list: &List, disk: &str) -> Result<Vec<String>, JobError> {
    let entry = list
        .all_disks_and_partitions
        .iter()
        .find(|e| e.device_identifier == disk)
        .ok_or_else(|| JobError::OsFormat(format!("{disk} is not listed")))?;
    if entry.partitions.is_empty() {
        return Ok(vec![disk.to_owned()]);
    }
    Ok(entry
        .partitions
        .iter()
        .map(|p| p.device_identifier.clone())
        .collect())
}

/// Partitions that never carry a volume a unit could write to: EFI and
/// Microsoft Reserved on GPT disks, Apple boot and recovery helpers, and the
/// APFS container, whose volumes live on a separate synthesized disk. The
/// units read FAT32 and exFAT only.
const NO_UNIT_VOLUME: &[&str] = &[
    "EFI",
    "Microsoft Reserved",
    "Apple_APFS",
    "Apple_APFS_ISC",
    "Apple_APFS_Recovery",
    "Apple_Boot",
    "Apple_KernelCoreDump",
];

/// What `Content` says for a whole disk that holds only a partition table,
/// or nothing at all.
const NO_FILESYSTEM: &[&str] = &[
    "",
    "FDisk_partition_scheme",
    "GUID_partition_scheme",
    "Apple_partition_scheme",
];

/// Checks the mounted volumes for a toolbox backup. A volume macOS cannot
/// mount cannot be read, so the erase is refused, unless it is a helper
/// partition no unit writes to, or a whole disk diskutil finds no filesystem
/// on. A card without a partition table that holds a FAT volume too damaged
/// to mount still shows its content type here, so it is refused.
fn check_volumes(
    volumes: &[(String, Info)],
    disk: &str,
    markers: &[String],
    saved: Option<&Path>,
) -> Result<(), JobError> {
    let mut unreadable = Vec::new();
    for (id, info) in volumes {
        let content = info.content.as_deref().unwrap_or_default();
        let blank = || {
            NO_FILESYSTEM.contains(&content)
                && info
                    .filesystem_type
                    .as_deref()
                    .unwrap_or_default()
                    .is_empty()
        };
        match mount_point(info) {
            Some(root) => check_backup_saved_mounted(&root, markers, saved)?,
            None if NO_UNIT_VOLUME.contains(&content) => {}
            None if id == disk && blank() => {}
            None => unreadable.push(id.as_str()),
        }
    }
    if unreadable.is_empty() {
        Ok(())
    } else {
        Err(MediaError::BackupUnchecked(format!("{} did not mount", unreadable.join(", "))).into())
    }
}

pub(crate) struct Diskutil {
    disk: String,
    partition: Option<String>,
}

impl Diskutil {
    pub(crate) fn new(disk: &str) -> Self {
        Self {
            disk: disk.to_owned(),
            partition: None,
        }
    }

    fn partition(&self) -> Result<&str, JobError> {
        self.partition
            .as_deref()
            .ok_or_else(|| JobError::OsFormat("the drive was not erased".into()))
    }

    fn mounted(&self, partition: &str) -> Result<PathBuf, JobError> {
        let info: Info = parse(&run(&["info", "-plist", partition])?)?;
        mount_point(&info).ok_or_else(|| JobError::OsFormat(format!("{partition} is not mounted")))
    }
}

impl ExfatHost for Diskutil {
    fn check_unmounted_backup(
        &mut self,
        markers: &[String],
        saved: Option<&Path>,
    ) -> Result<(), JobError> {
        // Volumes the user unmounted come back so they can be read. This
        // fails on a disk with nothing to mount, which the listing then shows.
        let _ = run(&["mountDisk", &self.disk]);
        let list: List = parse(&run(&["list", "-plist", &self.disk])?)?;
        let mut volumes = Vec::new();
        for id in volume_ids(&list, &self.disk)? {
            let info: Info = parse(&run(&["info", "-plist", &id])?)?;
            volumes.push((id, info));
        }
        check_volumes(&volumes, &self.disk, markers, saved)
    }

    fn confirm(&mut self, job: &Job) -> Result<(), JobError> {
        validate(job, &list_drives()?).map(|_| ())
    }

    fn erase(&mut self, label: &str) -> Result<PathBuf, JobError> {
        // MBR, not GPT: car units read the first MBR partition.
        run(&["eraseDisk", "ExFAT", label, "MBR", &self.disk])?;
        let list: List = parse(&run(&["list", "-plist", &self.disk])?)?;
        let partition = only_partition(&list, &self.disk)?;
        let info: Info = parse(&run(&["info", "-plist", &partition])?)?;
        if mount_point(&info).is_none() {
            run(&["mount", &partition])?;
        }
        let root = self.mounted(&partition)?;
        self.partition = Some(partition);
        Ok(root)
    }

    fn quiet(&mut self, root: &Path) {
        // Spotlight skips volumes with this file and fseventsd stops logging
        // when it finds no_log; both are swept before the read-back.
        let _ = std::fs::write(root.join(".metadata_never_index"), b"");
        let events = root.join(".fseventsd");
        if std::fs::create_dir_all(&events).is_ok() {
            let _ = std::fs::write(events.join("no_log"), b"");
        }
    }

    fn remount_read_only(&mut self, _root: &Path) -> Result<PathBuf, JobError> {
        let partition = self.partition()?.to_owned();
        run(&["unmount", &partition])?;
        run(&["mount", "readOnly", &partition])?;
        self.mounted(&partition)
    }

    fn eject(&mut self) -> bool {
        run(&["eject", &self.disk]).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>AllDisks</key><array><string>disk4</string><string>disk4s1</string></array>
<key>AllDisksAndPartitions</key><array><dict>
  <key>Content</key><string>FDisk_partition_scheme</string>
  <key>DeviceIdentifier</key><string>disk4</string>
  <key>Partitions</key><array><dict>
    <key>Content</key><string>Windows_NT</string>
    <key>DeviceIdentifier</key><string>disk4s1</string>
    <key>VolumeName</key><string>VFLASH_MAP</string>
  </dict></array>
</dict></array>
</dict></plist>"#;

    #[test]
    fn the_erased_partition_is_found() {
        let list: List = parse(LIST.as_bytes()).unwrap();
        assert_eq!(only_partition(&list, "disk4").unwrap(), "disk4s1");
        assert!(only_partition(&list, "disk5").is_err());
    }

    #[test]
    fn an_empty_mount_point_means_not_mounted() {
        let info = |m: &str| Info {
            mount_point: Some(m.into()),
            content: None,
            filesystem_type: None,
        };
        assert_eq!(
            mount_point(&info("/Volumes/VFLASH_MAP")),
            Some(PathBuf::from("/Volumes/VFLASH_MAP"))
        );
        assert_eq!(mount_point(&info("")), None);
        let unmounted = Info {
            mount_point: None,
            content: None,
            filesystem_type: None,
        };
        assert_eq!(mount_point(&unmounted), None);
    }

    #[test]
    fn volumes_are_the_partitions_or_the_whole_disk() {
        let list: List = parse(LIST.as_bytes()).unwrap();
        assert_eq!(volume_ids(&list, "disk4").unwrap(), ["disk4s1"]);
        let bare = List {
            all_disks_and_partitions: vec![Entry {
                device_identifier: "disk5".into(),
                partitions: Vec::new(),
            }],
        };
        assert_eq!(volume_ids(&bare, "disk5").unwrap(), ["disk5"]);
        assert!(volume_ids(&bare, "disk6").is_err());
    }

    #[test]
    fn an_unmounted_card_is_erased_only_after_its_volumes_are_read() {
        let card = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(card.path().join("backup/MU1234")).unwrap();
        std::fs::write(card.path().join("backup/MU1234/ifs.bin"), b"unit").unwrap();
        let markers = vec!["backup".to_owned()];
        let volume = |id: &str, mount: Option<&Path>, content: &str| {
            (
                id.to_owned(),
                Info {
                    mount_point: mount.map(|m| m.to_string_lossy().into_owned()),
                    content: Some(content.to_owned()),
                    filesystem_type: None,
                },
            )
        };

        let toolbox = [volume("disk4s1", Some(card.path()), "DOS_FAT_32")];
        let err = check_volumes(&toolbox, "disk4", &markers, None).unwrap_err();
        assert_eq!(err.code(), "backup_not_saved");

        let empty = tempfile::tempdir().unwrap();
        let gpt = [
            volume("disk4s1", None, "EFI"),
            volume("disk4s2", Some(empty.path()), "Microsoft Basic Data"),
        ];
        check_volumes(&gpt, "disk4", &markers, None).unwrap();

        let unreadable = [volume("disk4s1", None, "Linux")];
        let err = check_volumes(&unreadable, "disk4", &markers, None).unwrap_err();
        assert_eq!(err.code(), "backup_unchecked");

        let blank = [volume("disk4", None, "")];
        check_volumes(&blank, "disk4", &markers, None).unwrap();
        let empty_table = [volume("disk4", None, "FDisk_partition_scheme")];
        check_volumes(&empty_table, "disk4", &markers, None).unwrap();

        // A FAT32 card without a partition table that macOS failed to mount.
        let dirty = [volume("disk4", None, "DOS_FAT_32")];
        let err = check_volumes(&dirty, "disk4", &markers, None).unwrap_err();
        assert_eq!(err.code(), "backup_unchecked");
        let mut detected = volume("disk4", None, "");
        detected.1.filesystem_type = Some("msdos".into());
        let err = check_volumes(&[detected], "disk4", &markers, None).unwrap_err();
        assert_eq!(err.code(), "backup_unchecked");

        let helpers = [
            volume("disk4s1", None, "EFI"),
            volume("disk4s2", None, "Microsoft Reserved"),
            volume("disk4s3", None, "Apple_APFS"),
            volume("disk4s4", Some(empty.path()), "Microsoft Basic Data"),
        ];
        check_volumes(&helpers, "disk4", &markers, None).unwrap();
    }

    /// The whole exFAT path through the real diskutil on a disk image: erase,
    /// copy, sweep, read-only remount, read-back, eject. Not run by default
    /// because it changes the machine's disk list for a few seconds:
    /// `cargo test -p vagflash-elevate -- --ignored exfat_on_an_image`.
    #[test]
    #[ignore = "attaches a disk image; run by hand on macOS"]
    fn exfat_on_an_image() {
        use crate::exfat::run_exfat;
        use crate::job::{Job, Operation, Stage, Target};
        use vagflash_media::{Bus, DriveInfo, TreeTarget, hash_tree, plan_tree_for};

        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("stick.img");
        std::fs::File::create(&image)
            .unwrap()
            .set_len(256 << 20)
            .unwrap();
        let out = Command::new("/usr/bin/hdiutil")
            .args([
                "attach",
                "-nomount",
                "-imagekey",
                "diskimage-class=CRawDiskImage",
                &image.to_string_lossy(),
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        let whole = String::from_utf8(out.stdout)
            .unwrap()
            .split_whitespace()
            .next()
            .and_then(|d| d.strip_prefix("/dev/"))
            .unwrap()
            .to_owned();
        let detach = || {
            let _ = Command::new("/usr/bin/hdiutil")
                .args(["detach", "-force", &format!("/dev/{whole}")])
                .output();
        };

        let result = std::panic::catch_unwind(|| {
            let staging = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(staging.path().join("Update/maps")).unwrap();
            std::fs::write(
                staging.path().join("Update/maps/data.bin"),
                vec![5u8; 3 << 20],
            )
            .unwrap();
            std::fs::write(staging.path().join("metainfo2.txt"), b"[common]\n").unwrap();
            let plan = plan_tree_for(staging.path(), TreeTarget::Exfat).unwrap();
            let drive = DriveInfo {
                id: whole.clone(),
                os_path: format!("/dev/r{whole}"),
                model: "Disk Image".into(),
                vendor: None,
                size: 256 << 20,
                bus: Bus::Virtual,
                removable: true,
                internal: false,
                is_system: false,
                label: None,
                mount_points: Vec::new(),
            };
            let job = Job {
                target: Target::of(&drive),
                operation: Operation::FormatExfat {
                    label: "VFLASH_MAP".into(),
                    backup_markers: Vec::new(),
                    saved_backup: None,
                },
                staging: staging.path().to_owned(),
                manifest: hash_tree(&plan).unwrap(),
            };
            let mut stages = Vec::new();
            let report = run_exfat(&job, &drive, &mut Diskutil::new(&whole), &mut |s, _, _| {
                stages.push(s)
            })
            .unwrap_or_else(|e| panic!("exFAT failed after {stages:?}: {e:?}"));
            assert!(report.verify.is_clean(), "{:?}", report.verify);
            assert!(report.ejected);
            assert!(stages.contains(&Stage::Verify));
            assert!(!Path::new(&format!("/dev/{whole}")).exists());
        });
        detach();
        result.unwrap();
    }
}
