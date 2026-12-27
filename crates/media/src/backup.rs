//! Toolbox cards hold the unit's own backup after installation (PLAN §3
//! item 3). Formatting such a card is refused until the backup is copied to
//! the computer and the copy is proven to match the card.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::block::BlockDevice;
use crate::error::MediaError;
use crate::fat::{Volume, VolumeDir, VolumeEntry, open_volume_for_reading};
use crate::manifest::{EntryKind, Manifest, ManifestEntry};
use crate::mbr::{Partition, read_partition};
use crate::writer::check_name;

/// Written last, so a backup folder without it is an unfinished copy.
pub const BACKUP_MANIFEST: &str = "manifest.json";
/// The copied entries live here, apart from the manifest.
pub const BACKUP_FILES: &str = "files";
const UNASSIGNED: &str = "unassigned";
const BUFFER_SIZE: usize = 1 << 20;

/// A backup folder under the app's backup root, for the Drives page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedBackup {
    /// Garage car id, or "unassigned".
    pub car: String,
    /// UTC time the copy was made, as `YYYYMMDDTHHMMSSZ`.
    pub taken: String,
    pub path: PathBuf,
    pub size: u64,
    pub files: usize,
}

/// The FAT32 volume a unit could have written its backup to: the first MBR
/// partition, or the whole card when it has no partition table. `None` when
/// sector 0 holds neither, as on a blank card or one with exFAT, NTFS or
/// GPT, or when the partition holds FAT12/16, which no unit writes a backup
/// to; mounted volumes of those kinds are checked before the drive is
/// unmounted. The volume is only read.
fn backup_volume<D: BlockDevice>(
    device: &mut D,
) -> Result<Option<Volume<ReadOnly<&mut D>>>, MediaError> {
    let partition = match read_partition(device) {
        Ok(partition) => partition,
        Err(MediaError::NoPartition) => match superfloppy(device)? {
            Some(partition) => partition,
            None => return Ok(None),
        },
        Err(e) => return Err(e),
    };
    let fs_info = fs_info_range(device, &partition)?;
    match open_volume_for_reading(ReadOnly { device, fs_info }, &partition) {
        Ok(volume) => Ok(Some(volume)),
        Err(MediaError::NotFat32) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Byte range of the FSInfo structure of a FAT32 boot sector, if it has one.
pub(crate) fn fs_info_range<D: BlockDevice>(
    device: &mut D,
    partition: &Partition,
) -> Result<Option<(u64, u64)>, MediaError> {
    let mut boot = vec![0u8; partition.sector_size.max(512) as usize];
    device.read_at(partition.offset(), &mut boot)?;
    if &boot[82..90] != b"FAT32   " {
        return Ok(None);
    }
    let bytes_per_sector = u64::from(u16::from_le_bytes([boot[11], boot[12]]));
    let sector = u64::from(u16::from_le_bytes([boot[48], boot[49]]));
    if bytes_per_sector < 512 || sector == 0 || sector == 0xFFFF {
        return Ok(None);
    }
    let start = partition.offset() + sector * bytes_per_sector;
    Ok(Some((start, start + FS_INFO.len() as u64)))
}

/// FSInfo with valid signatures and the free count and next free cluster
/// marked unknown.
const FS_INFO: [u8; 512] = {
    let mut sector = [0u8; 512];
    let lead = 0x4161_5252u32.to_le_bytes();
    let structure = 0x6141_7272u32.to_le_bytes();
    let trail = 0xAA55_0000u32.to_le_bytes();
    let mut i = 0;
    while i < 4 {
        sector[i] = lead[i];
        sector[484 + i] = structure[i];
        sector[488 + i] = 0xFF;
        sector[492 + i] = 0xFF;
        sector[508 + i] = trail[i];
        i += 1;
    }
    sector
};

/// The device as the backup checks see it: writes are refused, and the
/// FSInfo sector reads as a valid one. Some formatters (dashcams among them)
/// leave it without the signatures the FAT parser insists on, although the
/// volume itself reads fine; nothing here uses the free-space hints it holds.
struct ReadOnly<D> {
    device: D,
    fs_info: Option<(u64, u64)>,
}

impl<D: BlockDevice> BlockDevice for ReadOnly<D> {
    fn sector_size(&self) -> u32 {
        self.device.sector_size()
    }
    fn len(&self) -> u64 {
        self.device.len()
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.device.read_at(offset, buf)?;
        if let Some((start, end)) = self.fs_info {
            let from = start.max(offset);
            let to = end.min(offset + buf.len() as u64);
            for at in from..to {
                buf[(at - offset) as usize] = FS_INFO[(at - start) as usize];
            }
        }
        Ok(())
    }
    fn write_at(&mut self, _: u64, _: &[u8]) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the backup check only reads",
        ))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Some cameras and formatters put FAT32 on the whole card, boot sector in
/// sector 0, with no partition table.
fn superfloppy<D: BlockDevice>(device: &mut D) -> Result<Option<Partition>, MediaError> {
    let sector_size = device.sector_size();
    let mut sector0 = vec![0u8; sector_size as usize];
    device.read_at(0, &mut sector0)?;
    let fat32 = sector0.len() >= 512
        && sector0[510..512] == [0x55, 0xAA]
        && &sector0[82..90] == b"FAT32   ";
    if !fat32 {
        return Ok(None);
    }
    let sectors = device.len() / u64::from(sector_size);
    Ok(Some(Partition {
        first_lba: 0,
        sectors: u32::try_from(sectors).unwrap_or(u32::MAX),
        sector_size,
    }))
}

/// The markers present on the device, spelled as on the volume. A device
/// without a FAT32 volume has no backup this app could save, so it yields an
/// empty list; a FAT32 volume that cannot be read is an error.
pub fn find_backups<D: BlockDevice>(
    mut device: D,
    markers: &[String],
) -> Result<Vec<String>, MediaError> {
    let markers = normalize(markers)?;
    match backup_volume(&mut device)? {
        Some(volume) => found(&volume, &markers),
        None => Ok(Vec::new()),
    }
}

/// Refuses a format while the device holds a backup that `saved` (a folder
/// made by [`save_backup`]) does not hold byte for byte. The saved copy is
/// hashed again here, so a copy damaged or edited since does not count.
/// A FAT32 volume that cannot be read is refused too, so a damaged toolbox
/// card is never taken for one without a backup.
pub fn check_backup_saved<D: BlockDevice>(
    mut device: D,
    markers: &[String],
    saved: Option<&Path>,
) -> Result<(), MediaError> {
    let markers = normalize(markers)?;
    let volume = match backup_volume(&mut device) {
        Ok(Some(volume)) => volume,
        Ok(None) => return Ok(()),
        Err(e) => return Err(MediaError::BackupUnchecked(e.to_string())),
    };
    let found = found(&volume, &markers)?;
    if found.is_empty() {
        return Ok(());
    }
    let not_saved = || MediaError::BackupNotSaved {
        found: found.clone(),
    };
    let Some(saved) = saved else {
        return Err(not_saved());
    };
    let copy = verify_saved_backup(saved).map_err(|e| match e {
        MediaError::Io(_) => not_saved(),
        other => other,
    })?;
    if copy.sorted() != hash_entries(&volume, &found)?.sorted() {
        return Err(not_saved());
    }
    Ok(())
}

/// [`check_backup_saved`] for a drive the operating system shows no volume
/// of. A card with exFAT, NTFS or GPT then went past every check: nobody
/// read it as files, and this crate reads only FAT32. It is refused here.
pub fn check_backup_saved_unmounted<D: BlockDevice>(
    mut device: D,
    markers: &[String],
    saved: Option<&Path>,
) -> Result<(), MediaError> {
    let mut sector0 = vec![0u8; device.sector_size().max(512) as usize];
    device.read_at(0, &mut sector0)?;
    if holds_unreadable_volume(&sector0) {
        return Err(MediaError::BackupUnchecked(
            "the drive has a volume that is not FAT32 and is not mounted".into(),
        ));
    }
    check_backup_saved(device, markers, saved)
}

fn holds_unreadable_volume(sector0: &[u8]) -> bool {
    if sector0[510..512] != [0x55, 0xAA] {
        return false;
    }
    if matches!(&sector0[3..11], b"EXFAT   " | b"NTFS    ") {
        return true;
    }
    if &sector0[82..90] == b"FAT32   " || &sector0[54..58] == b"FAT1" {
        return false;
    }
    // Empty entries, FAT12/16, which no unit writes a backup to, and FAT32,
    // which is read below.
    (0..4).any(|i| {
        !matches!(
            sector0[446 + i * 16 + 4],
            0x00 | 0x01 | 0x04 | 0x06 | 0x0B | 0x0C | 0x0E
        )
    })
}

/// Copies every marker found on the device into `destination`, which must
/// not exist yet, then reads the copy back and compares it with the hashes
/// taken while reading the card. The manifest is written only after that
/// check passes; a failed copy is deleted. Returns the manifest, empty (and
/// nothing created) when the device holds no backup.
pub fn save_backup<D: BlockDevice>(
    mut device: D,
    markers: &[String],
    destination: &Path,
) -> Result<Manifest, MediaError> {
    let markers = normalize(markers)?;
    let volume = backup_volume(&mut device)?.ok_or(MediaError::NoPartition)?;
    let found = found(&volume, &markers)?;
    if found.is_empty() {
        return Ok(Manifest::default());
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(destination)?;
    let result = copy_and_check(&volume, &found, destination);
    if result.is_err() {
        let _ = fs::remove_dir_all(destination);
    }
    result
}

fn copy_and_check<D: BlockDevice>(
    volume: &Volume<D>,
    found: &[String],
    destination: &Path,
) -> Result<Manifest, MediaError> {
    let files = destination.join(BACKUP_FILES);
    fs::create_dir(&files)?;
    let mut manifest = Manifest::default();
    let mut buf = vec![0u8; BUFFER_SIZE];
    walk_found(volume, found, &mut |path, entry| {
        let target = host_path(&files, path)?;
        let kind = if entry.is_dir() {
            fs::create_dir_all(&target)?;
            EntryKind::Dir
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut output = File::create_new(&target)?;
            let (size, sha256) = stream(&mut entry.to_file(), &mut buf, |chunk| {
                output.write_all(chunk)
            })?;
            output.sync_all()?;
            EntryKind::File { size, sha256 }
        };
        manifest.entries.push(ManifestEntry {
            path: path.to_owned(),
            kind,
        });
        Ok(())
    })?;
    if hash_copy(&files, &manifest)?.sorted() != manifest.sorted() {
        return Err(MediaError::BackupCopyMismatch);
    }
    let json = serde_json::to_vec_pretty(&manifest).map_err(io::Error::other)?;
    let mut output = File::create_new(destination.join(BACKUP_MANIFEST))?;
    output.write_all(&json)?;
    output.sync_all()?;
    Ok(manifest)
}

/// Reads a saved backup's manifest and hashes its files again. Fails if any
/// file is missing, has changed, or was added.
pub fn verify_saved_backup(folder: &Path) -> Result<Manifest, MediaError> {
    let json = fs::read(folder.join(BACKUP_MANIFEST))?;
    let manifest: Manifest = serde_json::from_slice(&json).map_err(io::Error::other)?;
    let files = folder.join(BACKUP_FILES);
    if hash_copy(&files, &manifest)?.sorted() != manifest.sorted()
        || host_entries(&files, "")? != expected_entries(&manifest)
    {
        return Err(MediaError::BackupCopyMismatch);
    }
    Ok(manifest)
}

/// `<root>/<car or "unassigned">/<UTC timestamp>` for a new backup.
pub fn new_backup_folder(
    root: &Path,
    car: Option<&str>,
    now: SystemTime,
) -> Result<PathBuf, MediaError> {
    let car = match car {
        Some(car) if valid_car_id(car) => car,
        Some(car) => return Err(MediaError::InvalidCarId(car.to_owned())),
        None => UNASSIGNED,
    };
    Ok(root.join(car).join(timestamp(now)))
}

/// Every finished backup under `root`, newest first. Folders without a
/// readable manifest are unfinished copies and are left out.
pub fn list_backups(root: &Path) -> Result<Vec<SavedBackup>, MediaError> {
    let mut out = Vec::new();
    let cars = match fs::read_dir(root) {
        Ok(cars) => cars,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e.into()),
    };
    for car in cars {
        let car = car?;
        let Ok(car_name) = car.file_name().into_string() else {
            continue;
        };
        if !car.file_type()?.is_dir() {
            continue;
        }
        for backup in fs::read_dir(car.path())? {
            let backup = backup?;
            let Ok(taken) = backup.file_name().into_string() else {
                continue;
            };
            let path = backup.path();
            let Ok(json) = fs::read(path.join(BACKUP_MANIFEST)) else {
                continue;
            };
            let Ok(manifest) = serde_json::from_slice::<Manifest>(&json) else {
                continue;
            };
            out.push(SavedBackup {
                car: car_name.clone(),
                taken,
                path,
                size: manifest.total_file_bytes(),
                files: manifest
                    .entries
                    .iter()
                    .filter(|e| matches!(e.kind, EntryKind::File { .. }))
                    .count(),
            });
        }
    }
    out.sort_by(|a, b| b.taken.cmp(&a.taken).then(a.car.cmp(&b.car)));
    Ok(out)
}

fn valid_car_id(car: &str) -> bool {
    !car.is_empty()
        && car.len() <= 64
        && car != UNASSIGNED
        && car
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn timestamp(now: SystemTime) -> String {
    let secs = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (y, m, d) = civil_from_days(days as i64);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

// Howard Hinnant's days-to-civil algorithm, for the Gregorian calendar.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// Marker paths from the catalog without leading or trailing slashes, each
/// part a valid FAT name.
fn normalize(markers: &[String]) -> Result<Vec<String>, MediaError> {
    markers
        .iter()
        .map(|marker| {
            let trimmed = marker.trim_matches('/');
            for part in trimmed.split('/') {
                check_name(part).map_err(|reason| MediaError::InvalidMarker {
                    marker: marker.clone(),
                    reason,
                })?;
            }
            Ok(trimmed.to_owned())
        })
        .collect()
}

/// Looks each marker up the way FAT does, without regard to letter case, and
/// returns the volume's spelling. Markers inside another found marker are
/// dropped, so nothing is copied twice.
fn found<D: BlockDevice>(
    volume: &Volume<D>,
    markers: &[String],
) -> Result<Vec<String>, MediaError> {
    let mut out: Vec<String> = Vec::new();
    for marker in markers {
        if let Some(path) = lookup(volume.root_dir(), marker)? {
            out.push(path);
        }
    }
    let mut kept = Vec::new();
    for path in drop_nested(out) {
        let mut bytes = 0;
        walk_found(volume, std::slice::from_ref(&path), &mut |_, entry| {
            if !entry.is_dir() {
                bytes += entry.len();
            }
            Ok(())
        })?;
        if bytes > 0 {
            kept.push(path);
        }
    }
    Ok(kept)
}

/// A fresh M.I.B. card ships `backup/` with two empty placeholder files and
/// no unit data, so a marker holding no bytes has nothing to save.
fn holds_data(path: &Path) -> Result<bool, MediaError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_file() {
        return Ok(meta.len() > 0);
    }
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            if holds_data(&entry?.path())? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn drop_nested(mut out: Vec<String>) -> Vec<String> {
    out.sort();
    out.dedup();
    let all = out.clone();
    out.retain(|path| {
        !all.iter()
            .any(|other| other != path && path.starts_with(&format!("{other}/")))
    });
    out
}

/// [`check_backup_saved`] for a volume the operating system has mounted at
/// `root`, used before the OS formatter erases a drive.
pub fn check_backup_saved_mounted(
    root: &Path,
    markers: &[String],
    saved: Option<&Path>,
) -> Result<(), MediaError> {
    let markers = normalize(markers)?;
    let found = found_mounted(root, &markers)?;
    if found.is_empty() {
        return Ok(());
    }
    let not_saved = || MediaError::BackupNotSaved {
        found: found.clone(),
    };
    let Some(saved) = saved else {
        return Err(not_saved());
    };
    let copy = verify_saved_backup(saved).map_err(|e| match e {
        MediaError::Io(_) => not_saved(),
        other => other,
    })?;
    if copy.sorted() != hash_mounted(root, &found)?.sorted() {
        return Err(not_saved());
    }
    Ok(())
}

/// The markers present under `root`, spelled as on the volume, matched
/// without regard to letter case as FAT and exFAT do.
pub fn find_backups_mounted(root: &Path, markers: &[String]) -> Result<Vec<String>, MediaError> {
    found_mounted(root, &normalize(markers)?)
}

fn found_mounted(root: &Path, markers: &[String]) -> Result<Vec<String>, MediaError> {
    let mut out = Vec::new();
    'markers: for marker in markers {
        let mut dir = root.to_owned();
        let mut spelled = Vec::new();
        for part in marker.split('/') {
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue 'markers,
                Err(e) if e.kind() == io::ErrorKind::NotADirectory => continue 'markers,
                Err(e) => return Err(e.into()),
            };
            let mut next = None;
            for entry in entries {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.to_uppercase() == part.to_uppercase() {
                    next = Some(name);
                    break;
                }
            }
            let Some(name) = next else {
                continue 'markers;
            };
            dir = dir.join(&name);
            spelled.push(name);
        }
        if holds_data(&dir)? {
            out.push(spelled.join("/"));
        }
    }
    Ok(drop_nested(out))
}

fn hash_mounted(root: &Path, found: &[String]) -> Result<Manifest, MediaError> {
    fn visit(
        path: &Path,
        name: &str,
        manifest: &mut Manifest,
        buf: &mut [u8],
    ) -> Result<(), MediaError> {
        let meta = fs::symlink_metadata(path)?;
        if meta.is_dir() {
            manifest.entries.push(ManifestEntry {
                path: name.to_owned(),
                kind: EntryKind::Dir,
            });
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                let child = format!("{name}/{}", entry.file_name().to_string_lossy());
                visit(&entry.path(), &child, manifest, buf)?;
            }
        } else if meta.is_file() {
            let (size, sha256) = stream(&mut File::open(path)?, buf, |_| Ok(()))?;
            manifest.entries.push(ManifestEntry {
                path: name.to_owned(),
                kind: EntryKind::File { size, sha256 },
            });
        }
        Ok(())
    }
    let mut manifest = Manifest::default();
    let mut buf = vec![0u8; BUFFER_SIZE];
    for path in found {
        visit(&host_path(root, path)?, path, &mut manifest, &mut buf)?;
    }
    Ok(manifest)
}

fn lookup<D: BlockDevice>(
    root: VolumeDir<'_, D>,
    marker: &str,
) -> Result<Option<String>, MediaError> {
    let mut dir = root;
    let mut spelled = Vec::new();
    let parts: Vec<&str> = marker.split('/').collect();
    for (i, part) in parts.iter().enumerate() {
        let mut next = None;
        for entry in dir.iter() {
            let entry = entry?;
            if entry.file_name().to_uppercase() == part.to_uppercase() {
                next = Some(entry);
                break;
            }
        }
        let Some(entry) = next else {
            return Ok(None);
        };
        spelled.push(entry.file_name());
        if i + 1 < parts.len() {
            if !entry.is_dir() {
                return Ok(None);
            }
            dir = entry.to_dir();
        }
    }
    Ok(Some(spelled.join("/")))
}

type Visit<'v, D> = dyn FnMut(&str, &VolumeEntry<'_, D>) -> Result<(), MediaError> + 'v;

/// Calls `visit` for every found path and, for directories, everything
/// below it, parents before children.
fn walk_found<D: BlockDevice>(
    volume: &Volume<D>,
    found: &[String],
    visit: &mut Visit<'_, D>,
) -> Result<(), MediaError> {
    fn below<D: BlockDevice>(
        dir: VolumeDir<'_, D>,
        prefix: &str,
        visit: &mut Visit<'_, D>,
    ) -> Result<(), MediaError> {
        for entry in dir.iter() {
            let entry = entry?;
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let path = format!("{prefix}/{name}");
            visit(&path, &entry)?;
            if entry.is_dir() {
                below(entry.to_dir(), &path, visit)?;
            }
        }
        Ok(())
    }

    for path in found {
        let (parent, name) = match path.rsplit_once('/') {
            Some((parent, name)) => (Some(parent), name),
            None => (None, path.as_str()),
        };
        let root = volume.root_dir();
        let dir = match parent {
            Some(parent) => root.open_dir(parent)?,
            None => root,
        };
        for entry in dir.iter() {
            let entry = entry?;
            if entry.file_name() != name {
                continue;
            }
            visit(path, &entry)?;
            if entry.is_dir() {
                below(entry.to_dir(), path, visit)?;
            }
            break;
        }
    }
    Ok(())
}

fn hash_entries<D: BlockDevice>(
    volume: &Volume<D>,
    found: &[String],
) -> Result<Manifest, MediaError> {
    let mut manifest = Manifest::default();
    let mut buf = vec![0u8; BUFFER_SIZE];
    walk_found(volume, found, &mut |path, entry| {
        let kind = if entry.is_dir() {
            EntryKind::Dir
        } else {
            let (size, sha256) = stream(&mut entry.to_file(), &mut buf, |_| Ok(()))?;
            EntryKind::File { size, sha256 }
        };
        manifest.entries.push(ManifestEntry {
            path: path.to_owned(),
            kind,
        });
        Ok(())
    })?;
    Ok(manifest)
}

/// Hashes the copy of each manifest entry; entries missing from the copy
/// are left out, so the result differs from the manifest.
fn hash_copy(files: &Path, manifest: &Manifest) -> Result<Manifest, MediaError> {
    let mut out = Manifest::default();
    let mut buf = vec![0u8; BUFFER_SIZE];
    for entry in &manifest.entries {
        let path = host_path(files, &entry.path)?;
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let kind = if meta.is_dir() {
            EntryKind::Dir
        } else if meta.is_file() {
            let (size, sha256) = stream(&mut File::open(&path)?, &mut buf, |_| Ok(()))?;
            EntryKind::File { size, sha256 }
        } else {
            continue;
        };
        out.entries.push(ManifestEntry {
            path: entry.path.clone(),
            kind,
        });
    }
    Ok(out)
}

/// Every path in the copy, `/` separated.
fn host_entries(dir: &Path, prefix: &str) -> io::Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if entry.file_type()?.is_dir() {
            out.extend(host_entries(&entry.path(), &path)?);
        }
        out.insert(path);
    }
    Ok(out)
}

/// The manifest's paths and their parents, which a marker such as
/// `Dumps/eeprom.bin` brings along without listing.
fn expected_entries(manifest: &Manifest) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for entry in &manifest.entries {
        let mut path = entry.path.as_str();
        out.insert(path.to_owned());
        while let Some((parent, _)) = path.rsplit_once('/') {
            out.insert(parent.to_owned());
            path = parent;
        }
    }
    out
}

/// Joins a volume path onto a host folder. Every part is checked, so a name
/// from the card can never climb out of the folder.
fn host_path(base: &Path, path: &str) -> Result<PathBuf, MediaError> {
    let mut out = base.to_path_buf();
    for part in path.split('/') {
        check_name(part).map_err(|reason| MediaError::InvalidName {
            path: PathBuf::from(path),
            reason,
        })?;
        out.push(part);
    }
    Ok(out)
}

fn stream(
    input: &mut impl Read,
    buf: &mut [u8],
    mut sink: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<(u64, [u8; 32])> {
    let mut hasher = Sha256::new();
    let mut size = 0u64;
    loop {
        let n = input.read(buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        sink(&buf[..n])?;
        size += n as u64;
    }
    Ok((size, hasher.finalize().into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::MemoryDevice;
    use crate::fat::{FormatOptions, VolumeLabel, format_fat32, open_volume};
    use crate::mbr::write_partition_table;
    use std::time::Duration;

    const MIB: u64 = 1 << 20;

    // Synthetic marker paths: the catalog has none yet, and real ones must
    // come from the toolbox sources, not from tests.
    fn markers() -> Vec<String> {
        vec!["UnitBackup/".into(), "Dumps/eeprom.bin".into()]
    }

    fn card(files: &[(&str, &[u8])], dirs: &[&str]) -> MemoryDevice {
        let mut device = MemoryDevice::new(128 * MIB, 512).unwrap();
        let partition = write_partition_table(&mut device, [1, 2, 3, 4]).unwrap();
        let mut options = FormatOptions::new(VolumeLabel::new("TOOLBOX").unwrap(), 7);
        options.cluster_size = 512;
        format_fat32(&mut device, &partition, &options).unwrap();
        let volume = open_volume(&mut device, &partition).unwrap();
        let root = volume.root_dir();
        for dir in dirs {
            root.create_dir(dir).unwrap();
        }
        for (path, data) in files {
            root.create_file(path).unwrap().write_all(data).unwrap();
        }
        drop(root);
        volume.unmount().unwrap();
        device
    }

    fn backup_card() -> MemoryDevice {
        card(
            &[
                ("unitbackup/MU1234/flash.img", &[0x5A; 300_000]),
                ("unitbackup/MU1234/coding.txt", b"coding"),
                ("Dumps/eeprom.bin", &[0xEE; 4096]),
                ("Dumps/other.bin", b"not a marker"),
                ("toolbox.sh", b"#!/bin/sh"),
            ],
            &[
                "unitbackup",
                "unitbackup/MU1234",
                "unitbackup/empty",
                "Dumps",
            ],
        )
    }

    #[test]
    fn markers_are_found_regardless_of_case() {
        let found = find_backups(backup_card(), &markers()).unwrap();
        assert_eq!(found, ["Dumps/eeprom.bin", "unitbackup"]);
    }

    #[test]
    fn a_fresh_toolbox_placeholder_is_not_a_backup() {
        let markers = vec!["backup".to_owned()];
        let placeholder: [(&str, &[u8]); 2] = [
            ("backup/Backups are stored here", b""),
            ("backup/logs/Logs are stored here", b""),
        ];
        let fresh = || card(&placeholder, &["backup", "backup/logs"]);
        assert!(find_backups(fresh(), &markers).unwrap().is_empty());
        check_backup_saved(fresh(), &markers, None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        assert!(
            save_backup(fresh(), &markers, &dir.path().join("copy"))
                .unwrap()
                .entries
                .is_empty()
        );
        assert!(!dir.path().join("copy").exists());

        let mut used = placeholder.to_vec();
        used.push(("backup/logs/mib.log", b"log"));
        let used = card(&used, &["backup", "backup/logs"]);
        assert_eq!(find_backups(used, &markers).unwrap(), ["backup"]);

        let mounted = tempfile::tempdir().unwrap();
        let root = mounted.path();
        fs::create_dir_all(root.join("backup/logs")).unwrap();
        for (path, _) in placeholder {
            File::create(root.join(path)).unwrap();
        }
        assert!(find_backups_mounted(root, &markers).unwrap().is_empty());
        check_backup_saved_mounted(root, &markers, None).unwrap();
        fs::write(root.join("backup/logs/mib.log"), "log").unwrap();
        assert_eq!(find_backups_mounted(root, &markers).unwrap(), ["backup"]);
    }

    #[test]
    fn cards_without_markers_or_fat32_have_no_backup() {
        let plain = card(&[("toolbox.sh", b"x")], &["Dumps"]);
        assert!(find_backups(plain, &markers()).unwrap().is_empty());
        let blank = MemoryDevice::new(64 * MIB, 512).unwrap();
        assert!(find_backups(blank, &markers()).unwrap().is_empty());
        check_backup_saved(MemoryDevice::new(64 * MIB, 512).unwrap(), &markers(), None).unwrap();
    }

    #[test]
    fn a_backup_on_a_card_without_a_partition_table_is_found() {
        let mut device = MemoryDevice::new(128 * MIB, 512).unwrap();
        let whole = Partition {
            first_lba: 0,
            sectors: (128 * MIB / 512) as u32,
            sector_size: 512,
        };
        let mut options = FormatOptions::new(VolumeLabel::new("TOOLBOX").unwrap(), 7);
        options.cluster_size = 512;
        format_fat32(&mut device, &whole, &options).unwrap();
        {
            let volume = open_volume(&mut device, &whole).unwrap();
            let root = volume.root_dir();
            root.create_dir("Dumps").unwrap();
            root.create_file("Dumps/eeprom.bin")
                .unwrap()
                .write_all(&[0xEE; 4096])
                .unwrap();
            drop(root);
            volume.unmount().unwrap();
        }
        assert_eq!(
            find_backups(&mut device, &markers()).unwrap(),
            ["Dumps/eeprom.bin"]
        );
        let err = check_backup_saved(&mut device, &markers(), None).unwrap_err();
        assert_eq!(err.code(), "backup_not_saved");
    }

    struct Unreadable;

    impl BlockDevice for Unreadable {
        fn sector_size(&self) -> u32 {
            512
        }
        fn len(&self) -> u64 {
            64 * MIB
        }
        fn read_at(&mut self, _: u64, _: &mut [u8]) -> io::Result<()> {
            Err(io::Error::other("the card was pulled"))
        }
        fn write_at(&mut self, _: u64, _: &[u8]) -> io::Result<()> {
            Err(io::Error::other("the card was pulled"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_card_that_cannot_be_read_is_not_formatted() {
        let err = check_backup_saved(Unreadable, &markers(), None).unwrap_err();
        assert_eq!(err.code(), "backup_unchecked");

        // The partition table promises FAT32, but the volume is damaged.
        let mut damaged = MemoryDevice::new(64 * MIB, 512).unwrap();
        write_partition_table(&mut damaged, [1, 2, 3, 4]).unwrap();
        let err = check_backup_saved(&mut damaged, &markers(), None).unwrap_err();
        assert_eq!(err.code(), "backup_unchecked");
        assert!(find_backups(&mut damaged, &markers()).is_err());
    }

    #[test]
    fn a_backup_behind_a_bad_fs_info_sector_is_still_checked() {
        let mut device = backup_card();
        let partition = read_partition(&mut device).unwrap();
        let (start, _) = fs_info_range(&mut device, &partition).unwrap().unwrap();
        device.write_at(start, &[0u8; 512]).unwrap();
        assert!(open_volume(&mut device, &partition).is_err());
        assert_eq!(
            find_backups(&mut device, &markers()).unwrap(),
            ["Dumps/eeprom.bin", "unitbackup"]
        );
        let err = check_backup_saved(&mut device, &markers(), None).unwrap_err();
        assert_eq!(err.code(), "backup_not_saved");

        // Nothing is written back to the card.
        let mut sector = [0xA5u8; 512];
        device.read_at(start, &mut sector).unwrap();
        assert_eq!(sector, [0u8; 512]);

        let mut plain = card(&[("toolbox.sh", b"x")], &["Dumps"]);
        let partition = read_partition(&mut plain).unwrap();
        let (start, _) = fs_info_range(&mut plain, &partition).unwrap().unwrap();
        plain.write_at(start, &[0u8; 512]).unwrap();
        check_backup_saved(&mut plain, &markers(), None).unwrap();
    }

    #[test]
    fn fat16_in_a_fat32_partition_holds_no_backup() {
        use crate::aligned::{Aligned, DeviceRange};
        use fatfs::{FatType, FormatVolumeOptions, StdIoWrapper};

        let mut device = MemoryDevice::new(64 * MIB, 512).unwrap();
        let partition = write_partition_table(&mut device, [1, 2, 3, 4]).unwrap();
        let range = DeviceRange::new(
            Aligned::new(&mut device),
            partition.offset(),
            partition.len(),
        )
        .unwrap();
        fatfs::format_volume(
            &mut StdIoWrapper::new(range),
            FormatVolumeOptions::new().fat_type(FatType::Fat16),
        )
        .unwrap();
        check_backup_saved(&mut device, &markers(), None).unwrap();
        assert!(find_backups(&mut device, &markers()).unwrap().is_empty());
    }

    #[test]
    fn nested_markers_are_copied_once() {
        let markers = vec!["UnitBackup".into(), "unitbackup/MU1234".into()];
        let found = find_backups(backup_card(), &markers).unwrap();
        assert_eq!(found, ["unitbackup"]);
    }

    #[test]
    fn invalid_markers_are_refused() {
        for marker in ["a/../b", "", "x:y"] {
            let err = find_backups(backup_card(), &[marker.into()]).unwrap_err();
            assert_eq!(err.code(), "invalid_backup_marker", "{marker}");
        }
    }

    #[test]
    fn format_is_refused_until_the_copy_is_verified() {
        let mut device = backup_card();
        let err = check_backup_saved(&mut device, &markers(), None).unwrap_err();
        match &err {
            MediaError::BackupNotSaved { found } => {
                assert_eq!(found, &["Dumps/eeprom.bin", "unitbackup"]);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(err.code(), "backup_not_saved");

        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("car1").join("20261205T000000Z");
        // A folder that is not a finished backup does not count.
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(
            check_backup_saved(&mut device, &markers(), Some(&folder))
                .unwrap_err()
                .code(),
            "backup_not_saved"
        );
        fs::remove_dir(&folder).unwrap();

        let manifest = save_backup(&mut device, &markers(), &folder).unwrap();
        assert!(folder.join(BACKUP_MANIFEST).is_file());
        assert_eq!(
            fs::read(folder.join("files/unitbackup/MU1234/flash.img")).unwrap(),
            vec![0x5A; 300_000]
        );
        assert!(folder.join("files/unitbackup/empty").is_dir());
        assert!(!folder.join("files/Dumps/other.bin").exists());
        assert!(!folder.join("files/toolbox.sh").exists());
        assert_eq!(manifest.total_file_bytes(), 300_000 + 6 + 4096);
        assert_eq!(verify_saved_backup(&folder).unwrap(), manifest);

        check_backup_saved(&mut device, &markers(), Some(&folder)).unwrap();
    }

    #[test]
    fn a_changed_copy_or_card_needs_a_new_backup() {
        let mut device = backup_card();
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("b");
        save_backup(&mut device, &markers(), &folder).unwrap();

        let copied = folder.join("files/unitbackup/MU1234/coding.txt");
        fs::write(&copied, b"CODING").unwrap();
        assert_eq!(
            verify_saved_backup(&folder).unwrap_err().code(),
            "backup_copy_mismatch"
        );
        assert_eq!(
            check_backup_saved(&mut device, &markers(), Some(&folder))
                .unwrap_err()
                .code(),
            "backup_copy_mismatch"
        );
        fs::write(&copied, b"coding").unwrap();
        fs::write(folder.join("files/unitbackup/extra.bin"), b"x").unwrap();
        assert!(verify_saved_backup(&folder).is_err());
        fs::remove_file(folder.join("files/unitbackup/extra.bin")).unwrap();
        check_backup_saved(&mut device, &markers(), Some(&folder)).unwrap();

        // The unit wrote a newer backup after the copy was made.
        let partition = read_partition(&mut device).unwrap();
        let volume = open_volume(&mut device, &partition).unwrap();
        volume
            .root_dir()
            .create_file("unitbackup/MU1234/later.img")
            .unwrap()
            .write_all(b"new")
            .unwrap();
        volume.unmount().unwrap();
        assert_eq!(
            check_backup_saved(&mut device, &markers(), Some(&folder))
                .unwrap_err()
                .code(),
            "backup_not_saved"
        );
    }

    #[test]
    fn save_refuses_an_existing_folder_and_skips_cards_without_backup() {
        let dir = tempfile::tempdir().unwrap();
        let err = save_backup(backup_card(), &markers(), dir.path()).unwrap_err();
        assert_eq!(err.code(), "io");
        let folder = dir.path().join("none");
        let plain = card(&[("toolbox.sh", b"x")], &[]);
        assert!(
            save_backup(plain, &markers(), &folder)
                .unwrap()
                .entries
                .is_empty()
        );
        assert!(!folder.exists());
    }

    #[test]
    fn backups_are_listed_per_car_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let t0 = UNIX_EPOCH + Duration::from_secs(1_796_428_800); // 2026-12-05 00:00:00 UTC
        let first = new_backup_folder(root, Some("golf-7"), t0).unwrap();
        assert!(first.ends_with("golf-7/20261205T000000Z"), "{first:?}");
        let second = new_backup_folder(root, None, t0 + Duration::from_secs(3_723)).unwrap();
        assert!(
            second.ends_with("unassigned/20261205T010203Z"),
            "{second:?}"
        );
        save_backup(backup_card(), &markers(), &first).unwrap();
        save_backup(backup_card(), &markers(), &second).unwrap();
        fs::create_dir_all(root.join("golf-7/20261206T000000Z")).unwrap();

        let list = list_backups(root).unwrap();
        let summary: Vec<(&str, &str, u64, usize)> = list
            .iter()
            .map(|b| (b.car.as_str(), b.taken.as_str(), b.size, b.files))
            .collect();
        assert_eq!(
            summary,
            [
                ("unassigned", "20261205T010203Z", 304_102, 3),
                ("golf-7", "20261205T000000Z", 304_102, 3),
            ]
        );
        assert!(list_backups(&root.join("missing")).unwrap().is_empty());
    }

    #[test]
    fn car_ids_cannot_leave_the_backup_root() {
        let now = SystemTime::now();
        for car in ["../x", "a/b", "", "unassigned", "a b"] {
            assert_eq!(
                new_backup_folder(Path::new("/r"), Some(car), now)
                    .unwrap_err()
                    .code(),
                "invalid_car_id",
                "{car}"
            );
        }
    }

    #[test]
    fn timestamps_are_utc_calendar_dates() {
        let at = |secs| timestamp(UNIX_EPOCH + Duration::from_secs(secs));
        assert_eq!(at(0), "19700101T000000Z");
        assert_eq!(at(951_782_400), "20000229T000000Z");
        assert_eq!(at(4_102_444_799), "20991231T235959Z");
    }

    #[test]
    fn a_mounted_volume_needs_its_backup_saved() {
        let card = tempfile::tempdir().unwrap();
        let root = card.path();
        fs::create_dir_all(root.join("Backup/MU1234/FAZIT")).unwrap();
        fs::write(root.join("Backup/MU1234/FAZIT/ifs.bin"), b"unit data").unwrap();
        fs::write(root.join("other.txt"), b"not a backup").unwrap();
        let markers = vec!["backup".to_owned(), "dump".to_owned()];

        assert_eq!(find_backups_mounted(root, &markers).unwrap(), ["Backup"]);
        assert!(check_backup_saved_mounted(root, &[], None).is_ok());
        assert!(matches!(
            check_backup_saved_mounted(root, &markers, None),
            Err(MediaError::BackupNotSaved { found }) if found == ["Backup"]
        ));

        let saved = tempfile::tempdir().unwrap();
        let files = saved.path().join(BACKUP_FILES);
        fs::create_dir_all(files.join("Backup/MU1234/FAZIT")).unwrap();
        fs::write(files.join("Backup/MU1234/FAZIT/ifs.bin"), b"unit data").unwrap();
        let manifest = hash_mounted(root, &["Backup".to_owned()]).unwrap();
        fs::write(
            saved.path().join(BACKUP_MANIFEST),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        check_backup_saved_mounted(root, &markers, Some(saved.path())).unwrap();

        fs::write(root.join("Backup/MU1234/FAZIT/ifs.bin"), b"changed").unwrap();
        assert!(matches!(
            check_backup_saved_mounted(root, &markers, Some(saved.path())),
            Err(MediaError::BackupNotSaved { .. })
        ));
    }

    #[test]
    fn an_unmounted_card_that_is_not_fat32_is_refused() {
        let mut device = MemoryDevice::new(64 << 20, 512).unwrap();
        let markers = ["Backup".to_owned()];
        check_backup_saved_unmounted(&mut device, &markers, None).unwrap();
        let mut sector0 = [0u8; 512];
        sector0[510..].copy_from_slice(&[0x55, 0xAA]);
        for (kind, refused) in [(0x07, true), (0xEE, true), (0x83, true), (0x06, false)] {
            sector0[446 + 4] = kind;
            device.write_at(0, &sector0).unwrap();
            let found = check_backup_saved_unmounted(&mut device, &markers, None);
            assert_eq!(
                matches!(found, Err(MediaError::BackupUnchecked(_))),
                refused,
                "{kind:#x}: {found:?}"
            );
        }
        sector0[446 + 4] = 0;
        sector0[3..11].copy_from_slice(b"EXFAT   ");
        device.write_at(0, &sector0).unwrap();
        assert!(check_backup_saved_unmounted(&mut device, &markers, None).is_err());
    }
}
