use fatfs::{FatType, FileSystem, FormatVolumeOptions, FsOptions, StdIoWrapper};

use crate::aligned::{Aligned, DeviceRange};
use crate::backup::fs_info_range;
use crate::block::BlockDevice;
use crate::cache::WriteBack;
use crate::clean::needed_clusters;
use crate::error::{LabelError, MediaError};
use crate::mbr::Partition;
use crate::writer::TreePlan;

pub const DEFAULT_CLUSTER_SIZE: u32 = 32 * 1024;

// 32 reserved sectors as Microsoft's own format uses. The size checks below
// repeat fatfs's layout arithmetic so a refusal happens before any write.
const RESERVED_SECTORS: u64 = 32;
const FATS: u64 = 2;
const FAT32_MIN_CLUSTERS: u64 = 65_525;
const FAT32_MAX_CLUSTERS: u64 = 0x0FFF_FFF4;

type Io<D> = StdIoWrapper<DeviceRange<WriteBack<D>>>;
pub type VolumeDir<'a, D> =
    fatfs::Dir<'a, Io<D>, fatfs::DefaultTimeProvider, fatfs::LossyOemCpConverter>;
pub type VolumeEntry<'a, D> =
    fatfs::DirEntry<'a, Io<D>, fatfs::DefaultTimeProvider, fatfs::LossyOemCpConverter>;

/// A mounted FAT32 volume behind a write-back sector cache. Call `unmount`
/// when done: it marks the volume clean and writes the cache out, and reports
/// errors that a plain drop can only ignore.
pub struct Volume<D: BlockDevice> {
    fs: FileSystem<Io<D>>,
    cache: WriteBack<D>,
}

impl<D: BlockDevice> std::ops::Deref for Volume<D> {
    type Target = FileSystem<Io<D>>;

    fn deref(&self) -> &Self::Target {
        &self.fs
    }
}

impl<D: BlockDevice> Volume<D> {
    pub fn unmount(self) -> Result<(), fatfs::Error<std::io::Error>> {
        let Self { fs, mut cache } = self;
        fs.unmount()?;
        // fatfs writes the clean flag in unmount without flushing its storage.
        cache.flush().map_err(fatfs::Error::Io)
    }
}

/// An 11-byte FAT volume label, as stored in the boot sector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeLabel([u8; 11]);

impl VolumeLabel {
    pub fn new(label: &str) -> Result<Self, MediaError> {
        let fail = |reason| MediaError::Label {
            label: label.to_owned(),
            reason,
        };
        if label.is_empty() {
            return Err(fail(LabelError::Empty));
        }
        if label.len() > 11 {
            return Err(fail(LabelError::TooLong));
        }
        let allowed = |b: u8| {
            b.is_ascii_uppercase() || b.is_ascii_digit() || b" _-!#$%&'()@^`{}~".contains(&b)
        };
        if !label.bytes().all(allowed) {
            return Err(fail(LabelError::InvalidCharacter));
        }
        if label.starts_with(' ') || label.ends_with(' ') {
            return Err(fail(LabelError::EdgeSpace));
        }
        let mut bytes = [b' '; 11];
        bytes[..label.len()].copy_from_slice(label.as_bytes());
        Ok(Self(bytes))
    }

    pub fn as_str(&self) -> &str {
        // Only ASCII gets past `new`.
        std::str::from_utf8(&self.0).unwrap_or_default().trim_end()
    }
}

#[derive(Debug, Clone)]
pub struct FormatOptions {
    pub label: VolumeLabel,
    /// Bytes per cluster: a power of two from the sector size up to 32 KiB.
    pub cluster_size: u32,
    pub volume_id: u32,
}

impl FormatOptions {
    pub fn new(label: VolumeLabel, volume_id: u32) -> Self {
        Self {
            label,
            cluster_size: DEFAULT_CLUSTER_SIZE,
            volume_id,
        }
    }
}

fn check_geometry(sector_size: u32, cluster_size: u32) -> Result<(), MediaError> {
    if !(sector_size.is_power_of_two() && (512..=4096).contains(&sector_size)) {
        return Err(MediaError::SectorSize(sector_size));
    }
    if !cluster_size.is_power_of_two() || cluster_size < sector_size || cluster_size > 32 * 1024 {
        return Err(MediaError::ClusterSize(cluster_size));
    }
    Ok(())
}

fn fat32_clusters(total_sectors: u64, sector_size: u32, cluster_size: u32) -> u64 {
    let per_cluster = u64::from(cluster_size / sector_size);
    if total_sectors <= RESERVED_SECTORS + 8 {
        return 0;
    }
    let t0 = total_sectors - RESERVED_SECTORS;
    let t1 = t0 + 2 * per_cluster;
    let t2 = u64::from(cluster_size) * 8 / 32 + FATS;
    let sectors_per_fat = t1.div_ceil(t2);
    t0.saturating_sub(FATS * sectors_per_fat) / per_cluster
}

/// The smallest volume, in bytes, that holds a FAT32 filesystem with this
/// cluster size.
pub fn min_fat32_size(sector_size: u32, cluster_size: u32) -> Result<u64, MediaError> {
    check_geometry(sector_size, cluster_size)?;
    let (mut low, mut high) = (0u64, u64::from(u32::MAX));
    while low < high {
        let mid = low + (high - low) / 2;
        if fat32_clusters(mid, sector_size, cluster_size) >= FAT32_MIN_CLUSTERS {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    Ok(low * u64::from(sector_size))
}

fn check_volume(len: u64, sector_size: u32, cluster_size: u32) -> Result<u32, MediaError> {
    let min = min_fat32_size(sector_size, cluster_size)?;
    if len < min {
        return Err(MediaError::VolumeTooSmall {
            size: len,
            cluster_size,
            min,
        });
    }
    let total_sectors = len / u64::from(sector_size);
    let too_large = MediaError::VolumeTooLarge {
        size: len,
        cluster_size,
    };
    let Ok(sectors) = u32::try_from(total_sectors) else {
        return Err(too_large);
    };
    if fat32_clusters(total_sectors, sector_size, cluster_size) > FAT32_MAX_CLUSTERS {
        return Err(too_large);
    }
    Ok(sectors)
}

/// Checks that `format_fat32` would accept these options on this partition,
/// so a job can refuse before it wipes the partition table.
pub fn check_format(partition: &Partition, options: &FormatOptions) -> Result<(), MediaError> {
    check_volume(partition.len(), partition.sector_size, options.cluster_size).map(|_| ())
}

/// The largest cluster this volume can have and still be FAT32, up to the
/// usual 32 KiB. Cards of 2 GB and less need smaller ones.
pub fn fitting_cluster_size(size: u64, sector_size: u32) -> u32 {
    [DEFAULT_CLUSTER_SIZE, 16 * 1024, 8 * 1024]
        .into_iter()
        .find(|c| min_fat32_size(sector_size, *c).is_ok_and(|min| size >= min))
        .unwrap_or(4096)
}

/// Refuses a tree that would not fit on the freshly formatted partition, so
/// a card is not wiped only to run out of room halfway through.
pub fn check_fits(
    partition: &Partition,
    options: &FormatOptions,
    plan: &TreePlan,
) -> Result<(), MediaError> {
    let cluster = u64::from(options.cluster_size);
    let sectors = partition.len() / u64::from(partition.sector_size);
    let free = fat32_clusters(sectors, partition.sector_size, options.cluster_size);
    let needed = needed_clusters(plan, cluster, |_| false);
    if needed > free {
        return Err(MediaError::VolumeFull {
            needed: needed * cluster,
            available: free * cluster,
        });
    }
    Ok(())
}

/// Formats the partition as FAT32. Nothing is written if the options or the
/// partition size are invalid.
pub fn format_fat32<D: BlockDevice>(
    device: D,
    partition: &Partition,
    options: &FormatOptions,
) -> Result<(), MediaError> {
    let sector_size = device.sector_size();
    let total_sectors = check_volume(partition.len(), sector_size, options.cluster_size)?;
    let range = DeviceRange::new(Aligned::new(device), partition.offset(), partition.len())?;
    let mut storage = StdIoWrapper::new(range);
    let fat_options = FormatVolumeOptions::new()
        .fat_type(FatType::Fat32)
        .bytes_per_sector(sector_size as u16)
        .bytes_per_cluster(options.cluster_size)
        .total_sectors(total_sectors)
        .volume_id(options.volume_id)
        .volume_label(options.label.0)
        .reserved_sectors(RESERVED_SECTORS as u16)
        .hidden_sectors(partition.first_lba);
    fatfs::format_volume(&mut storage, fat_options)?;
    std::io::Write::flush(&mut storage.into_inner())?;
    Ok(())
}

/// Mounts an existing FAT32 volume. Call `unmount` on the result when done so
/// the volume is marked clean.
pub fn open_volume<D: BlockDevice>(
    device: D,
    partition: &Partition,
) -> Result<Volume<D>, MediaError> {
    mount(WriteBack::new(device), partition)
}

/// Hides the free-space count stored on the card, so it is counted from the
/// allocation table. The stored one is only a hint, and a card pulled out
/// without ejecting often has a wrong one.
pub(crate) struct Recounted<D> {
    device: D,
    count: Option<(u64, u64)>,
}

impl<D: BlockDevice> BlockDevice for Recounted<D> {
    fn sector_size(&self) -> u32 {
        self.device.sector_size()
    }
    fn len(&self) -> u64 {
        self.device.len()
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        self.device.read_at(offset, buf)?;
        if let Some((start, end)) = self.count {
            for at in start.max(offset)..end.min(offset + buf.len() as u64) {
                buf[(at - offset) as usize] = 0xFF;
            }
        }
        Ok(())
    }
    fn write_at(&mut self, offset: u64, data: &[u8]) -> std::io::Result<()> {
        self.device.write_at(offset, data)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.device.flush()
    }
}

pub(crate) fn open_volume_recounted<D: BlockDevice>(
    mut device: D,
    partition: &Partition,
) -> Result<Volume<Recounted<D>>, MediaError> {
    let count = fs_info_range(&mut device, partition)?.map(|(start, _)| (start + 488, start + 492));
    mount(WriteBack::new(Recounted { device, count }), partition)
}

/// Like `open_volume`, but writes are not held back, for devices that refuse
/// them.
pub(crate) fn open_volume_for_reading<D: BlockDevice>(
    device: D,
    partition: &Partition,
) -> Result<Volume<D>, MediaError> {
    mount(WriteBack::reads_only(device), partition)
}

fn mount<D: BlockDevice>(
    cache: WriteBack<D>,
    partition: &Partition,
) -> Result<Volume<D>, MediaError> {
    let range = DeviceRange::new(
        Aligned::new(cache.clone()),
        partition.offset(),
        partition.len(),
    )?;
    let fs = FileSystem::new(range, FsOptions::new().update_accessed_date(false))?;
    if fs.fat_type() != FatType::Fat32 {
        return Err(MediaError::NotFat32);
    }
    Ok(Volume { fs, cache })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::block::{ImageFile, MemoryDevice};
    use crate::mbr::write_partition_table;
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::path::Path;

    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;

    fn options(cluster_size: u32) -> FormatOptions {
        FormatOptions {
            label: VolumeLabel::new("VFLASH_FW").unwrap(),
            cluster_size,
            volume_id: 0x1234_ABCD,
        }
    }

    /// Copies the partition out of a whole-disk image so `fsck_msdos` can
    /// check it; zero blocks are skipped to keep the copy sparse.
    pub(crate) fn extract_partition(image: &Path, partition: &Partition, out: &Path) {
        let mut src = std::fs::File::open(image).unwrap();
        let mut dst = std::fs::File::create(out).unwrap();
        src.seek(SeekFrom::Start(partition.offset())).unwrap();
        let mut left = partition.len();
        let mut buf = vec![0u8; MIB as usize];
        let mut pos = 0u64;
        while left > 0 {
            let n = left.min(MIB) as usize;
            src.read_exact(&mut buf[..n]).unwrap();
            if buf[..n].iter().any(|&b| b != 0) {
                dst.seek(SeekFrom::Start(pos)).unwrap();
                dst.write_all(&buf[..n]).unwrap();
            }
            pos += n as u64;
            left -= n as u64;
        }
        dst.set_len(partition.len()).unwrap();
    }

    /// Runs the platform's FAT checkers that are installed. Returns how many ran.
    pub(crate) fn fsck(volume: &Path) -> usize {
        let checkers: &[(&str, &[&str])] = &[("/sbin/fsck_msdos", &["-n"]), ("fsck.vfat", &["-n"])];
        let mut ran = 0;
        for (program, args) in checkers {
            let Ok(output) = std::process::Command::new(program)
                .args(*args)
                .arg(volume)
                .output()
            else {
                continue;
            };
            ran += 1;
            assert!(
                output.status.success(),
                "{program} failed:\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        ran
    }

    fn format_image(dir: &Path, size: u64, cluster_size: u32) -> (std::path::PathBuf, Partition) {
        let path = dir.join("disk.img");
        let mut image = ImageFile::create(&path, size, 512).unwrap();
        let partition = write_partition_table(&mut image, [1, 2, 3, 4]).unwrap();
        format_fat32(&mut image, &partition, &options(cluster_size)).unwrap();
        (path, partition)
    }

    #[test]
    fn formatted_volume_mounts_with_our_parameters() {
        let mut device = MemoryDevice::new(4 * GIB, 512).unwrap();
        let partition = write_partition_table(&mut device, [1, 2, 3, 4]).unwrap();
        format_fat32(&mut device, &partition, &options(32 * 1024)).unwrap();

        let mut boot = [0u8; 512];
        device.read_at(partition.offset(), &mut boot).unwrap();
        assert_eq!(&boot[0x1C..0x20], &2048u32.to_le_bytes());
        assert_eq!(&boot[0x52..0x5A], b"FAT32   ");
        assert_eq!(&boot[510..], &[0x55, 0xAA]);
        let mut backup = [0u8; 512];
        device
            .read_at(partition.offset() + 6 * 512, &mut backup)
            .unwrap();
        assert_eq!(boot, backup);

        let fs = open_volume(&mut device, &partition).unwrap();
        assert_eq!(fs.fat_type(), FatType::Fat32);
        assert_eq!(fs.cluster_size(), 32 * 1024);
        assert_eq!(fs.volume_id(), 0x1234_ABCD);
        assert_eq!(fs.volume_label(), "VFLASH_FW");
        assert_eq!(
            fs.read_volume_label_from_root_dir().unwrap().as_deref(),
            Some("VFLASH_FW")
        );
        assert_eq!(fs.root_dir().iter().count(), 0);
        fs.unmount().unwrap();
    }

    #[test]
    fn over_32_gb_and_4_kib_clusters_work() {
        for (size, cluster) in [(300 * GIB, 32 * 1024), (64 * GIB, 32 * 1024), (GIB, 4096)] {
            let mut device = MemoryDevice::new(size, 512).unwrap();
            let partition = write_partition_table(&mut device, [1, 2, 3, 4]).unwrap();
            format_fat32(&mut device, &partition, &options(cluster)).unwrap();
            let fs = open_volume(&mut device, &partition).unwrap();
            assert_eq!(fs.cluster_size(), cluster);
            fs.unmount().unwrap();
        }
    }

    #[test]
    fn below_the_fat32_minimum_is_refused_before_writing() {
        for cluster in [4096, 32 * 1024] {
            let min = min_fat32_size(512, cluster).unwrap();
            let at_min = Partition {
                first_lba: 2048,
                sectors: (min / 512) as u32,
                sector_size: 512,
            };
            let mut device = MemoryDevice::new(at_min.offset() + min + MIB, 512).unwrap();
            format_fat32(&mut device, &at_min, &options(cluster)).unwrap();
            let fs = open_volume(&mut device, &at_min).unwrap();
            assert_eq!(fs.fat_type(), FatType::Fat32);
            drop(fs);

            let below = Partition {
                sectors: at_min.sectors - 1,
                ..at_min
            };
            let mut fresh = MemoryDevice::new(at_min.offset() + min + MIB, 512).unwrap();
            let err = format_fat32(&mut fresh, &below, &options(cluster)).unwrap_err();
            assert!(
                matches!(err, MediaError::VolumeTooSmall { min: m, .. } if m == min),
                "{err}"
            );
            assert_eq!(fresh.stored_bytes(), 0);
        }
        // 65525 clusters of 32 KiB plus the FATs: just over 2 GiB.
        let min = min_fat32_size(512, 32 * 1024).unwrap();
        assert!(min > 2 * GIB && min < 2 * GIB + 2 * MIB, "{min}");
    }

    #[test]
    fn bad_cluster_sizes_are_refused() {
        let mut device = MemoryDevice::new(4 * GIB, 512).unwrap();
        let partition = write_partition_table(&mut device, [1, 2, 3, 4]).unwrap();
        for cluster in [256, 3000, 64 * 1024] {
            assert!(matches!(
                format_fat32(&mut device, &partition, &options(cluster)),
                Err(MediaError::ClusterSize(c)) if c == cluster
            ));
        }
        let mut big_sectors = MemoryDevice::new(4 * GIB, 4096).unwrap();
        let partition = write_partition_table(&mut big_sectors, [1, 2, 3, 4]).unwrap();
        assert!(matches!(
            format_fat32(&mut big_sectors, &partition, &options(2048)),
            Err(MediaError::ClusterSize(2048))
        ));
    }

    #[test]
    fn labels_are_validated() {
        for good in ["VFLASH_FW", "A", "MAP 2024", "TOOLBOX-1", "ABCDEFGHIJK"] {
            assert_eq!(VolumeLabel::new(good).unwrap().as_str(), good);
        }
        let cases = [
            ("", LabelError::Empty),
            ("ABCDEFGHIJKL", LabelError::TooLong),
            ("vflash", LabelError::InvalidCharacter),
            ("FW.1", LabelError::InvalidCharacter),
            ("A/B", LabelError::InvalidCharacter),
            ("КАРТА", LabelError::InvalidCharacter),
            ("ÄB", LabelError::InvalidCharacter),
            (" FW", LabelError::EdgeSpace),
            ("FW ", LabelError::EdgeSpace),
        ];
        for (label, expected) in cases {
            match VolumeLabel::new(label) {
                Err(MediaError::Label { reason, .. }) => assert_eq!(reason, expected, "{label}"),
                other => panic!("{label:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn not_fat32_is_refused_on_open() {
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
        assert!(matches!(
            open_volume(&mut device, &partition),
            Err(MediaError::NotFat32)
        ));
    }

    #[test]
    fn images_pass_the_system_fat_checker() {
        let dir = tempfile::tempdir().unwrap();
        let cases: &[(u64, u32)] = if cfg!(unix) {
            &[(512 * MIB, 4096), (4 * GIB, 32 * 1024)]
        } else {
            &[(512 * MIB, 4096)]
        };
        for &(size, cluster) in cases {
            let (image, partition) = format_image(dir.path(), size, cluster);
            let volume = dir.path().join("volume.img");
            extract_partition(&image, &partition, &volume);
            let ran = fsck(&volume);
            if cfg!(target_os = "macos") {
                assert!(ran > 0, "fsck_msdos not found");
            }
            std::fs::remove_file(&image).unwrap();
            std::fs::remove_file(&volume).unwrap();
        }
    }

    #[test]
    fn small_cards_get_smaller_clusters() {
        assert_eq!(fitting_cluster_size(31_037_849_600, 512), 32 * 1024);
        assert_eq!(fitting_cluster_size(1_977_614_336, 512), 16 * 1024);
        assert_eq!(fitting_cluster_size(1_000_341_504, 512), 8 * 1024);
        assert_eq!(fitting_cluster_size(300 * MIB, 512), 4096);
    }

    #[test]
    fn a_tree_that_does_not_fit_is_noticed_before_formatting() {
        let dir = tempfile::tempdir().unwrap();
        let file = std::fs::File::create(dir.path().join("big.bin")).unwrap();
        let partition = Partition {
            first_lba: 2048,
            sectors: (300 * MIB / 512) as u32,
            sector_size: 512,
        };
        file.set_len(200 * MIB).unwrap();
        let plan = crate::writer::plan_tree(dir.path()).unwrap();
        check_fits(&partition, &options(4096), &plan).unwrap();
        file.set_len(300 * MIB).unwrap();
        let plan = crate::writer::plan_tree(dir.path()).unwrap();
        assert!(matches!(
            check_fits(&partition, &options(4096), &plan),
            Err(MediaError::VolumeFull { .. })
        ));
    }
}
