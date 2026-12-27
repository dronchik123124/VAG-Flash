//! Jobs for drives the operating system formats (exFAT). VAG Flash cannot
//! write exFAT structures itself, so the OS formatter makes the volume and
//! the files go through the mounted filesystem (PLAN §5.6). The steps around
//! the OS calls are the same on every platform and are tested with a fake
//! host on a plain folder.

use std::path::{Path, PathBuf};

use vagflash_media::{
    DriveInfo, MediaError, TreePlan, TreeTarget, VolumeLabel, copy_tree, hash_tree, plan_tree_for,
    sweep_junk, verify_tree,
};

use crate::job::{
    Job, JobError, JobReport, Operation, Stage, check_manifest, check_mounted_backups,
};

/// The OS side of an exFAT job.
pub trait ExfatHost {
    /// Checks a drive with no mounted volume for a toolbox backup before
    /// [`erase`](Self::erase), refusing what it cannot read. Without it an
    /// unmounted toolbox card would be erased unchecked.
    fn check_unmounted_backup(
        &mut self,
        markers: &[String],
        saved: Option<&Path>,
    ) -> Result<(), JobError>;

    /// Finds the drive again right before [`erase`](Self::erase), which knows
    /// it only by its number. Reading the staged tree takes minutes, enough
    /// to pull the card out and put another one in.
    fn confirm(&mut self, job: &Job) -> Result<(), JobError>;

    /// Replaces everything on the drive with one exFAT partition labelled
    /// `label` and returns where it is mounted.
    fn erase(&mut self, label: &str) -> Result<PathBuf, JobError>;

    /// Asks the OS to leave the fresh volume alone while files are copied.
    fn quiet(&mut self, _root: &Path) {}

    /// Mounts the volume read-only so nothing more can appear on it, and
    /// returns the new mount point.
    fn remount_read_only(&mut self, root: &Path) -> Result<PathBuf, JobError>;

    /// Whether the drive was ejected.
    fn eject(&mut self) -> bool;
}

/// Runs a [`Operation::FormatExfat`] job on `drive`, which [`crate::validate`]
/// returned for this job. Every check that can refuse the job runs before
/// the OS formatter is called.
pub fn run_exfat(
    job: &Job,
    drive: &DriveInfo,
    host: &mut dyn ExfatHost,
    progress: &mut dyn FnMut(Stage, u64, u64),
) -> Result<JobReport, JobError> {
    let Operation::FormatExfat {
        label,
        backup_markers,
        saved_backup,
    } = &job.operation
    else {
        return Err(JobError::Protocol("not an exFAT job".into()));
    };
    progress(Stage::Prepare, 0, 1);
    VolumeLabel::new(label)?;
    let plan = plan_tree_for(&job.staging, TreeTarget::Exfat)?;
    check_manifest(&hash_tree(&plan)?, job)?;
    check_room(&plan, drive.size)?;
    if drive.mount_points.is_empty() {
        host.check_unmounted_backup(backup_markers, saved_backup.as_deref())?;
    } else {
        check_mounted_backups(job, drive)?;
    }
    progress(Stage::Prepare, 1, 1);

    progress(Stage::Format, 0, 1);
    host.confirm(job)?;
    let root = host.erase(label)?;
    host.quiet(&root);
    progress(Stage::Format, 1, 1);

    let written = copy_tree(&plan, &root, |done, total| {
        progress(Stage::Write, done, total)
    })?;
    check_manifest(&written, job)?;
    // macOS writes .fseventsd and Spotlight files while the volume is
    // mounted read-write; sweep them last, then stop any new ones by
    // remounting read-only before the read-back.
    sweep_junk(&root)?;
    let root = host.remount_read_only(&root)?;
    let verify = verify_tree(&root, &job.manifest, |done, total| {
        progress(Stage::Verify, done, total)
    })?;

    progress(Stage::Eject, 0, 1);
    let ejected = host.eject();
    progress(Stage::Eject, 1, 1);
    Ok(JobReport {
        verify,
        ejected,
        ..JobReport::default()
    })
}

/// Refuses a tree that cannot fit before the card is erased. The OS picks the
/// cluster size, 128 KiB at most on the cards units take.
fn check_room(plan: &TreePlan, size: u64) -> Result<(), JobError> {
    const CLUSTER: u64 = 128 * 1024;
    // Partition alignment, allocation bitmap and up-case table.
    const OVERHEAD: u64 = 16 << 20;
    let needed = plan.bytes_in_clusters(CLUSTER);
    let available = size.saturating_sub(OVERHEAD);
    if needed > available {
        return Err(MediaError::VolumeFull { needed, available }.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::Target;
    use crate::job::tests::stick;
    use std::fs;
    use vagflash_media::Manifest;

    /// A drive that is a folder: erasing empties it, the read-only mount is
    /// the same folder.
    struct FolderHost {
        root: PathBuf,
        erased: Option<String>,
        junk_after_sweep: bool,
        swapped: bool,
        log: Vec<&'static str>,
    }

    impl FolderHost {
        fn new(root: &Path) -> Self {
            Self {
                root: root.to_owned(),
                erased: None,
                junk_after_sweep: false,
                swapped: false,
                log: Vec::new(),
            }
        }
    }

    impl ExfatHost for FolderHost {
        // The folder stands in for the raw device.
        fn check_unmounted_backup(
            &mut self,
            markers: &[String],
            saved: Option<&Path>,
        ) -> Result<(), JobError> {
            self.log.push("check_unmounted");
            vagflash_media::check_backup_saved_mounted(&self.root, markers, saved)?;
            Ok(())
        }

        fn confirm(&mut self, _: &Job) -> Result<(), JobError> {
            self.log.push("confirm");
            if self.swapped {
                return Err(JobError::DriveChanged { field: "size" });
            }
            Ok(())
        }

        fn erase(&mut self, label: &str) -> Result<PathBuf, JobError> {
            self.log.push("erase");
            fs::remove_dir_all(&self.root)?;
            fs::create_dir(&self.root)?;
            // What macOS creates right after mounting.
            fs::create_dir(self.root.join(".fseventsd"))?;
            self.erased = Some(label.to_owned());
            Ok(self.root.clone())
        }

        fn quiet(&mut self, root: &Path) {
            self.log.push("quiet");
            let _ = fs::write(root.join(".metadata_never_index"), b"");
        }

        fn remount_read_only(&mut self, root: &Path) -> Result<PathBuf, JobError> {
            self.log.push("remount");
            if self.junk_after_sweep {
                fs::write(root.join(".DS_Store"), b"late")?;
            }
            Ok(root.to_owned())
        }

        fn eject(&mut self) -> bool {
            self.log.push("eject");
            true
        }
    }

    fn put(root: &Path, path: &str, data: &[u8]) {
        let full = root.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, data).unwrap();
    }

    fn job(staging: &Path, markers: &[&str], saved: Option<PathBuf>) -> Job {
        let plan = plan_tree_for(staging, TreeTarget::Exfat).unwrap();
        Job {
            target: Target::of(&stick()),
            operation: Operation::FormatExfat {
                label: "VFLASH_MAP".into(),
                backup_markers: markers.iter().map(|m| (*m).to_owned()).collect(),
                saved_backup: saved,
            },
            staging: staging.to_owned(),
            manifest: hash_tree(&plan).unwrap(),
        }
    }

    fn staging() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "metainfo2.txt", b"[common]\n");
        put(dir.path(), "Update/data.bin", &[7; 100_000]);
        dir
    }

    #[test]
    fn the_tree_is_written_swept_and_verified() {
        let staging = staging();
        let volume = tempfile::tempdir().unwrap();
        fs::write(volume.path().join("old.txt"), b"old").unwrap();
        let mut host = FolderHost::new(volume.path());
        let mut stages = Vec::new();
        let report = run_exfat(
            &job(staging.path(), &[], None),
            &stick(),
            &mut host,
            &mut |s, _, _| stages.push(s),
        )
        .unwrap();
        assert!(report.verify.is_clean(), "{:?}", report.verify);
        assert!(report.ejected);
        assert_eq!(host.erased.as_deref(), Some("VFLASH_MAP"));
        assert_eq!(host.log, ["confirm", "erase", "quiet", "remount", "eject"]);
        assert!(!volume.path().join("old.txt").exists());
        assert!(!volume.path().join(".fseventsd").exists());
        assert!(!volume.path().join(".metadata_never_index").exists());
        stages.dedup();
        assert_eq!(
            stages,
            [
                Stage::Prepare,
                Stage::Format,
                Stage::Write,
                Stage::Verify,
                Stage::Eject
            ]
        );
    }

    #[test]
    fn junk_that_appears_late_is_reported_not_hidden() {
        let staging = staging();
        let volume = tempfile::tempdir().unwrap();
        let mut host = FolderHost::new(volume.path());
        host.junk_after_sweep = true;
        let report = run_exfat(
            &job(staging.path(), &[], None),
            &stick(),
            &mut host,
            &mut |_, _, _| {},
        )
        .unwrap();
        assert!(report.verify.missing.is_empty() && report.verify.mismatched.is_empty());
        assert_eq!(report.verify.unexpected.len(), 1);
        assert!(report.verify.unexpected[0].os_junk);
    }

    #[test]
    fn a_changed_staging_tree_is_refused_before_erasing() {
        let staging = staging();
        let job = job(staging.path(), &[], None);
        put(staging.path(), "metainfo2.txt", b"[changed]\n");
        let volume = tempfile::tempdir().unwrap();
        let mut host = FolderHost::new(volume.path());
        let err = run_exfat(&job, &stick(), &mut host, &mut |_, _, _| {}).unwrap_err();
        assert_eq!(err.code(), "staging_changed");
        assert!(host.log.is_empty());
    }

    #[test]
    fn an_unsaved_toolbox_backup_on_the_mounted_card_stops_the_erase() {
        let staging = staging();
        let card = tempfile::tempdir().unwrap();
        put(card.path(), "backup/MU1234/ifs.bin", b"unit");
        let drive = DriveInfo {
            mount_points: vec![card.path().to_string_lossy().into_owned()],
            ..stick()
        };
        let mut host = FolderHost::new(card.path());
        let err = run_exfat(
            &job(staging.path(), &["backup"], None),
            &drive,
            &mut host,
            &mut |_, _, _| {},
        )
        .unwrap_err();
        assert_eq!(err.code(), "backup_not_saved");
        assert!(host.log.is_empty());
        assert!(card.path().join("backup/MU1234/ifs.bin").exists());
    }

    #[test]
    fn a_card_with_no_mounted_volume_is_read_before_the_erase() {
        let staging = staging();
        let card = tempfile::tempdir().unwrap();
        put(card.path(), "backup/MU1234/ifs.bin", b"unit");
        let drive = DriveInfo {
            mount_points: Vec::new(),
            ..stick()
        };
        let mut host = FolderHost::new(card.path());
        let err = run_exfat(
            &job(staging.path(), &["backup"], None),
            &drive,
            &mut host,
            &mut |_, _, _| {},
        )
        .unwrap_err();
        assert_eq!(err.code(), "backup_not_saved");
        assert_eq!(host.log, ["check_unmounted"]);
        assert!(card.path().join("backup/MU1234/ifs.bin").exists());
    }

    #[test]
    fn a_card_swapped_while_files_were_read_is_not_erased() {
        let staging = staging();
        let volume = tempfile::tempdir().unwrap();
        fs::write(volume.path().join("photo.jpg"), b"theirs").unwrap();
        let mut host = FolderHost::new(volume.path());
        host.swapped = true;
        let drive = DriveInfo {
            mount_points: vec![volume.path().to_string_lossy().into_owned()],
            ..stick()
        };
        let err = run_exfat(
            &job(staging.path(), &[], None),
            &drive,
            &mut host,
            &mut |_, _, _| {},
        )
        .unwrap_err();
        assert_eq!(err.code(), "drive_changed");
        assert_eq!(host.log, ["confirm"]);
        assert!(volume.path().join("photo.jpg").exists());
    }

    #[test]
    fn a_tree_that_does_not_fit_is_refused_before_erasing() {
        let staging = staging();
        let volume = tempfile::tempdir().unwrap();
        let mut host = FolderHost::new(volume.path());
        let small = DriveInfo {
            size: (16 << 20) + 200_000,
            ..stick()
        };
        let err = run_exfat(
            &job(staging.path(), &[], None),
            &small,
            &mut host,
            &mut |_, _, _| {},
        )
        .unwrap_err();
        assert_eq!(err.code(), "volume_full");
        assert!(host.log.is_empty());
    }

    #[test]
    fn other_operations_are_refused() {
        let staging = staging();
        let mut job = job(staging.path(), &[], None);
        job.operation = Operation::ReadIdentity;
        job.manifest = Manifest::default();
        let volume = tempfile::tempdir().unwrap();
        let mut host = FolderHost::new(volume.path());
        assert!(run_exfat(&job, &stick(), &mut host, &mut |_, _, _| {}).is_err());
        assert!(host.log.is_empty());
    }
}
