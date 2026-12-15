//! The exFAT host on macOS: `diskutil` formats, mounts and ejects. Erasing
//! an external disk needs no administrator rights, so no password prompt.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::exfat::ExfatHost;
use crate::job::JobError;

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
    <key>VolumeName</key><string>VAGFIX_MAP</string>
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
        };
        assert_eq!(
            mount_point(&info("/Volumes/VAGFIX_MAP")),
            Some(PathBuf::from("/Volumes/VAGFIX_MAP"))
        );
        assert_eq!(mount_point(&info("")), None);
        assert_eq!(mount_point(&Info { mount_point: None }), None);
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
                    label: "VAGFIX_MAP".into(),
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
