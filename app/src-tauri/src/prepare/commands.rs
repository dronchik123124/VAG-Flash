//! Tauri commands of the Prepare wizard. Each one loads the job, does one
//! stage's work and saves the job again, so closing the app loses nothing
//! that was finished.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::watch;
use vagflash_catalog::Catalog;
use vagflash_elevate::{Identity, Job, Operation, Target};
use vagflash_fetch::{
    Cache, Control, DEFAULT_CONCURRENCY, Downloader, FailureLog, Phase, Progress,
};
use vagflash_media::Manifest;

use super::fetch::{Fetched, check_cache, fetch};
use super::plan::{Goal, GoalsView, RecipeView, goals_for, plan_for, recipe_view};
use super::record::{DriveRecord, JobRecord, JobStore, JobView, PrepareOutcome, PrepareStage, now};
use super::report::{ReportView, report};
use super::stage::{Confirm, JobInput, Staged, drive_job, stage_drive};
use super::steps::{GuideLanguage, StepView, steps};
use crate::cache::{self, CacheLock, cache_error};
use crate::catalog::CatalogState;
use crate::drives::{
    Exclusive, JobProgress, JobResult, find_target, markers_of, random_u32, run_job,
    saved_backup_of,
};
use crate::error::{CommandError, CommandResult};
use crate::garage::Garage;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// Inside the cache root: unpacked packages are as large as the downloads.
const STAGING_DIR: &str = "staging";
const MANUAL_DIR: &str = "manual";

pub struct PrepareState {
    store: JobStore,
    downloader: Downloader,
    failures: Mutex<FailureLog>,
    control: Mutex<Option<Control>>,
    cancel: Arc<AtomicBool>,
    downloading: AtomicBool,
}

pub fn init<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let client = vagflash_fetch::client().map_err(std::io::Error::other)?;
    app.manage(PrepareState {
        store: JobStore::new(&app.path().app_data_dir()?),
        downloader: Downloader::new(client, DEFAULT_CONCURRENCY),
        failures: Mutex::new(FailureLog::default()),
        control: Mutex::new(None),
        cancel: Arc::new(AtomicBool::new(false)),
        downloading: AtomicBool::new(false),
    });
    Ok(())
}

fn state<R: Runtime>(app: &AppHandle<R>) -> CommandResult<tauri::State<'_, PrepareState>> {
    app.try_state::<PrepareState>()
        .ok_or_else(|| CommandError::new("prepare_unavailable"))
}

/// A saved job, for the assistant's context.
pub fn job<R: Runtime>(app: &AppHandle<R>, id: &str) -> CommandResult<JobRecord> {
    state(app)?.store.get(id)
}

fn catalog<R: Runtime>(app: &AppHandle<R>) -> CommandResult<Arc<Catalog>> {
    app.try_state::<CatalogState>()
        .map(|c| c.catalog())
        .ok_or_else(|| CommandError::new("catalog_unavailable"))
}

fn car<R: Runtime>(app: &AppHandle<R>, id: &str) -> CommandResult<crate::garage::Car> {
    app.try_state::<Garage>()
        .ok_or_else(|| CommandError::new("garage_read_failed"))?
        .get(id)
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| CommandError::new("unknown").with("reason", e))?
}

fn throttled<T>(mut send: impl FnMut(T)) -> impl FnMut(T, bool) {
    let mut last: Option<Instant> = None;
    move |value, force| {
        let now = Instant::now();
        if force || last.is_none_or(|t| now.duration_since(t) >= PROGRESS_INTERVAL) {
            last = Some(now);
            send(value);
        }
    }
}

/// The goals that fit a car's unit, for the Goals step.
#[tauri::command]
#[specta::specta]
pub fn prepare_goals<R: Runtime>(app: AppHandle<R>, car_id: String) -> CommandResult<GoalsView> {
    let expert = crate::settings::expert(&app);
    let catalog = catalog(&app)?;
    Ok(goals_for(&catalog.content, &car(&app, &car_id)?, expert))
}

/// The recipe for a car and goals, for the Recipe step. Nothing is saved
/// and nothing is downloaded.
#[tauri::command]
#[specta::specta]
pub fn prepare_plan<R: Runtime>(
    app: AppHandle<R>,
    car_id: String,
    goals: Vec<Goal>,
) -> CommandResult<RecipeView> {
    let expert = crate::settings::expert(&app);
    let catalog = catalog(&app)?;
    let planned = plan_for(&catalog.content, &car(&app, &car_id)?, &goals, expert)?;
    Ok(recipe_view(&planned, &catalog.content))
}

/// Creates the job when the user presses Start.
#[tauri::command]
#[specta::specta]
pub fn prepare_start<R: Runtime>(
    app: AppHandle<R>,
    car_id: String,
    goals: Vec<Goal>,
) -> CommandResult<JobView> {
    let expert = crate::settings::expert(&app);
    let catalog = catalog(&app)?;
    let car = car(&app, &car_id)?;
    let planned = plan_for(&catalog.content, &car, &goals, expert)?;
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id,
        car.train,
        goals,
        expert,
        planned,
        &now(),
    );
    if record.plan.recipe.packages.is_empty() {
        // Region conversion alone: nothing to download or write.
        record.stage = PrepareStage::Steps;
    }
    state(&app)?.store.save(&mut record)?;
    Ok(record.view(&catalog.content))
}

#[tauri::command]
#[specta::specta]
pub fn prepare_get<R: Runtime>(app: AppHandle<R>, job_id: String) -> CommandResult<JobView> {
    let record = state(&app)?.store.get(&job_id)?;
    Ok(record.view(&catalog(&app)?.content))
}

/// Jobs newest first; all of them, or one car's history.
#[tauri::command]
#[specta::specta]
pub fn prepare_list<R: Runtime>(
    app: AppHandle<R>,
    car_id: Option<String>,
) -> CommandResult<Vec<JobView>> {
    let catalog = catalog(&app)?;
    Ok(state(&app)?
        .store
        .list()
        .into_iter()
        .filter(|j| car_id.as_ref().is_none_or(|c| &j.car_id == c))
        .map(|j| j.view(&catalog.content))
        .collect())
}

#[tauri::command]
#[specta::specta]
pub async fn prepare_delete<R: Runtime>(app: AppHandle<R>, job_id: String) -> CommandResult<()> {
    state(&app)?.store.delete(&job_id)?;
    if let Ok((root, _)) = cache::root(&app) {
        for dir in [STAGING_DIR, MANUAL_DIR] {
            let _ = std::fs::remove_dir_all(root.join(dir).join(&job_id));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum DownloadPhase {
    Queued,
    Connecting,
    Downloading,
    Paused,
    Retrying,
    Verifying,
    Done,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct DownloadEvent {
    pub package: String,
    pub file: String,
    pub phase: DownloadPhase,
    #[specta(type = specta_typescript::Number)]
    pub done: u64,
    #[specta(type = Option<specta_typescript::Number>)]
    pub total: Option<u64>,
}

fn phase(p: Phase) -> DownloadPhase {
    match p {
        Phase::Queued => DownloadPhase::Queued,
        Phase::Connecting => DownloadPhase::Connecting,
        Phase::Downloading => DownloadPhase::Downloading,
        Phase::Paused => DownloadPhase::Paused,
        Phase::Retrying { .. } => DownloadPhase::Retrying,
        Phase::Verifying => DownloadPhase::Verifying,
        Phase::Done => DownloadPhase::Done,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BrowserSource {
    pub source: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct PendingFile {
    pub package: String,
    pub file: String,
    #[specta(type = Option<specta_typescript::Number>)]
    pub size: Option<u64>,
    /// Pages for the browser-assisted import, best first.
    pub browser: Vec<BrowserSource>,
    /// Set when the file could not be fetched at all.
    pub error: Option<CommandError>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct DownloadSummary {
    pub job: JobView,
    pub pending: Vec<PendingFile>,
}

struct Running<'a>(&'a AtomicBool);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn advance_after_downloads(record: &mut JobRecord) {
    if record.stage == PrepareStage::Download && record.all_files_present() {
        record.stage = if record.plan.media.drives.is_empty() {
            PrepareStage::Steps
        } else {
            PrepareStage::Drives
        };
    }
}

/// Reuses cached files and downloads the rest, one file at a time. Files
/// that need the browser come back in `pending`; the wizard imports them
/// and calls [`prepare_refresh_files`].
#[tauri::command]
#[specta::specta]
pub async fn prepare_download<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    on_progress: Channel<DownloadEvent>,
) -> CommandResult<DownloadSummary> {
    let catalog = catalog(&app)?;
    let state = state(&app)?;
    state
        .downloading
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .map_err(|_| CommandError::new("prepare_busy"))?;
    let _running = Running(&state.downloading);
    let (root, _) = cache::root(&app)?;
    let cache_lock = app.state::<CacheLock>();

    let record = state.store.get(&job_id)?;
    let (present, missing) = {
        let _guard = cache_lock.lock();
        let (cache, _) = Cache::open(&root).map_err(|e| cache_error(&e))?;
        let failures = state.failures.lock().unwrap_or_else(|e| e.into_inner());
        check_cache(&record, &catalog.content, &cache, &failures)?
    };
    state.store.update(&job_id, |r| {
        for file in present {
            r.record_file(file);
        }
        advance_after_downloads(r);
        Ok(())
    })?;

    let control = Control::new();
    *state.control.lock().unwrap_or_else(|e| e.into_inner()) = Some(control.clone());
    let mut pending = Vec::new();
    for item in missing {
        let (tx, mut rx) = watch::channel(Progress::default());
        let channel = on_progress.clone();
        let (package, file) = (item.package.clone(), item.file.clone());
        let forward = tauri::async_runtime::spawn(async move {
            let mut send = throttled(|p: Progress| {
                let _ = channel.send(DownloadEvent {
                    package: package.clone(),
                    file: file.clone(),
                    phase: phase(p.phase),
                    done: p.done,
                    total: p.total,
                });
            });
            while rx.changed().await.is_ok() {
                let p = *rx.borrow();
                send(p, matches!(p.phase, Phase::Done | Phase::Verifying));
            }
        });
        let result = fetch(
            &state.downloader,
            &root,
            cache_lock.mutex(),
            &item,
            &state.failures,
            &control,
            &tx,
        )
        .await;
        drop(tx);
        let _ = forward.await;
        let browser = || {
            item.order
                .browser
                .iter()
                .map(|c| BrowserSource {
                    source: c.source.clone(),
                    url: c.url.clone(),
                })
                .collect()
        };
        match result {
            Fetched::Done(file) => {
                state.store.update(&job_id, |r| {
                    r.record_file(file);
                    advance_after_downloads(r);
                    Ok(())
                })?;
            }
            Fetched::NeedsBrowser => pending.push(PendingFile {
                package: item.package.clone(),
                file: item.file.clone(),
                size: item.size,
                browser: browser(),
                error: None,
            }),
            Fetched::Failed(error) if error.code == "download_cancelled" => return Err(error),
            Fetched::Failed(error) => pending.push(PendingFile {
                package: item.package.clone(),
                file: item.file.clone(),
                size: item.size,
                browser: browser(),
                error: Some(error),
            }),
        }
    }
    *state.control.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let record = state.store.get(&job_id)?;
    Ok(DownloadSummary {
        job: record.view(&catalog.content),
        pending,
    })
}

/// Stops the running download or staging step.
#[tauri::command]
#[specta::specta]
pub fn prepare_cancel<R: Runtime>(app: AppHandle<R>) -> CommandResult<()> {
    let state = state(&app)?;
    if let Some(control) = state
        .control
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        control.cancel();
    }
    state.cancel.store(true, Ordering::SeqCst);
    Ok(())
}

/// Records files that reached the cache another way, such as a browser import.
#[tauri::command]
#[specta::specta]
pub fn prepare_refresh_files<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
) -> CommandResult<JobView> {
    let catalog = catalog(&app)?;
    let state = state(&app)?;
    let (root, _) = cache::root(&app)?;
    let present = {
        let lock = app.state::<CacheLock>();
        let _guard = lock.lock();
        let (cache, _) = Cache::open(&root).map_err(|e| cache_error(&e))?;
        let record = state.store.get(&job_id)?;
        let failures = state.failures.lock().unwrap_or_else(|e| e.into_inner());
        check_cache(&record, &catalog.content, &cache, &failures)?.0
    };
    let (_, record) = state.store.update(&job_id, |r| {
        for file in present {
            r.record_file(file);
        }
        advance_after_downloads(r);
        Ok(())
    })?;
    Ok(record.view(&catalog.content))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct IdentityView {
    pub label: String,
    #[specta(type = specta_typescript::Number)]
    pub size: u64,
}

/// Reads the label and size of the volume on a drive that will be cleaned,
/// for the user to confirm.
#[tauri::command]
#[specta::specta]
pub async fn prepare_read_identity<R: Runtime>(
    app: AppHandle<R>,
    drive_id: String,
    on_progress: Channel<JobProgress>,
) -> CommandResult<IdentityView> {
    let _exclusive = Exclusive::take(&app)?;
    let drive = find_target(&drive_id)?;
    let job = Job {
        target: Target::of(&drive),
        operation: Operation::ReadIdentity,
        staging: PathBuf::new(),
        manifest: Manifest::default(),
    };
    let identity = run_job(job, on_progress)
        .await?
        .identity
        .ok_or_else(|| CommandError::new("prepare_no_volume"))?;
    Ok(IdentityView {
        label: identity.label,
        size: identity.size,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct StageProgress {
    #[specta(type = specta_typescript::Number)]
    pub done: u64,
    #[specta(type = specta_typescript::Number)]
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct WriteRequest {
    pub capacity_check: bool,
    /// For clean-mode drives: the volume the user confirmed.
    pub identity: Option<IdentityView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct WriteResult {
    pub job: JobView,
    pub result: JobResult,
    pub verified: bool,
}

async fn stage_for<R: Runtime>(
    app: &AppHandle<R>,
    record: &JobRecord,
    index: usize,
    dir: PathBuf,
    on_stage: Channel<StageProgress>,
) -> CommandResult<Staged> {
    let catalog = catalog(app)?;
    let state = state(app)?;
    let planned = record
        .plan
        .media
        .drives
        .get(index)
        .cloned()
        .ok_or_else(|| CommandError::new("prepare_unknown_drive"))?;
    let (root, _) = cache::root(app)?;
    let cache = {
        let lock = app.state::<CacheLock>();
        let _guard = lock.lock();
        Cache::open(&root).map_err(|e| cache_error(&e))?.0
    };
    let kinds: Vec<(String, vagflash_core::compat::PackageKind)> = record
        .plan
        .recipe
        .packages
        .iter()
        .map(|p| (p.id.clone(), p.kind))
        .collect();
    let cancel = state.cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    blocking(move || {
        let mut send = throttled(|(done, total): (u64, u64)| {
            let _ = on_stage.send(StageProgress { done, total });
        });
        let kind_of = |id: &str| kinds.iter().find(|(p, _)| p == id).map(|(_, k)| *k);
        stage_drive(
            &planned,
            &kind_of,
            &catalog.content,
            &cache,
            &dir,
            &cancel,
            &mut |done, total| send((done, total), done >= total),
        )
    })
    .await
}

fn after_drive(record: &mut JobRecord, drive: DriveRecord) {
    record.record_drive(drive);
    if record.stage == PrepareStage::Drives && record.all_drives_done() {
        record.stage = PrepareStage::Steps;
    }
}

/// Builds the drive's files, then formats or cleans the drive, writes and
/// verifies them through the privileged writer.
#[tauri::command]
#[specta::specta]
pub async fn prepare_write_drive<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    index: u32,
    drive_id: String,
    request: WriteRequest,
    on_stage: Channel<StageProgress>,
    on_progress: Channel<JobProgress>,
) -> CommandResult<WriteResult> {
    let _exclusive = Exclusive::take(&app)?;
    let index = index as usize;
    let record = state(&app)?.store.get(&job_id)?;
    let planned = record
        .plan
        .media
        .drives
        .get(index)
        .cloned()
        .ok_or_else(|| CommandError::new("prepare_unknown_drive"))?;
    let drive = find_target(&drive_id)?;
    let (root, _) = cache::root(&app)?;
    let dir = root.join(STAGING_DIR).join(&job_id).join(index.to_string());
    let staged = stage_for(&app, &record, index, dir.clone(), on_stage).await?;
    let confirm = Confirm {
        capacity_check: request.capacity_check,
        identity: request.identity.map(|i| Identity {
            label: i.label,
            size: i.size,
        }),
    };
    let built = drive_job(JobInput {
        planned: &planned,
        drive: &drive,
        staged: &staged,
        confirm: &confirm,
        backup_markers: markers_of(&app),
        saved_backup: saved_backup_of(&app, &drive_id),
        volume_id: random_u32(),
    });
    let report = match built {
        Ok(job) => run_job(job, on_progress).await,
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_dir_all(&dir);
    let report = report?;
    let result = JobResult::of(&report);
    let verified = result.missing.is_empty() && result.mismatched.is_empty();
    let catalog = catalog(&app)?;
    let (_, record) = state(&app)?.store.update(&job_id, |r| {
        if verified {
            after_drive(
                r,
                DriveRecord {
                    index: index as u32,
                    label: planned
                        .label
                        .clone()
                        .or_else(|| confirm.identity.as_ref().map(|i| i.label.clone())),
                    size: Some(drive.size),
                    manual: false,
                    verified: true,
                    at: now(),
                },
            );
        }
        Ok(())
    })?;
    Ok(WriteResult {
        job: record.view(&catalog.content),
        result,
        verified,
    })
}

/// For drives VAG Flash cannot write itself (exFAT): builds the files in a
/// folder and shows it, so the user copies them to a drive they formatted.
#[tauri::command]
#[specta::specta]
pub async fn prepare_stage_manual<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    index: u32,
    on_stage: Channel<StageProgress>,
) -> CommandResult<String> {
    let record = state(&app)?.store.get(&job_id)?;
    let (root, _) = cache::root(&app)?;
    let dir = root.join(MANUAL_DIR).join(&job_id).join(index.to_string());
    let staged = stage_for(&app, &record, index as usize, dir, on_stage).await?;
    app.opener()
        .open_path(staged.dir.to_string_lossy(), None::<&str>)
        .map_err(|e| CommandError::new("prepare_reveal_failed").with("reason", e))?;
    Ok(staged.dir.to_string_lossy().into_owned())
}

#[tauri::command]
#[specta::specta]
pub fn prepare_confirm_manual<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    index: u32,
) -> CommandResult<JobView> {
    let catalog = catalog(&app)?;
    let (_, record) = state(&app)?.store.update(&job_id, |r| {
        let planned = r
            .plan
            .media
            .drives
            .get(index as usize)
            .ok_or_else(|| CommandError::new("prepare_unknown_drive"))?;
        let label = planned.label.clone();
        after_drive(
            r,
            DriveRecord {
                index,
                label,
                size: None,
                manual: true,
                verified: false,
                at: now(),
            },
        );
        Ok(())
    })?;
    if let Ok((root, _)) = cache::root(&app) {
        let _ =
            std::fs::remove_dir_all(root.join(MANUAL_DIR).join(&job_id).join(index.to_string()));
    }
    Ok(record.view(&catalog.content))
}

#[tauri::command]
#[specta::specta]
pub fn prepare_steps<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    language: GuideLanguage,
) -> CommandResult<Vec<StepView>> {
    let record = state(&app)?.store.get(&job_id)?;
    steps(&record, &catalog(&app)?.content, language)
}

#[tauri::command]
#[specta::specta]
pub fn prepare_set_step<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    key: String,
    done: bool,
) -> CommandResult<JobView> {
    let catalog = catalog(&app)?;
    let (_, record) = state(&app)?.store.update(&job_id, |r| {
        r.steps_done.retain(|k| k != &key);
        if done {
            r.steps_done.push(key);
        }
        Ok(())
    })?;
    Ok(record.view(&catalog.content))
}

/// Moves between the stages a job has reached, for the wizard's back and
/// next buttons. Finishing goes through [`prepare_finish`].
#[tauri::command]
#[specta::specta]
pub fn prepare_set_stage<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    stage: PrepareStage,
) -> CommandResult<JobView> {
    let catalog = catalog(&app)?;
    let (_, record) = state(&app)?.store.update(&job_id, |r| {
        let allowed = match stage {
            PrepareStage::Download => true,
            PrepareStage::Drives => r.all_files_present(),
            PrepareStage::Steps => r.all_files_present() && r.all_drives_done(),
            PrepareStage::Done => false,
        };
        if !allowed || r.outcome.is_some() {
            return Err(CommandError::new("prepare_stage_not_ready"));
        }
        r.stage = stage;
        Ok(())
    })?;
    Ok(record.view(&catalog.content))
}

#[tauri::command]
#[specta::specta]
pub fn prepare_finish<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    outcome: PrepareOutcome,
) -> CommandResult<JobView> {
    let catalog = catalog(&app)?;
    let (_, record) = state(&app)?.store.update(&job_id, |r| {
        r.finish(outcome, &now());
        Ok(())
    })?;
    Ok(record.view(&catalog.content))
}

/// The report text and issue URL; the UI shows the text before it opens the URL.
#[tauri::command]
#[specta::specta]
pub fn prepare_report<R: Runtime>(app: AppHandle<R>, job_id: String) -> CommandResult<ReportView> {
    let record = state(&app)?.store.get(&job_id)?;
    Ok(report(&record, &catalog(&app)?.content))
}
