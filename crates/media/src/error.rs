use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("device of {size} bytes is too small (minimum {min} bytes)")]
    DeviceTooSmall { size: u64, min: u64 },
    #[error("device of {size} bytes is larger than an MBR partition table can address")]
    DeviceTooLarge { size: u64 },
    #[error("unsupported sector size {0} bytes")]
    SectorSize(u32),
    #[error("unsupported cluster size {0} bytes")]
    ClusterSize(u32),
    #[error("invalid volume label {label:?}: {reason}")]
    Label { label: String, reason: LabelError },
    #[error(
        "partition of {size} bytes is too small for FAT32 with {cluster_size}-byte clusters (minimum {min} bytes)"
    )]
    VolumeTooSmall {
        size: u64,
        cluster_size: u32,
        min: u64,
    },
    #[error(
        "partition of {size} bytes needs more clusters than FAT32 allows with {cluster_size}-byte clusters"
    )]
    VolumeTooLarge { size: u64, cluster_size: u32 },
    #[error("no FAT32 partition found")]
    NoPartition,
    #[error("the volume is not FAT32")]
    NotFat32,
    #[error("{path}: {size} bytes is over the FAT32 limit of 4 GiB minus one byte")]
    FileTooLarge { path: String, size: u64 },
    #[error("{path:?}: {reason}")]
    InvalidName { path: PathBuf, reason: NameError },
    #[error("{path} and {other} differ only in letter case, which FAT treats as the same name")]
    NameCollision { path: String, other: String },
    #[error("{path:?} is neither a regular file nor a directory")]
    UnsupportedFileType { path: PathBuf },
    #[error("{path} changed while it was being written")]
    SourceChanged { path: String },
    #[error(
        "the volume is {actual_label:?} with {actual_size} bytes, not the confirmed {expected_label:?} with {expected_size} bytes"
    )]
    VolumeMismatch {
        expected_label: String,
        expected_size: u64,
        actual_label: String,
        actual_size: u64,
    },
    #[error("{path:?} cannot be removed: {reason}")]
    InvalidRemovePath { path: String, reason: NameError },
    #[error(
        "the job writes {path} but the volume already has {existing}, which the job does not remove"
    )]
    Occupied { path: String, existing: String },
    #[error("the drive holds a unit backup that is not saved on this computer: {}", found.join(", "))]
    BackupNotSaved { found: Vec<String> },
    #[error("the saved backup does not match what was read from the drive")]
    BackupCopyMismatch,
    #[error("the drive could not be checked for a unit backup: {0}")]
    BackupUnchecked(String),
    #[error("backup marker {marker:?}: {reason}")]
    InvalidMarker { marker: String, reason: NameError },
    #[error("{0:?} is not a valid car id")]
    InvalidCarId(String),
    /// `offset` is the first sampled byte that did not keep its data, so it
    /// is also how much of the drive was shown to work.
    #[error(
        "the drive does not hold what was written at byte {offset}; it is probably smaller than the {size} bytes it reports"
    )]
    FakeCapacity { offset: u64, size: u64 },
    #[error(
        "the volume has room for {available} bytes after the removals, the job needs {needed} bytes"
    )]
    VolumeFull { needed: u64, available: u64 },
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LabelError {
    #[error("empty")]
    Empty,
    #[error("longer than 11 characters")]
    TooLong,
    #[error("only uppercase ASCII letters, digits, spaces and _-!#$%&'()@^`{{}}~ are allowed")]
    InvalidCharacter,
    #[error("starts or ends with a space")]
    EdgeSpace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error("not valid Unicode")]
    NotUnicode,
    #[error("empty, \".\" or \"..\"")]
    Reserved,
    #[error("longer than 255 UTF-16 units")]
    TooLong,
    #[error("contains a character FAT does not allow")]
    InvalidCharacter,
    #[error("ends with a space or a dot, which Windows strips")]
    TrailingSpaceOrDot,
}

impl MediaError {
    /// Stable identifier for the UI, which translates `error.<code>`.
    pub fn code(&self) -> &'static str {
        match self {
            MediaError::DeviceTooSmall { .. } => "device_too_small",
            MediaError::DeviceTooLarge { .. } => "device_too_large",
            MediaError::SectorSize(_) => "sector_size",
            MediaError::ClusterSize(_) => "cluster_size",
            MediaError::Label { .. } => "invalid_label",
            MediaError::VolumeTooSmall { .. } => "volume_too_small",
            MediaError::VolumeTooLarge { .. } => "volume_too_large",
            MediaError::NoPartition => "no_fat32_partition",
            MediaError::NotFat32 => "not_fat32",
            MediaError::FileTooLarge { .. } => "file_too_large",
            MediaError::InvalidName { .. } => "invalid_name",
            MediaError::NameCollision { .. } => "name_collision",
            MediaError::UnsupportedFileType { .. } => "unsupported_file_type",
            MediaError::SourceChanged { .. } => "staging_changed",
            MediaError::VolumeMismatch { .. } => "volume_mismatch",
            MediaError::InvalidRemovePath { .. } => "invalid_remove_path",
            MediaError::Occupied { .. } => "volume_occupied",
            MediaError::BackupNotSaved { .. } => "backup_not_saved",
            MediaError::BackupCopyMismatch => "backup_copy_mismatch",
            MediaError::BackupUnchecked(_) => "backup_unchecked",
            MediaError::InvalidMarker { .. } => "invalid_backup_marker",
            MediaError::InvalidCarId(_) => "invalid_car_id",
            MediaError::FakeCapacity { .. } => "fake_capacity",
            MediaError::VolumeFull { .. } => "volume_full",
            MediaError::Io(_) => "io",
        }
    }
}

impl From<fatfs::Error<io::Error>> for MediaError {
    fn from(error: fatfs::Error<io::Error>) -> Self {
        MediaError::Io(error.into())
    }
}
