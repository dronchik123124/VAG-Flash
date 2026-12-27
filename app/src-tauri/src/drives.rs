//! Target drives, saved toolbox backups and the standalone format job behind
//! the Drives page. The write itself happens in `vagflash-elevate`.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime};
use tauri_specta::Event;
use vagflash_elevate::{
    Awake, Job, JobError, JobReport, Operation, Stage, Target, run_privileged, same_label,
};
use vagflash_media::{
    Bus, DEFAULT_CLUSTER_SIZE, DriveInfo, DriveWatcher, Manifest, MediaError, MismatchKind,
    SavedBackup, VolumeLabel, list_backups, list_targets, new_backup_folder,
};

use crate::catalog::CatalogState;
use crate::error::{CommandError, CommandResult};

/// Cluster sizes the UI offers. VW asks for 4 KiB on MIB2 Standard map cards.
pub const CLUSTER_SIZES: [u32; 2] = [4096, DEFAULT_CLUSTER_SIZE];
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
const BACKUPS_DIR: &str = "backups";
const STAGING_DIR: &str = "staging";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum DriveBus {
    Usb,
    Sd,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct DriveView {
    pub id: String,
    pub os_path: String,
    pub model: String,
    pub vendor: Option<String>,
    /// Bytes. A JS number holds them exactly up to 9 PB.
    #[specta(type = specta_typescript::Number)]
    pub size: u64,
    pub bus: DriveBus,
    pub label: Option<String>,
    pub mount_points: Vec<String>,
}

impl DriveView {
    fn of(drive: &DriveInfo) -> Self {
        Self {
            id: drive.id.clone(),
            os_path: drive.os_path.clone(),
            model: drive.model.clone(),
            vendor: drive.vendor.clone(),
            size: drive.size,
            // Only USB and SD drives pass is_target.
            bus: if drive.bus == Bus::Sd {
                DriveBus::Sd
            } else {
                DriveBus::Usb
            },
            label: drive.label.clone(),
            mount_points: drive.mount_points.clone(),
        }
    }
}

/// Sent whenever the set of target drives changes.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct DrivesChanged {
    pub drives: Vec<DriveView>,
    pub error: Option<CommandError>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct BackupView {
    /// Garage car id; `None` for backups not assigned to a car.
    pub car_id: Option<String>,
    /// RFC 3339, UTC.
    pub taken: String,
    #[specta(type = specta_typescript::Number)]
    pub size: u64,
    pub files: u32,
    pub path: String,
}

impl BackupView {
    fn of(backup: &SavedBackup) -> Self {
        Self {
            car_id: (backup.car != "unassigned").then(|| backup.car.clone()),
            taken: rfc3339(&backup.taken).unwrap_or_else(|| backup.taken.clone()),
            size: backup.size,
            files: u32::try_from(backup.files).unwrap_or(u32::MAX),
            path: backup.path.to_string_lossy().into_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct FormatRequest {
    pub label: String,
    pub cluster_size: u32,
    pub capacity_check: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum JobStage {
    Prepare,
    Capacity,
    Format,
    Write,
    Verify,
    Eject,
}

impl From<Stage> for JobStage {
    fn from(stage: Stage) -> Self {
        match stage {
            Stage::Prepare => JobStage::Prepare,
            Stage::Capacity => JobStage::Capacity,
            Stage::Format => JobStage::Format,
            Stage::Write => JobStage::Write,
            Stage::Verify => JobStage::Verify,
            Stage::Eject => JobStage::Eject,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct JobProgress {
    pub stage: JobStage,
    #[specta(type = specta_typescript::Number)]
    pub done: u64,
    #[specta(type = specta_typescript::Number)]
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum MismatchProblem {
    ExpectedFile,
    ExpectedDir,
    Size,
    Hash,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct MismatchView {
    pub path: String,
    pub problem: MismatchProblem,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct UnexpectedView {
    pub path: String,
    pub is_dir: bool,
    pub os_junk: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct JobResult {
    pub missing: Vec<String>,
    pub mismatched: Vec<MismatchView>,
    pub unexpected: Vec<UnexpectedView>,
    pub ejected: bool,
    /// The job ran a capacity check and it passed.
    pub capacity_checked: bool,
    /// Bytes the capacity check confirmed; 0 when none ran.
    #[specta(type = specta_typescript::Number)]
    pub capacity_bytes: u64,
}

impl JobResult {
    pub(crate) fn of(report: &JobReport) -> Self {
        let verify = &report.verify;
        Self {
            missing: verify.missing.clone(),
            mismatched: verify
                .mismatched
                .iter()
                .map(|m| MismatchView {
                    path: m.path.clone(),
                    problem: match m.problem {
                        MismatchKind::ExpectedFile => MismatchProblem::ExpectedFile,
                        MismatchKind::ExpectedDir => MismatchProblem::ExpectedDir,
                        MismatchKind::Size { .. } => MismatchProblem::Size,
                        MismatchKind::Hash => MismatchProblem::Hash,
                    },
                })
                .collect(),
            unexpected: verify
                .unexpected
                .iter()
                .map(|u| UnexpectedView {
                    path: u.path.clone(),
                    is_dir: u.is_dir,
                    os_junk: u.os_junk,
                })
                .collect(),
            ejected: report.ejected,
            capacity_checked: report.capacity.is_some(),
            capacity_bytes: report.capacity.map_or(0, |c| c.verified),
        }
    }
}

pub struct DrivesState {
    /// One job at a time; a second window cannot exist (single instance),
    /// but a double click can.
    busy: AtomicBool,
    /// Backups saved in this session, by drive id, for the format job that
    /// was refused because of them.
    saved: Mutex<HashMap<String, PathBuf>>,
    data_dir: PathBuf,
    cache_dir: PathBuf,
    _watcher: Mutex<Option<DriveWatcher>>,
}

impl DrivesState {
    fn backups_root(&self) -> PathBuf {
        self.data_dir.join(BACKUPS_DIR)
    }

    fn saved_backup(&self, drive_id: &str) -> Option<PathBuf> {
        lock(&self.saved).get(drive_id).cloned()
    }

    fn remember_backup(&self, drive_id: &str, folder: PathBuf) {
        lock(&self.saved).insert(drive_id.to_owned(), folder);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Marks the state busy for the guard's lifetime.
struct Busy<'a>(&'a AtomicBool);

impl<'a> Busy<'a> {
    fn take(flag: &'a AtomicBool) -> CommandResult<Self> {
        flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| CommandError::new("drive_job_running"))?;
        Ok(Self(flag))
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// A drive is being read or written right now.
pub(crate) fn is_busy<R: Runtime>(app: &AppHandle<R>) -> bool {
    state(app).is_ok_and(|s| s.busy.load(Ordering::SeqCst))
}

/// Holds the one-job-at-a-time flag for callers outside this module, such
/// as the Prepare wizard, so its jobs and the Drives page never overlap.
pub(crate) struct Exclusive<R: Runtime>(AppHandle<R>);

impl<R: Runtime> Exclusive<R> {
    pub(crate) fn take(app: &AppHandle<R>) -> CommandResult<Self> {
        state(app)?
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| CommandError::new("drive_job_running"))?;
        Ok(Self(app.clone()))
    }
}

impl<R: Runtime> Drop for Exclusive<R> {
    fn drop(&mut self) {
        if let Ok(state) = state(&self.0) {
            state.busy.store(false, Ordering::SeqCst);
        }
    }
}

pub(crate) fn markers_of<R: Runtime>(app: &AppHandle<R>) -> Vec<String> {
    match app.try_state::<CatalogState>() {
        Some(catalog) => backup_markers(&catalog.catalog()),
        None => Vec::new(),
    }
}

pub(crate) fn saved_backup_of<R: Runtime>(app: &AppHandle<R>, drive_id: &str) -> Option<PathBuf> {
    state(app).ok().and_then(|s| s.saved_backup(drive_id))
}

pub fn init<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let state = DrivesState {
        busy: AtomicBool::new(false),
        saved: Mutex::new(HashMap::new()),
        data_dir: app.path().app_data_dir()?,
        cache_dir: app.path().app_cache_dir()?,
        _watcher: Mutex::new(None),
    };
    let handle = app.clone();
    let watcher = DriveWatcher::start(move |result| {
        let event = match result {
            Ok(drives) => DrivesChanged {
                drives: drives.iter().map(DriveView::of).collect(),
                error: None,
            },
            Err(error) => DrivesChanged {
                drives: Vec::new(),
                error: Some(media_error(&error)),
            },
        };
        if let Err(error) = event.emit(&handle) {
            tracing::warn!("cannot send the drive list: {error}");
        }
    });
    *lock(&state._watcher) = Some(watcher);
    app.manage(state);
    Ok(())
}

fn state<R: Runtime>(app: &AppHandle<R>) -> CommandResult<tauri::State<'_, DrivesState>> {
    app.try_state::<DrivesState>()
        .ok_or_else(|| CommandError::new("drives_unavailable"))
}

fn media_error(error: &MediaError) -> CommandError {
    CommandError::new(error.code())
}

pub fn job_error(error: &JobError) -> CommandError {
    let mut base = CommandError::new(error.code());
    for (key, value) in error.params() {
        base = base.with(key, value);
    }
    match error {
        JobError::DriveChanged { field } => base.with("field", field),
        JobError::Media(MediaError::BackupNotSaved { found }) => {
            base.with("found", found.join(", "))
        }
        JobError::OsFormat(detail) => base.with("detail", detail),
        JobError::Helper { code, detail, .. } if code == "os_format_failed" => {
            base.with("detail", detail)
        }
        _ => base,
    }
}

/// The drive as the user saw it when confirming. macOS hands a freed
/// `diskN` to the next device plugged in, so the id alone does not say the
/// card is still the one the user picked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ConfirmedDrive {
    pub id: String,
    pub model: String,
    #[specta(type = specta_typescript::Number)]
    pub size: u64,
    pub label: Option<String>,
}

/// The confirmed drive from a fresh list, so a stale UI cannot name a drive
/// that is gone, no longer a target or now a different device.
pub(crate) fn find_target(confirmed: &ConfirmedDrive) -> CommandResult<DriveInfo> {
    pick_target(list_targets().map_err(|e| media_error(&e))?, confirmed)
}

fn pick_target(drives: Vec<DriveInfo>, confirmed: &ConfirmedDrive) -> CommandResult<DriveInfo> {
    let drive = drives
        .into_iter()
        .find(|d| d.id == confirmed.id)
        .ok_or_else(|| CommandError::new("drive_not_found"))?;
    if drive.model != confirmed.model {
        return Err(CommandError::new("drive_changed").with("field", "model"));
    }
    if drive.size != confirmed.size {
        return Err(CommandError::new("drive_changed").with("field", "size"));
    }
    if !same_label(&confirmed.label, &drive.label) {
        return Err(CommandError::new("drive_changed").with("field", "label"));
    }
    Ok(drive)
}

/// Every backup marker in the catalog. Formatting checks them all, because
/// the user may not know which toolbox was on the card.
fn backup_markers(catalog: &vagflash_catalog::Catalog) -> Vec<String> {
    let markers: BTreeSet<String> = catalog
        .content
        .toolboxes
        .iter()
        .flat_map(|t| t.backup_markers.iter().cloned())
        .collect();
    markers.into_iter().collect()
}

/// Checks a format request before anything asks for a password, so a typo
/// in the label never reaches the privilege prompt.
fn check_request(request: &FormatRequest) -> CommandResult<()> {
    VolumeLabel::new(&request.label).map_err(|e| media_error(&e))?;
    if !CLUSTER_SIZES.contains(&request.cluster_size) {
        return Err(CommandError::new("cluster_size"));
    }
    Ok(())
}

pub fn format_job(
    drive: &DriveInfo,
    request: &FormatRequest,
    staging: &Path,
    markers: Vec<String>,
    saved_backup: Option<PathBuf>,
    volume_id: u32,
) -> Job {
    Job {
        target: Target::of(drive),
        operation: Operation::Format {
            label: request.label.clone(),
            cluster_size: request.cluster_size,
            volume_id,
            backup_markers: markers,
            saved_backup,
            capacity_check: request.capacity_check,
        },
        staging: staging.to_owned(),
        manifest: Manifest::default(),
    }
}

/// Throttles progress to about four updates a second (TASKS §2), but never
/// drops a stage change or a stage's last step.
struct Throttle {
    last: Option<(Stage, Instant)>,
}

impl Throttle {
    fn new() -> Self {
        Self { last: None }
    }

    fn pass(&mut self, stage: Stage, done: u64, total: u64, now: Instant) -> bool {
        let pass = match self.last {
            None => true,
            Some((last_stage, at)) => {
                last_stage != stage || done >= total || now.duration_since(at) >= PROGRESS_INTERVAL
            }
        };
        if pass {
            self.last = Some((stage, now));
        }
        pass
    }
}

/// `vagflash-writer.exe` sits next to the app executable, both in a bundle
/// and in a cargo target dir.
fn writer_path() -> PathBuf {
    let name = if cfg!(windows) {
        "vagflash-writer.exe"
    } else {
        "vagflash-writer"
    };
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

pub(crate) async fn run_job(job: Job, channel: Channel<JobProgress>) -> CommandResult<JobReport> {
    tauri::async_runtime::spawn_blocking(move || {
        let _awake = Awake::keep();
        let mut throttle = Throttle::new();
        let mut progress = |stage: Stage, done: u64, total: u64| {
            if throttle.pass(stage, done, total, Instant::now()) {
                let _ = channel.send(JobProgress {
                    stage: stage.into(),
                    done,
                    total,
                });
            }
        };
        run_privileged(&job, &writer_path(), &mut progress).map_err(|e| {
            tracing::warn!(code = %e.code(), "drive job failed: {e}");
            job_error(&e)
        })
    })
    .await
    .map_err(|_| CommandError::new("unknown"))?
}

pub(crate) fn random_u32() -> u32 {
    let bytes = uuid::Uuid::new_v4().into_bytes();
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

#[tauri::command]
#[specta::specta]
pub fn drives_list() -> CommandResult<Vec<DriveView>> {
    Ok(list_targets()
        .map_err(|e| media_error(&e))?
        .iter()
        .map(DriveView::of)
        .collect())
}

#[tauri::command]
#[specta::specta]
pub fn drive_backups<R: Runtime>(app: AppHandle<R>) -> CommandResult<Vec<BackupView>> {
    let state = state(&app)?;
    Ok(list_backups(&state.backups_root())
        .map_err(|e| media_error(&e))?
        .iter()
        .map(BackupView::of)
        .collect())
}

/// Erases the drive and formats it as one FAT32 volume with no files.
#[tauri::command]
#[specta::specta]
pub async fn drive_format<R: Runtime>(
    app: AppHandle<R>,
    drive: ConfirmedDrive,
    request: FormatRequest,
    on_progress: Channel<JobProgress>,
) -> CommandResult<JobResult> {
    check_request(&request)?;
    let state = state(&app)?;
    let _busy = Busy::take(&state.busy)?;
    let drive_id = drive.id.clone();
    let drive = find_target(&drive)?;
    let markers = match app.try_state::<CatalogState>() {
        Some(catalog) => backup_markers(&catalog.catalog()),
        None => Vec::new(),
    };
    let staging = state
        .cache_dir
        .join(STAGING_DIR)
        .join(uuid::Uuid::new_v4().simple().to_string());
    std::fs::create_dir_all(&staging).map_err(|_| CommandError::new("io"))?;
    let job = format_job(
        &drive,
        &request,
        &staging,
        markers,
        state.saved_backup(&drive_id),
        random_u32(),
    );
    let result = run_job(job, on_progress).await;
    let _ = std::fs::remove_dir_all(&staging);
    Ok(JobResult::of(&result?))
}

/// Copies the unit backup on the drive to `<app data>/backups`. A later
/// format of the same drive in this session uses the copy.
#[tauri::command]
#[specta::specta]
pub async fn drive_save_backup<R: Runtime>(
    app: AppHandle<R>,
    drive: ConfirmedDrive,
    car_id: Option<String>,
    on_progress: Channel<JobProgress>,
) -> CommandResult<BackupView> {
    let state = state(&app)?;
    let _busy = Busy::take(&state.busy)?;
    let drive_id = drive.id.clone();
    let drive = find_target(&drive)?;
    let markers = match app.try_state::<CatalogState>() {
        Some(catalog) => backup_markers(&catalog.catalog()),
        None => Vec::new(),
    };
    if markers.is_empty() {
        return Err(CommandError::new("no_backup_markers"));
    }
    let root = state.backups_root();
    let folder = new_backup_folder(&root, car_id.as_deref(), SystemTime::now())
        .map_err(|e| media_error(&e))?;
    let job = Job {
        target: Target::of(&drive),
        operation: Operation::SaveBackup {
            markers,
            destination: folder.clone(),
        },
        staging: PathBuf::new(),
        manifest: Manifest::default(),
    };
    let report = run_job(job, on_progress).await?;
    if report.backup.is_none_or(|m| m.entries.is_empty()) {
        return Err(CommandError::new("no_backup_found"));
    }
    state.remember_backup(&drive_id, folder.clone());
    list_backups(&root)
        .map_err(|e| media_error(&e))?
        .iter()
        .find(|b| b.path == folder)
        .map(BackupView::of)
        .ok_or_else(|| CommandError::new("backup_copy_mismatch"))
}

/// `20261205T010203Z` as `2026-12-05T01:02:03Z`.
fn rfc3339(stamp: &str) -> Option<String> {
    let b = stamp.as_bytes();
    let digits =
        |r: std::ops::Range<usize>| b.get(r).is_some_and(|s| s.iter().all(u8::is_ascii_digit));
    if b.len() != 16 || !digits(0..8) || b[8] != b'T' || !digits(9..15) || b[15] != b'Z' {
        return None;
    }
    Some(format!(
        "{}-{}-{}T{}:{}:{}Z",
        &stamp[0..4],
        &stamp[4..6],
        &stamp[6..8],
        &stamp[9..11],
        &stamp[11..13],
        &stamp[13..15]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stick() -> DriveInfo {
        DriveInfo {
            id: "disk4".into(),
            os_path: "/dev/rdisk4".into(),
            model: "SanDisk Ultra".into(),
            vendor: Some("SanDisk".into()),
            size: 31_037_849_600,
            bus: Bus::Usb,
            removable: true,
            internal: false,
            is_system: false,
            label: Some("OLD".into()),
            mount_points: vec!["/Volumes/OLD".into()],
        }
    }

    #[test]
    fn a_reused_drive_id_on_another_device_is_refused() {
        let confirmed = ConfirmedDrive {
            id: "disk4".into(),
            model: "SanDisk Ultra".into(),
            size: 31_037_849_600,
            label: Some("OLD".into()),
        };
        assert_eq!(pick_target(vec![stick()], &confirmed).unwrap(), stick());
        // The confirmed card was pulled and another device got disk4.
        let other = DriveInfo {
            model: "Kingston DataTraveler".into(),
            ..stick()
        };
        let err = pick_target(vec![other], &confirmed).unwrap_err();
        assert_eq!(
            (err.code.as_str(), err.params["field"].as_str()),
            ("drive_changed", "model")
        );
        let same_model = DriveInfo {
            size: 15_518_924_800,
            ..stick()
        };
        let err = pick_target(vec![same_model], &confirmed).unwrap_err();
        assert_eq!(err.params["field"], "size");
        // Two cards of one kind in the same reader differ only by name.
        let other_card = DriveInfo {
            label: Some("HOLIDAY".into()),
            ..stick()
        };
        let err = pick_target(vec![other_card], &confirmed).unwrap_err();
        assert_eq!(err.params["field"], "label");
        assert_eq!(
            pick_target(vec![], &confirmed).unwrap_err().code,
            "drive_not_found"
        );
    }

    fn request() -> FormatRequest {
        FormatRequest {
            label: "VAGFLASH".into(),
            cluster_size: 4096,
            capacity_check: true,
        }
    }

    #[test]
    fn requests_are_checked_before_any_prompt() {
        check_request(&request()).unwrap();
        let bad_label = FormatRequest {
            label: "lower".into(),
            ..request()
        };
        assert_eq!(check_request(&bad_label).unwrap_err().code, "invalid_label");
        let bad_cluster = FormatRequest {
            cluster_size: 8192,
            ..request()
        };
        assert_eq!(
            check_request(&bad_cluster).unwrap_err().code,
            "cluster_size"
        );
    }

    #[test]
    fn the_format_job_carries_the_confirmed_drive_and_options() {
        let job = format_job(
            &stick(),
            &request(),
            Path::new("/tmp/empty"),
            vec!["Backup".into()],
            Some(PathBuf::from("/b")),
            7,
        );
        assert_eq!(job.target.id, "disk4");
        assert_eq!(job.target.size, 31_037_849_600);
        assert_eq!(job.target.model, "SanDisk Ultra");
        assert!(job.manifest.entries.is_empty());
        match job.operation {
            Operation::Format {
                label,
                cluster_size,
                volume_id,
                backup_markers,
                saved_backup,
                capacity_check,
            } => {
                assert_eq!(label, "VAGFLASH");
                assert_eq!(cluster_size, 4096);
                assert_eq!(volume_id, 7);
                assert_eq!(backup_markers, ["Backup"]);
                assert_eq!(saved_backup, Some(PathBuf::from("/b")));
                assert!(capacity_check);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn progress_is_throttled_without_losing_stage_ends() {
        let mut throttle = Throttle::new();
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        assert!(throttle.pass(Stage::Write, 0, 10, ms(0)));
        assert!(!throttle.pass(Stage::Write, 1, 10, ms(100)));
        assert!(throttle.pass(Stage::Write, 2, 10, ms(260)));
        assert!(!throttle.pass(Stage::Write, 3, 10, ms(300)));
        assert!(throttle.pass(Stage::Write, 10, 10, ms(310)));
        assert!(throttle.pass(Stage::Verify, 0, 10, ms(320)));
    }

    #[test]
    fn errors_keep_their_code_and_useful_params() {
        let err = job_error(&JobError::OsFormat("diskutil eraseDisk: busy".into()));
        assert_eq!(err.code, "os_format_failed");
        assert!(format!("{err:?}").contains("diskutil eraseDisk: busy"));
        let err = job_error(&JobError::DriveChanged { field: "size" });
        assert_eq!(err.code, "drive_changed");
        assert_eq!(err.params["field"], "size");
        let err = job_error(&JobError::Media(MediaError::BackupNotSaved {
            found: vec!["Backup".into(), "Dumps/eeprom.bin".into()],
        }));
        assert_eq!(err.code, "backup_not_saved");
        assert_eq!(err.params["found"], "Backup, Dumps/eeprom.bin");
        assert_eq!(
            job_error(&JobError::AuthorizationDenied).code,
            "authorization_denied"
        );
    }

    #[test]
    fn drives_and_backups_are_shown_in_ui_terms() {
        let view = DriveView::of(&DriveInfo {
            bus: Bus::Sd,
            ..stick()
        });
        assert_eq!(view.bus, DriveBus::Sd);
        assert_eq!(view.size, 31_037_849_600);
        let backup = BackupView::of(&SavedBackup {
            car: "unassigned".into(),
            taken: "20261205T010203Z".into(),
            path: PathBuf::from("/b"),
            size: 10,
            files: 2,
        });
        assert_eq!(backup.car_id, None);
        assert_eq!(backup.taken, "2026-12-05T01:02:03Z");
        assert_eq!(rfc3339("2026-12-05"), None);
    }
}
