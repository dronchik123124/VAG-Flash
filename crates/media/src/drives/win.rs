//! Drive discovery through SetupAPI and storage IOCTLs. The conversion from
//! what the IOCTLs return to [`DriveInfo`] is kept free of FFI so it can be
//! tested on every platform.

#[cfg(windows)]
pub(crate) mod ffi;

use super::{Bus, DriveInfo};

#[cfg(windows)]
pub(super) fn list() -> Result<Vec<DriveInfo>, crate::error::MediaError> {
    let (disks, volumes, system) = ffi::query()?;
    Ok(drives(disks, &volumes, Some(system)))
}

/// One disk interface, as the IOCTLs describe it.
#[derive(Debug, Clone)]
pub(super) struct RawDisk {
    pub instance_id: String,
    pub number: u32,
    pub descriptor: Descriptor,
    pub size: u64,
}

/// The parts of `STORAGE_DEVICE_DESCRIPTOR` we use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Descriptor {
    pub bus_type: i32,
    pub removable_media: bool,
    pub vendor: String,
    pub product: String,
}

#[derive(Debug, Clone)]
pub(super) struct RawVolume {
    /// `\\?\Volume{...}\`.
    pub name: String,
    pub disk_number: u32,
    pub label: String,
    pub mount_points: Vec<String>,
}

/// Parses the output buffer of `IOCTL_STORAGE_QUERY_PROPERTY` for
/// `StorageDeviceProperty`. `None` if it is too short to be one.
pub(super) fn parse_descriptor(bytes: &[u8]) -> Option<Descriptor> {
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    // Field offsets of STORAGE_DEVICE_DESCRIPTOR.
    let removable_media = *bytes.get(10)? != 0;
    let vendor_offset = u32_at(12)?;
    let product_offset = u32_at(16)?;
    let bus_type = u32_at(28)? as i32;
    // Offsets of zero mean the device did not report the string.
    let text = |offset: u32| -> String {
        let start = offset as usize;
        if start == 0 || start >= bytes.len() {
            return String::new();
        }
        let rest = &bytes[start..];
        let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
        String::from_utf8_lossy(&rest[..end]).trim().to_owned()
    };
    Some(Descriptor {
        bus_type,
        removable_media,
        vendor: text(vendor_offset),
        product: text(product_offset),
    })
}

// STORAGE_BUS_TYPE values from winioctl.h.
fn bus(bus_type: i32) -> Bus {
    match bus_type {
        7 => Bus::Usb,
        12 | 13 => Bus::Sd,
        11 => Bus::Sata,
        2 | 3 => Bus::Ata,
        17 => Bus::Nvme,
        1 | 8 | 9 => Bus::Scsi,
        10 => Bus::Sas,
        4 => Bus::FireWire,
        14..=16 => Bus::Virtual,
        _ => Bus::Other,
    }
}

pub(super) fn drives(
    disks: Vec<RawDisk>,
    volumes: &[RawVolume],
    system_disk: Option<u32>,
) -> Vec<DriveInfo> {
    disks
        .into_iter()
        .map(|disk| {
            let own: Vec<&RawVolume> = volumes
                .iter()
                .filter(|v| v.disk_number == disk.number)
                .collect();
            let bus = bus(disk.descriptor.bus_type);
            let vendor = disk.descriptor.vendor;
            DriveInfo {
                id: disk.instance_id,
                os_path: format!(r"\\.\PhysicalDrive{}", disk.number),
                model: disk.descriptor.product,
                vendor: (!vendor.is_empty()).then_some(vendor),
                size: disk.size,
                bus,
                removable: disk.descriptor.removable_media,
                // Windows has no "built in" flag for disks; anything not on an
                // external bus is treated as internal.
                internal: !matches!(bus, Bus::Usb | Bus::Sd | Bus::FireWire),
                is_system: system_disk == Some(disk.number),
                label: own.iter().map(|v| v.label.clone()).find(|l| !l.is_empty()),
                mount_points: own.iter().flat_map(|v| v.mount_points.clone()).collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drives::is_target;

    fn descriptor_bytes(bus_type: i32, removable: bool, vendor: &str, product: &str) -> Vec<u8> {
        let mut bytes = vec![0u8; 36];
        bytes[0..4].copy_from_slice(&1u32.to_le_bytes());
        bytes[10] = removable as u8;
        bytes[28..32].copy_from_slice(&bus_type.to_le_bytes());
        let mut put = |at: usize, text: &str| {
            let offset = bytes.len() as u32;
            bytes[at..at + 4].copy_from_slice(&offset.to_le_bytes());
            bytes.extend_from_slice(text.as_bytes());
            bytes.push(0);
        };
        if !vendor.is_empty() {
            put(12, vendor);
        }
        put(16, product);
        let size = bytes.len() as u32;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());
        bytes
    }

    fn disk(
        number: u32,
        bus_type: i32,
        removable: bool,
        vendor: &str,
        product: &str,
        size: u64,
    ) -> RawDisk {
        RawDisk {
            instance_id: format!(r"FIXTURE\DISK\{number}"),
            number,
            descriptor: parse_descriptor(&descriptor_bytes(bus_type, removable, vendor, product))
                .unwrap(),
            size,
        }
    }

    fn volume(disk_number: u32, label: &str, mount: &str) -> RawVolume {
        RawVolume {
            name: format!(r"\\?\Volume{{{disk_number}}}\"),
            disk_number,
            label: label.into(),
            mount_points: vec![mount.into()],
        }
    }

    /// Internal NVMe (system), internal SATA, USB stick, SD reader, USB hard
    /// disk, and a Windows To Go stick that is the running system.
    fn machine(system_disk: u32) -> Vec<DriveInfo> {
        let disks = vec![
            disk(
                0,
                17,
                false,
                "",
                "Samsung SSD 980 PRO 1TB",
                1_000_204_886_016,
            ),
            disk(1, 11, false, "", "ST2000DM008-2FR102", 2_000_398_934_016),
            disk(2, 7, true, "SanDisk", "Ultra", 30_752_636_928),
            disk(3, 12, true, "", "SD Card", 7_948_206_080),
            disk(4, 7, false, "WD", "Elements 25A2", 2_000_365_289_472),
            disk(5, 7, true, "Kingston", "DataTraveler 3.0", 61_872_793_600),
        ];
        let volumes = vec![
            volume(0, "Windows", r"C:\"),
            volume(1, "Data", r"D:\"),
            volume(2, "VFLASH_FW", r"E:\"),
            volume(3, "VW_MAP", r"F:\"),
            volume(4, "Backup", r"G:\"),
            volume(5, "", r"H:\"),
        ];
        drives(disks, &volumes, Some(system_disk))
    }

    fn target_numbers(drives: &[DriveInfo]) -> Vec<&str> {
        drives
            .iter()
            .filter(|d| is_target(d))
            .map(|d| d.os_path.as_str())
            .collect()
    }

    #[test]
    fn only_removable_usb_and_sd_media_are_targets() {
        let drives = machine(0);
        assert_eq!(
            target_numbers(&drives),
            [
                r"\\.\PhysicalDrive2",
                r"\\.\PhysicalDrive3",
                r"\\.\PhysicalDrive5"
            ]
        );
        assert_eq!((drives[0].bus, drives[0].internal), (Bus::Nvme, true));
        assert!(drives[0].is_system);
        assert_eq!((drives[1].bus, drives[1].internal), (Bus::Sata, true));
        assert_eq!((drives[4].bus, drives[4].removable), (Bus::Usb, false));
    }

    #[test]
    fn system_disk_on_usb_is_never_a_target() {
        let drives = machine(5);
        assert!(drives[5].is_system);
        assert_eq!(
            target_numbers(&drives),
            [r"\\.\PhysicalDrive2", r"\\.\PhysicalDrive3"]
        );
    }

    #[test]
    fn usb_stick_details() {
        let drives = machine(0);
        assert_eq!(
            drives[2],
            DriveInfo {
                id: r"FIXTURE\DISK\2".into(),
                os_path: r"\\.\PhysicalDrive2".into(),
                model: "Ultra".into(),
                vendor: Some("SanDisk".into()),
                size: 30_752_636_928,
                bus: Bus::Usb,
                removable: true,
                internal: false,
                is_system: false,
                label: Some("VFLASH_FW".into()),
                mount_points: vec![r"E:\".into()],
            }
        );
        assert_eq!(drives[3].vendor, None);
        assert_eq!(drives[5].label, None);
    }

    #[test]
    fn descriptor_parsing() {
        let parsed =
            parse_descriptor(&descriptor_bytes(7, true, "  SanDisk ", "Ultra   ")).unwrap();
        assert_eq!(
            parsed,
            Descriptor {
                bus_type: 7,
                removable_media: true,
                vendor: "SanDisk".into(),
                product: "Ultra".into(),
            }
        );
        assert_eq!(parse_descriptor(&[0u8; 20]), None);
        // An offset past the buffer reads as no string rather than panicking.
        let mut bytes = descriptor_bytes(7, false, "", "X");
        bytes[16..20].copy_from_slice(&999u32.to_le_bytes());
        assert_eq!(parse_descriptor(&bytes).unwrap().product, "");
    }
}
