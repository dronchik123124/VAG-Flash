//! Drive discovery through `diskutil -plist`. `diskutil` already resolves
//! APFS containers to their physical stores, which is what tells a USB disk
//! running macOS apart from a plain stick.

use std::collections::BTreeSet;

use serde::Deserialize;

use super::{Bus, DriveInfo};
use crate::error::MediaError;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct List {
    pub all_disks_and_partitions: Vec<ListEntry>,
}

/// A whole disk with its partitions, or a partition.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct ListEntry {
    pub device_identifier: String,
    #[serde(default)]
    pub volume_name: Option<String>,
    #[serde(default)]
    pub mount_point: Option<String>,
    #[serde(default)]
    pub partitions: Vec<ListEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Info {
    pub device_identifier: String,
    #[serde(default)]
    pub parent_whole_disk: Option<String>,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub bus_protocol: Option<String>,
    #[serde(default)]
    pub media_name: Option<String>,
    #[serde(default)]
    pub internal: bool,
    #[serde(default)]
    pub removable_media: bool,
    #[serde(default)]
    pub virtual_or_physical: Option<String>,
    #[serde(default, rename = "APFSPhysicalStores")]
    pub apfs_physical_stores: Vec<PhysicalStore>,
}

#[derive(Debug, Deserialize)]
pub(super) struct PhysicalStore {
    #[serde(rename = "APFSPhysicalStore")]
    pub device: String,
}

#[cfg(target_os = "macos")]
pub(super) fn list() -> Result<Vec<DriveInfo>, MediaError> {
    let list: List = parse(&diskutil(&["list", "-plist", "physical"])?)?;
    let root: Info = parse(&diskutil(&["info", "-plist", "/"])?)?;
    let mut infos = Vec::new();
    for disk in &list.all_disks_and_partitions {
        // A drive pulled between the two calls is simply left out.
        if let Ok(out) = diskutil(&["info", "-plist", &disk.device_identifier]) {
            infos.push(parse(&out)?);
        }
    }
    Ok(drives(&list, &infos, &root))
}

#[cfg(target_os = "macos")]
fn diskutil(args: &[&str]) -> Result<Vec<u8>, MediaError> {
    let output = std::process::Command::new("/usr/sbin/diskutil")
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err(MediaError::Io(std::io::Error::other(format!(
            "diskutil {} exited with {}",
            args.join(" "),
            output.status
        ))));
    }
    Ok(output.stdout)
}

fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, MediaError> {
    plist::from_bytes(bytes)
        .map_err(|e| MediaError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e)))
}

/// `disk7s2` -> `disk7`.
fn whole_disk(device: &str) -> &str {
    match device.strip_prefix("disk").and_then(|rest| rest.find('s')) {
        Some(at) => &device[..4 + at],
        None => device,
    }
}

/// Whole disks that hold the mounted root volume, directly or as APFS
/// physical stores.
fn system_disks(root: &Info) -> BTreeSet<String> {
    let mut disks: BTreeSet<String> = root
        .apfs_physical_stores
        .iter()
        .map(|s| whole_disk(&s.device).to_owned())
        .collect();
    if disks.is_empty() {
        disks.insert(whole_disk(&root.device_identifier).to_owned());
        if let Some(parent) = &root.parent_whole_disk {
            disks.insert(parent.clone());
        }
    }
    disks
}

fn bus(protocol: Option<&str>) -> Bus {
    match protocol.unwrap_or_default() {
        "USB" => Bus::Usb,
        "Secure Digital" => Bus::Sd,
        "SATA" => Bus::Sata,
        "ATA" => Bus::Ata,
        "NVMe" => Bus::Nvme,
        "PCI-Express" | "PCI" => Bus::Pcie,
        "SCSI" => Bus::Scsi,
        "SAS" => Bus::Sas,
        "Thunderbolt" => Bus::Thunderbolt,
        "FireWire" => Bus::FireWire,
        "Disk Image" | "Virtual Interface" => Bus::Virtual,
        _ => Bus::Other,
    }
}

pub(super) fn drives(list: &List, infos: &[Info], root: &Info) -> Vec<DriveInfo> {
    let system = system_disks(root);
    infos
        .iter()
        .map(|info| {
            let id = info.device_identifier.clone();
            let entry = list
                .all_disks_and_partitions
                .iter()
                .find(|e| e.device_identifier == id);
            // A disk without a partition table carries its volume itself.
            let volumes: Vec<&ListEntry> = entry
                .map(|e| std::iter::once(e).chain(&e.partitions).collect())
                .unwrap_or_default();
            let mount_points: Vec<String> = volumes
                .iter()
                .filter_map(|v| v.mount_point.clone())
                .filter(|m| !m.is_empty())
                .collect();
            let label = volumes
                .iter()
                .filter_map(|v| v.volume_name.clone())
                .find(|n| !n.is_empty());
            let mut bus = bus(info.bus_protocol.as_deref());
            if info.virtual_or_physical.as_deref() == Some("Virtual") {
                bus = Bus::Virtual;
            }
            DriveInfo {
                os_path: format!("/dev/r{id}"),
                is_system: system.contains(&id) || mount_points.iter().any(|m| m == "/"),
                id,
                model: info
                    .media_name
                    .clone()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                vendor: None,
                size: info.size,
                bus,
                removable: info.removable_media,
                internal: info.internal,
                label,
                mount_points,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drives::is_target;

    fn fixture<T: serde::de::DeserializeOwned>(name: &str) -> T {
        let path = format!(
            "{}/src/drives/fixtures/macos/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        parse(&std::fs::read(path).unwrap()).unwrap()
    }

    fn scenario(root: &str) -> Vec<DriveInfo> {
        let list: List = fixture("list.plist");
        let infos: Vec<Info> = fixture("info.plist");
        drives(&list, &infos, &fixture(root))
    }

    fn get<'a>(drives: &'a [DriveInfo], id: &str) -> &'a DriveInfo {
        drives.iter().find(|d| d.id == id).unwrap()
    }

    fn target_ids(drives: &[DriveInfo]) -> Vec<&str> {
        drives
            .iter()
            .filter(|d| is_target(d))
            .map(|d| d.id.as_str())
            .collect()
    }

    #[test]
    fn only_removable_usb_and_sd_media_are_targets() {
        let drives = scenario("root_internal.plist");
        // disk0 internal NVMe, disk1 internal SATA, disk6 USB hard disk.
        assert_eq!(target_ids(&drives), ["disk4", "disk5", "disk7", "disk8"]);

        let nvme = get(&drives, "disk0");
        assert!(nvme.is_system && nvme.internal);
        assert_eq!(nvme.bus, Bus::Pcie);
        let sata = get(&drives, "disk1");
        assert_eq!((sata.bus, sata.is_system), (Bus::Sata, false));
        assert_eq!(sata.mount_points, ["/Volumes/Data"]);
        let hdd = get(&drives, "disk6");
        assert_eq!((hdd.bus, hdd.removable), (Bus::Usb, false));
    }

    #[test]
    fn usb_stick_details() {
        let drives = scenario("root_internal.plist");
        assert_eq!(
            *get(&drives, "disk4"),
            DriveInfo {
                id: "disk4".into(),
                os_path: "/dev/rdisk4".into(),
                model: "SanDisk Ultra".into(),
                vendor: None,
                size: 31_037_849_600,
                bus: Bus::Usb,
                removable: true,
                internal: false,
                is_system: false,
                label: Some("VFLASH_FW".into()),
                mount_points: vec!["/Volumes/VFLASH_FW".into()],
            }
        );
        let sd = get(&drives, "disk5");
        assert_eq!((sd.bus, sd.internal), (Bus::Sd, true));
        assert_eq!(sd.label.as_deref(), Some("VW_MAP"));
        let floppy = get(&drives, "disk8");
        assert_eq!(floppy.label.as_deref(), Some("NO NAME"));
        assert_eq!(floppy.mount_points, ["/Volumes/NO NAME"]);
    }

    #[test]
    fn system_disk_on_usb_is_never_a_target() {
        let drives = scenario("root_usb.plist");
        assert!(get(&drives, "disk7").is_system);
        assert!(!get(&drives, "disk0").is_system);
        assert_eq!(target_ids(&drives), ["disk4", "disk5", "disk8"]);
    }

    #[test]
    fn non_apfs_root_marks_its_parent_disk() {
        let drives = scenario("root_hfs.plist");
        assert!(get(&drives, "disk1").is_system);
        assert!(!get(&drives, "disk0").is_system);
    }

    #[test]
    fn whole_disk_names() {
        assert_eq!(whole_disk("disk7s2"), "disk7");
        assert_eq!(whole_disk("disk12s1s1"), "disk12");
        assert_eq!(whole_disk("disk3"), "disk3");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn this_mac_lists_its_system_disk_as_system() {
        let drives = list().unwrap();
        assert!(drives.iter().any(|d| d.is_system), "{drives:#?}");
        assert!(drives.iter().filter(|d| is_target(d)).all(|d| !d.is_system));
    }
}
