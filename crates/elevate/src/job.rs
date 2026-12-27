use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use vagflash_media::{
    BlockDevice, CapacityReport, DriveInfo, FormatOptions, Manifest, MediaError, VerifyReport,
    VolumeIdentity, VolumeLabel, check_backup_saved, check_backup_saved_mounted, check_capacity,
    check_fits, check_format, clean_volume, format_fat32, hash_tree, is_target, open_volume,
    plan_partition, plan_tree, read_identity, save_backup, verify_volume, write_partition_table,
    write_tree,
};

/// Everything the writer needs, sent from the app to the privileged side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub target: Target,
    pub operation: Operation,
    /// The tree to put on the drive. Unused by [`Operation::SaveBackup`].
    pub staging: PathBuf,
    /// What the staging tree held when the user confirmed the job. Unused by
    /// [`Operation::SaveBackup`].
    pub manifest: Manifest,
}

/// The drive as the user confirmed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub id: String,
    pub os_path: String,
    pub size: u64,
    pub model: String,
    /// A card reader reports the same model and size for two cards of one
    /// kind; the volume name is what tells them apart.
    #[serde(default)]
    pub label: Option<String>,
}

impl Target {
    pub fn of(drive: &DriveInfo) -> Self {
        Self {
            id: drive.id.clone(),
            os_path: drive.os_path.clone(),
            size: drive.size,
            model: drive.model.clone(),
            label: drive.label.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Operation {
    /// New MBR, one FAT32 partition, then the files.
    Format {
        label: String,
        cluster_size: u32,
        volume_id: u32,
        /// `backup_markers` of every toolbox in the catalog. A drive holding
        /// any of them is formatted only if `saved_backup` matches it.
        #[serde(default)]
        backup_markers: Vec<String>,
        /// A folder made by [`Operation::SaveBackup`] from this drive.
        #[serde(default)]
        saved_backup: Option<PathBuf>,
        /// Sample the whole drive for fake capacity before formatting. It
        /// overwrites data, which is why only a format job may ask for it.
        #[serde(default)]
        capacity_check: bool,
    },
    /// Keep the filesystem, delete `remove`, then the files.
    Clean {
        label: String,
        volume_size: u64,
        remove: Vec<String>,
    },
    /// Read only: copy the unit backup found under `markers` into
    /// `destination`, which must not exist yet.
    SaveBackup {
        markers: Vec<String>,
        destination: PathBuf,
    },
    /// Read only: the label and size of the FAT32 volume, for the user to
    /// confirm before a [`Operation::Clean`] job.
    ReadIdentity,
    /// One exFAT partition made by the OS formatter, then the files through
    /// the mounted volume. Runs through [`crate::run_exfat`].
    FormatExfat {
        label: String,
        #[serde(default)]
        backup_markers: Vec<String>,
        #[serde(default)]
        saved_backup: Option<PathBuf>,
    },
}

impl Operation {
    /// Whether the job changes the drive. Read-only jobs come right before a
    /// write, so the drive must stay attached: a card ejected from a built-in
    /// reader comes back only when it is pulled out and inserted again.
    pub fn writes(&self) -> bool {
        !matches!(self, Self::SaveBackup { .. } | Self::ReadIdentity)
    }
}

/// [`VolumeIdentity`] as it crosses the process boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub label: String,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Prepare,
    Capacity,
    Format,
    Write,
    Verify,
    Eject,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobReport {
    /// Paths clean mode deleted.
    pub removed: Vec<String>,
    pub verify: VerifyReport,
    /// What [`Operation::SaveBackup`] copied.
    #[serde(default)]
    pub backup: Option<Manifest>,
    /// The drive was ejected after the job. Only macOS ejects.
    #[serde(default)]
    pub ejected: bool,
    /// What [`Operation::ReadIdentity`] found.
    #[serde(default)]
    pub identity: Option<Identity>,
    /// What the capacity check measured, when the job ran one and it passed.
    #[serde(default)]
    pub capacity: Option<CapacityReport>,
}

#[derive(Debug, thiserror::Error)]
pub enum JobError {
    #[error("the drive is no longer connected")]
    DriveNotFound,
    #[error("the drive is not a removable USB or SD drive, or holds the system")]
    NotATarget,
    #[error("the drive's {field} changed since it was confirmed")]
    DriveChanged { field: &'static str },
    #[error("the staged files differ from the job manifest")]
    StagingChanged,
    #[error("authorization was refused or cancelled")]
    AuthorizationDenied,
    #[error("{0}")]
    Unmount(String),
    /// The OS formatter or a mount command failed.
    #[error("{0}")]
    OsFormat(String),
    #[error(transparent)]
    Media(#[from] MediaError),
    /// A failure reported by the writer process.
    #[error("{code}: {detail}")]
    Helper {
        code: String,
        detail: String,
        params: BTreeMap<String, String>,
    },
    #[error("writer protocol: {0}")]
    Protocol(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl JobError {
    /// Stable identifier for the UI, which translates `error.<code>`.
    pub fn code(&self) -> String {
        match self {
            JobError::DriveNotFound => "drive_not_found".into(),
            JobError::NotATarget => "drive_not_target".into(),
            JobError::DriveChanged { .. } => "drive_changed".into(),
            JobError::StagingChanged => "staging_changed".into(),
            JobError::AuthorizationDenied => "authorization_denied".into(),
            JobError::Unmount(_) => "unmount_failed".into(),
            JobError::OsFormat(_) => "os_format_failed".into(),
            JobError::Media(e) => e.code().into(),
            JobError::Helper { code, .. } => code.clone(),
            JobError::Protocol(_) => "writer_protocol".into(),
            JobError::Io(_) => "io".into(),
        }
    }

    /// Values the UI message for [`Self::code`] needs, kept across the
    /// writer process boundary.
    pub fn params(&self) -> BTreeMap<String, String> {
        match self {
            JobError::Media(MediaError::FakeCapacity { offset, size }) => BTreeMap::from([
                ("verified_bytes".to_owned(), offset.to_string()),
                ("size_bytes".to_owned(), size.to_string()),
            ]),
            JobError::Helper { params, .. } => params.clone(),
            _ => BTreeMap::new(),
        }
    }
}

/// Finds the job's drive in a fresh device list and checks it is still the
/// one the user confirmed and still allowed as a target.
pub fn validate<'a>(job: &Job, drives: &'a [DriveInfo]) -> Result<&'a DriveInfo, JobError> {
    let drive = drives
        .iter()
        .find(|d| d.id == job.target.id)
        .ok_or(JobError::DriveNotFound)?;
    if !is_target(drive) {
        return Err(JobError::NotATarget);
    }
    let checks = [
        ("path", drive.os_path == job.target.os_path),
        ("size", drive.size == job.target.size),
        ("model", drive.model == job.target.model),
        ("label", same_label(&job.target.label, &drive.label)),
    ];
    if let Some((field, _)) = checks.iter().find(|(_, same)| !same) {
        return Err(JobError::DriveChanged { field });
    }
    Ok(drive)
}

/// Whether two readings of a volume name can be the same card. An unmounted
/// volume has no name, so only two different names count as a change.
pub fn same_label(confirmed: &Option<String>, now: &Option<String>) -> bool {
    match (confirmed, now) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    }
}

/// Checks every volume the OS has mounted from `drive` for a toolbox backup
/// before a format unmounts or erases it. The raw check in [`run_on_device`]
/// reads only FAT32; this one also covers exFAT, NTFS and GPT cards.
pub(crate) fn check_mounted_backups(job: &Job, drive: &DriveInfo) -> Result<(), JobError> {
    let (Operation::Format {
        backup_markers,
        saved_backup,
        ..
    }
    | Operation::FormatExfat {
        backup_markers,
        saved_backup,
        ..
    }) = &job.operation
    else {
        return Ok(());
    };
    for mount in &drive.mount_points {
        check_backup_saved_mounted(Path::new(mount), backup_markers, saved_backup.as_deref())?;
    }
    Ok(())
}

/// Per-job salt for the capacity patterns, so blocks left on a card by an
/// earlier run never pass for this run's.
fn random_id() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    if let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        hasher.write_u128(now.as_nanos());
    }
    hasher.write_u32(std::process::id());
    hasher.finish()
}

pub(crate) fn check_manifest(actual: &Manifest, job: &Job) -> Result<(), JobError> {
    if actual.sorted() != job.manifest.sorted() {
        return Err(JobError::StagingChanged);
    }
    Ok(())
}

/// Runs a validated job on an opened device. Every check that can refuse the
/// job runs before the first write.
pub fn run_on_device<D: BlockDevice>(
    job: &Job,
    mut device: D,
    progress: &mut dyn FnMut(Stage, u64, u64),
) -> Result<JobReport, JobError> {
    if device.len() != job.target.size {
        return Err(JobError::DriveChanged { field: "size" });
    }
    progress(Stage::Prepare, 0, 1);
    let mut prepare = || -> Result<_, JobError> {
        let plan = plan_tree(&job.staging)?;
        check_manifest(&hash_tree(&plan)?, job)?;
        progress(Stage::Prepare, 1, 1);
        Ok(plan)
    };

    match &job.operation {
        Operation::FormatExfat { .. } => Err(JobError::Protocol(
            "exFAT jobs go through the mounted volume, not the raw device".into(),
        )),
        Operation::SaveBackup {
            markers,
            destination,
        } => {
            let backup = save_backup(&mut device, markers, destination)?;
            progress(Stage::Prepare, 1, 1);
            Ok(JobReport {
                backup: Some(backup),
                ..JobReport::default()
            })
        }
        Operation::ReadIdentity => {
            let found = read_identity(&mut device)?;
            progress(Stage::Prepare, 1, 1);
            Ok(JobReport {
                identity: Some(Identity {
                    label: found.label,
                    size: found.size,
                }),
                ..JobReport::default()
            })
        }
        Operation::Format {
            label,
            cluster_size,
            volume_id,
            backup_markers,
            saved_backup,
            capacity_check,
        } => {
            let plan = prepare()?;
            let options = FormatOptions {
                label: VolumeLabel::new(label)?,
                cluster_size: *cluster_size,
                volume_id: *volume_id,
            };
            let planned = plan_partition(device.len(), device.sector_size())?;
            check_format(&planned, &options)?;
            check_fits(&planned, &options, &plan)?;
            check_backup_saved(&mut device, backup_markers, saved_backup.as_deref())?;
            let capacity = if *capacity_check {
                Some(check_capacity(&mut device, random_id(), |done, total| {
                    progress(Stage::Capacity, done, total)
                })?)
            } else {
                None
            };

            progress(Stage::Format, 0, 1);
            let partition = write_partition_table(&mut device, volume_id.to_le_bytes())?;
            format_fat32(&mut device, &partition, &options)?;
            progress(Stage::Format, 1, 1);

            let volume = open_volume(&mut device, &partition)?;
            let written = write_tree(&volume, &plan, |done, total| {
                progress(Stage::Write, done, total)
            })?;
            let verify = verify_volume(&volume, &job.manifest, |done, total| {
                progress(Stage::Verify, done, total)
            })?;
            volume.unmount().map_err(MediaError::from)?;
            check_manifest(&written, job)?;
            Ok(JobReport {
                verify,
                capacity,
                ..JobReport::default()
            })
        }
        Operation::Clean {
            label,
            volume_size,
            remove,
        } => {
            let plan = prepare()?;
            let expected = VolumeIdentity {
                label: label.clone(),
                size: *volume_size,
            };
            let report = clean_volume(&mut device, &expected, remove, &plan, |stage, d, t| {
                let stage = match stage {
                    vagflash_media::CleanStage::Write => Stage::Write,
                    vagflash_media::CleanStage::Verify => Stage::Verify,
                };
                progress(stage, d, t)
            })?;
            check_manifest(&report.manifest, job)?;
            Ok(JobReport {
                removed: report.removed,
                verify: report.verify,
                ..JobReport::default()
            })
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use vagflash_media::Bus;

    pub(crate) fn stick() -> DriveInfo {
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
            label: Some("OLD".into()),
            mount_points: vec!["/Volumes/OLD".into()],
        }
    }

    fn job_for(drive: &DriveInfo) -> Job {
        Job {
            target: Target::of(drive),
            operation: Operation::Format {
                label: "VAGFLASH_FW".into(),
                cluster_size: 32 * 1024,
                volume_id: 1,
                backup_markers: Vec::new(),
                saved_backup: None,
                capacity_check: false,
            },
            staging: PathBuf::from("/nonexistent"),
            manifest: Manifest::default(),
        }
    }

    #[test]
    fn the_confirmed_drive_passes() {
        let drives = [stick()];
        let drive = validate(&job_for(&stick()), &drives).unwrap();
        assert_eq!(drive.id, "disk4");
    }

    #[test]
    fn changed_drives_are_refused() {
        let job = job_for(&stick());
        let unnamed = DriveInfo {
            label: None,
            ..stick()
        };
        assert!(validate(&job, &[unnamed]).is_ok());
        let cases: [(DriveInfo, &str); 4] = [
            (
                DriveInfo {
                    label: Some("HOLIDAY".into()),
                    ..stick()
                },
                "label",
            ),
            (
                DriveInfo {
                    size: 15_518_924_800,
                    ..stick()
                },
                "size",
            ),
            (
                DriveInfo {
                    model: "Kingston DataTraveler".into(),
                    ..stick()
                },
                "model",
            ),
            (
                DriveInfo {
                    os_path: "/dev/rdisk5".into(),
                    ..stick()
                },
                "path",
            ),
        ];
        for (drive, expected) in cases {
            match validate(&job, &[drive]) {
                Err(JobError::DriveChanged { field }) => assert_eq!(field, expected),
                other => panic!("{expected}: {other:?}"),
            }
        }
    }

    #[test]
    fn a_different_or_missing_id_is_refused() {
        let job = job_for(&stick());
        let other = DriveInfo {
            id: "disk5".into(),
            ..stick()
        };
        assert!(matches!(
            validate(&job, &[other]),
            Err(JobError::DriveNotFound)
        ));
        assert!(matches!(validate(&job, &[]), Err(JobError::DriveNotFound)));
    }

    #[test]
    fn drives_that_are_no_longer_targets_are_refused() {
        let job = job_for(&stick());
        let cases = [
            DriveInfo {
                removable: false,
                ..stick()
            },
            DriveInfo {
                is_system: true,
                ..stick()
            },
            DriveInfo {
                internal: true,
                ..stick()
            },
            DriveInfo {
                bus: Bus::Sata,
                ..stick()
            },
        ];
        for drive in cases {
            assert!(
                matches!(
                    validate(&job, std::slice::from_ref(&drive)),
                    Err(JobError::NotATarget)
                ),
                "{drive:?}"
            );
        }
    }

    #[test]
    fn only_writing_jobs_eject() {
        let save = Operation::SaveBackup {
            markers: vec!["backup".into()],
            destination: PathBuf::from("copy"),
        };
        assert!(!save.writes());
        assert!(!Operation::ReadIdentity.writes());
        let clean = Operation::Clean {
            label: "VFLASH".into(),
            volume_size: 1,
            remove: Vec::new(),
        };
        let exfat = Operation::FormatExfat {
            label: "VFLASH".into(),
            backup_markers: Vec::new(),
            saved_backup: None,
        };
        assert!(clean.writes() && exfat.writes());
    }

    #[test]
    fn job_json_round_trips() {
        let job = Job {
            operation: Operation::Clean {
                label: "VW_MAP".into(),
                volume_size: 7_947_157_504,
                remove: vec!["Navigation".into()],
            },
            ..job_for(&stick())
        };
        let json = serde_json::to_string(&job).unwrap();
        assert!(json.contains(r#""mode":"clean""#), "{json}");
        assert_eq!(serde_json::from_str::<Job>(&json).unwrap(), job);
    }
}
