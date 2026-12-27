//! Block devices, partitioning and the FAT32 writer. Tests run against image
//! files and in-memory devices only, never real drives.

mod aligned;
mod backup;
mod block;
mod cache;
mod capacity;
mod clean;
mod drives;
mod error;
mod fat;
mod manifest;
mod mbr;
mod mounted;
mod raw;
mod verify;
mod writer;

pub use aligned::{Aligned, DeviceRange};
pub use backup::{
    BACKUP_FILES, BACKUP_MANIFEST, SavedBackup, check_backup_saved, check_backup_saved_mounted,
    check_backup_saved_unmounted, find_backups, find_backups_mounted, list_backups,
    new_backup_folder, save_backup, verify_saved_backup,
};
pub use block::{BlockDevice, ImageFile, MemoryDevice};
pub use cache::WriteBack;
pub use capacity::{CAPACITY_BLOCK_SIZE, CAPACITY_BLOCKS, CapacityReport, check_capacity};
pub use clean::{CleanReport, CleanStage, VolumeIdentity, clean_volume, read_identity};
pub use drives::{
    Bus, DriveInfo, DriveWatcher, DrivesResult, POLL_INTERVAL, is_target, list_drives, list_targets,
};
pub use error::{LabelError, MediaError, NameError};
pub use fat::{
    DEFAULT_CLUSTER_SIZE, FormatOptions, Volume, VolumeLabel, check_fits, check_format,
    fitting_cluster_size, format_fat32, min_fat32_size, open_volume,
};
pub use manifest::{EntryKind, Manifest, ManifestEntry};
pub use mbr::{
    ALIGNMENT, PARTITION_TYPE_FAT32_LBA, Partition, plan_partition, read_partition,
    write_partition_table,
};
pub use mounted::{copy_tree, sweep_junk, verify_tree};
pub use raw::RawDevice;
#[cfg(windows)]
pub use raw::flush_and_dismount;
pub use verify::{Mismatch, MismatchKind, Unexpected, VerifyReport, verify_volume};
pub use writer::{
    MAX_FILE_SIZE, TreePlan, TreeTarget, check_name, hash_tree, plan_tree, plan_tree_for,
    write_tree,
};
