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
use super::plan::{Goal, GoalsView, RecipeView, goals_for, recipe_view};
use super::record::{DriveRecord, JobRecord, JobStore, JobView, PrepareOutcome, PrepareStage, now};
use super::report::{ReportView, report};
use super::stage::{Confirm, JobInput, Staged, drive_job, stage_drive};
use super::steps::{GuideLanguage, StepView, steps};
use crate::cache::{self, CacheLock, cache_error};
use crate::catalog::CatalogState;
use crate::drives::{
    ConfirmedDrive, Exclusive, JobProgress, JobResult, find_target, markers_of, random_u32,
    run_job, saved_backup_of,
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
    manage(app, &app.path().app_data_dir()?)
}

pub(crate) fn manage<R: Runtime>(
    app: &AppHandle<R>,
    data_dir: &std::path::Path,
) -> tauri::Result<()> {
    let client = vagflash_fetch::client().map_err(std::io::Error::other)?;
    app.manage(PrepareState {
        store: JobStore::new(data_dir),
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

pub(crate) fn save_inspection<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    digest: String,
    bytes: u64,
) -> CommandResult<()> {
    state(app)?.store.update(id, |r| {
        if r.stage != PrepareStage::Download || r.outcome.is_some() {
            return Err(CommandError::new("prepare_stage_not_ready"));
        }
        r.firmware_inspection = Some((digest, bytes));
        Ok(())
    })?;
    Ok(())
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
    picks: Vec<String>,
) -> CommandResult<RecipeView> {
    let expert = crate::settings::expert(&app);
    let catalog = catalog(&app)?;
    let car = car(&app, &car_id)?;
    let mut planned = super::plan::plan_selected(&catalog.content, &car, &goals, expert, &picks)?;
    if goals.contains(&Goal::Firmware) && goals.len() > 1 {
        planned = super::plan::plan_for(&catalog.content, &car, &[Goal::Firmware], expert)?;
    }
    Ok(recipe_view(&planned, &catalog.content, &car.train))
}

/// Creates the job when the user presses Start.
#[tauri::command]
#[specta::specta]
pub fn prepare_start<R: Runtime>(
    app: AppHandle<R>,
    car_id: String,
    goals: Vec<Goal>,
    picks: Vec<String>,
    seen: RecipeView,
) -> CommandResult<JobView> {
    let expert = crate::settings::expert(&app);
    let catalog = catalog(&app)?;
    let car = car(&app, &car_id)?;
    let mut record = start_record(&catalog.content, &car, goals, expert, &picks, &seen)?;
    state(&app)?.store.save(&mut record)?;
    Ok(record.view(&catalog.content))
}

/// The job for the recipe the user agreed to. The car may have been edited
/// in Garage since the Recipe step; a different recipe is refused rather
/// than started under the old one's name.
pub fn start_record(
    content: &vagflash_catalog::Content,
    car: &crate::garage::Car,
    goals: Vec<Goal>,
    expert: bool,
    picks: &[String],
    seen: &RecipeView,
) -> CommandResult<JobRecord> {
    let mut planned = super::plan::plan_selected(content, car, &goals, expert, picks)?;
    if goals.contains(&Goal::Firmware) && goals.len() > 1 {
        planned = super::plan::plan_for(content, car, &[Goal::Firmware], expert)?;
    }
    if recipe_view(&planned, content, &car.train) != *seen {
        return Err(CommandError::new("recipe_changed"));
    }
    let mut goals = goals;
    let mut review = Vec::new();
    if goals.contains(&Goal::Firmware) {
        review.extend(goals.iter().copied().filter(|g| *g != Goal::Firmware));
        goals = vec![Goal::Firmware];
    }
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id.clone(),
        car.train.clone(),
        goals,
        expert,
        planned,
        &now(),
    );
    if record.has_firmware() {
        let mut journey = super::journey::Journey::start(content, car)?;
        journey.review = review;
        journey.map_id = picks
            .iter()
            .find(|id| {
                content
                    .packages
                    .iter()
                    .any(|p| &p.id == *id && p.kind == vagflash_catalog::types::PackageKind::Maps)
            })
            .cloned();
        record.journey = Some(journey);
    }
    record.mu_before.clone_from(&car.mu_version);
    if record.plan.recipe.packages.is_empty() {
        // Region conversion alone: nothing to download or write.
        record.stage = PrepareStage::Steps;
    }
    Ok(record)
}

#[tauri::command]
#[specta::specta]
pub fn prepare_get<R: Runtime>(app: AppHandle<R>, job_id: String) -> CommandResult<JobView> {
    let record = state(&app)?.store.get(&job_id)?;
    if record.outcome.is_none()
        && let Some(j) = record.journey.as_ref().filter(|j| j.confirmed)
    {
        let release = j
            .route
            .get(j.completed.len())
            .ok_or_else(|| CommandError::new("firmware_job_changed"))?;
        return prepare_install(
            app,
            job_id,
            record.car_id,
            release.train.clone(),
            release.mu.clone().unwrap_or_default(),
        );
    }
    if !record.follows_saved_plan() {
        validate_recipe(&app, &record)?;
    }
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
    // The card being written reads from this job's folders.
    let _exclusive = Exclusive::take(&app)?;
    if state(&app)?.downloading.load(Ordering::SeqCst) {
        return Err(CommandError::new("prepare_busy"));
    }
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
    pub source: String,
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

fn remember_failure<R: Runtime>(app: &AppHandle<R>, id: &str, code: &str) {
    if let Ok(state) = state(app) {
        let _ = state.store.update(id, |record| {
            let journey = record
                .journey
                .as_mut()
                .ok_or_else(|| CommandError::new("prepare_stage_not_ready"))?;
            if journey.failures.last().is_none_or(|last| last != code) {
                journey.failures.push(code.to_owned());
            }
            Ok(())
        });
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

async fn cached_files<R: Runtime>(
    app: &AppHandle<R>,
    record: &JobRecord,
    catalog: Arc<Catalog>,
) -> CommandResult<(Vec<super::record::FileRecord>, Vec<super::fetch::Missing>)> {
    let (root, _) = cache::root(app)?;
    let cache = {
        let lock = app.state::<CacheLock>();
        let _guard = lock.lock();
        let mut cache = Cache::open(&root).map_err(|e| cache_error(&e))?.0;
        super::fetch::reuse_firmware(&mut cache, record, &state(app)?.store.list());
        cache
    };
    let failures = state(app)?
        .failures
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let snapshot = record.clone();
    let cancel = state(app)?.cancel.clone();
    blocking(move || check_cache(&snapshot, &catalog.content, &cache, &failures, &cancel)).await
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
    if record.stage != PrepareStage::Download {
        return Err(CommandError::new("prepare_stage_not_ready"));
    }
    validate_recipe(&app, &record)?;
    let control = Control::new();
    *state.control.lock().unwrap_or_else(|e| e.into_inner()) = Some(control.clone());
    state.cancel.store(false, Ordering::SeqCst);
    let (present, missing) = cached_files(&app, &record, catalog.clone()).await?;
    state.store.update(&job_id, |r| {
        if r.stage != PrepareStage::Download {
            return Err(CommandError::new("prepare_stage_not_ready"));
        }
        r.files.retain(|file| {
            !record
                .wanted_files()
                .any(|(package, name)| file.package == package && file.name == name)
        });
        r.files.extend(present);
        advance_after_downloads(r);
        Ok(())
    })?;

    let mut pending = Vec::new();
    for mut item in missing {
        if control.cancelled() {
            return Err(CommandError::new("download_cancelled"));
        }
        if record.cache_name(&item.package, &item.file) != item.file {
            item.order.fetch.sort_by_key(|s| match s.source.as_str() {
                "mibsolution" => 0,
                "mibvault" => 1,
                _ => 2,
            });
            item.order
                .browser
                .sort_by_key(|s| s.source != "mibsolution");
        }
        let (tx, mut rx) = watch::channel(Progress::default());
        let channel = on_progress.clone();
        let (package, file) = (item.package.clone(), item.file.clone());
        let sources = item.order.fetch.clone();
        let forward = tauri::async_runtime::spawn(async move {
            let mut send = throttled(|p: Progress| {
                let _ = channel.send(DownloadEvent {
                    package: package.clone(),
                    file: file.clone(),
                    source: sources
                        .get(p.source_index)
                        .map(|s| s.source.clone())
                        .unwrap_or_default(),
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
        if control.cancelled() {
            return Err(CommandError::new("download_cancelled"));
        }
        let browser = || {
            item.order
                .browser
                .iter()
                .chain(&item.order.fetch)
                .map(|c| BrowserSource {
                    source: c.source.clone(),
                    url: c.url.clone(),
                })
                .collect()
        };
        if let Fetched::Failed(error) = &result {
            remember_failure(&app, &job_id, &error.code);
        }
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

#[tauri::command]
#[specta::specta]
pub fn prepare_pause<R: Runtime>(app: AppHandle<R>, paused: bool) -> CommandResult<()> {
    let state = state(&app)?;
    let guard = state.control.lock().unwrap_or_else(|e| e.into_inner());
    let control = guard
        .as_ref()
        .ok_or_else(|| CommandError::new("prepare_stage_not_ready"))?;
    if paused {
        control.pause()
    } else {
        control.resume()
    }
    Ok(())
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
pub async fn prepare_refresh_files<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
) -> CommandResult<JobView> {
    let catalog = catalog(&app)?;
    let state = state(&app)?;
    let record = state.store.get(&job_id)?;
    if record.stage != PrepareStage::Download {
        return Err(CommandError::new("prepare_stage_not_ready"));
    }
    validate_recipe(&app, &record)?;
    // A Cancel pressed on an earlier download must not stop this check; one
    // pressed while a download is still running is left for that download.
    if !state.downloading.load(Ordering::SeqCst) {
        state.cancel.store(false, Ordering::SeqCst);
    }
    let present = cached_files(&app, &record, catalog.clone()).await?.0;
    let (_, record) = state.store.update(&job_id, |r| {
        if r.stage != PrepareStage::Download {
            return Err(CommandError::new("prepare_stage_not_ready"));
        }
        r.files.retain(|file| {
            !record
                .wanted_files()
                .any(|(package, name)| file.package == package && file.name == name)
        });
        r.files.extend(present);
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
    drive: ConfirmedDrive,
    on_progress: Channel<JobProgress>,
) -> CommandResult<IdentityView> {
    let _exclusive = Exclusive::take(&app)?;
    let drive = find_target(&drive)?;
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
    /// For clean-mode drives: the user ticked that the card is backed up.
    /// Asked again on every write, so a resumed job cannot skip it.
    #[serde(default)]
    pub card_backup: bool,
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
    if !record.drives_writable() || !record.all_files_present() {
        return Err(CommandError::new("prepare_stage_not_ready"));
    }
    validate_recipe(app, record)?;
    if record.goals.contains(&Goal::Activation) {
        let train = vagflash_core::Train::parse(&record.train_before)
            .map_err(|_| CommandError::new("garage_invalid_train"))?;
        if !record.expert
            || !crate::settings::expert(app)
            || train.supplier() != vagflash_core::Supplier::Delphi
            || train.prefix().as_str() != "MST2"
        {
            return Err(CommandError::new("recipe_no_package").with("kind", "activation"));
        }
    }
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
    let record = record.clone();
    let cancel = state.cancel.clone();
    cancel.store(false, Ordering::SeqCst);
    blocking(move || {
        let mut send = throttled(|(done, total): (u64, u64)| {
            let _ = on_stage.send(StageProgress { done, total });
        });
        stage_drive(
            &planned,
            &record,
            &catalog.content,
            &cache,
            &dir,
            &cancel,
            &mut |done, total| send((done, total), done >= total),
        )
    })
    .await
}

/// Builds the drive's files, then formats or cleans the drive, writes and
/// verifies them through the privileged writer.
#[tauri::command]
#[specta::specta]
pub async fn prepare_write_drive<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    index: u32,
    drive: ConfirmedDrive,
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
    let drive_id = drive.id.clone();
    let drive = find_target(&drive)?;
    let (root, _) = cache::root(&app)?;
    let dir = root.join(STAGING_DIR).join(&job_id).join(index.to_string());
    let staged = stage_for(&app, &record, index, dir.clone(), on_stage).await?;
    validate_recipe(&app, &record)?;
    let confirm = Confirm {
        capacity_check: request.capacity_check,
        identity: request.identity.map(|i| Identity {
            label: i.label,
            size: i.size,
        }),
        card_backup: request.card_backup,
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
        Ok(job) => {
            // The card about to be written no longer holds what an earlier
            // write left there, so it must not count until this one verifies.
            state(&app)?
                .store
                .update(&job_id, |r| r.forget_drive(&record.plan, index))?;
            run_job(job, on_progress).await
        }
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_dir_all(&dir);
    let report = report.inspect_err(|error| {
        remember_failure(&app, &job_id, &error.code);
    })?;
    let result = JobResult::of(&report);
    let verified = super::stage::written_cleanly(&report);
    if !verified {
        remember_failure(&app, &job_id, "verify_failed");
    }
    let catalog = catalog(&app)?;
    let (_, record) = state(&app)?.store.update(&job_id, |r| {
        if verified {
            r.accept_drive(
                &record.plan,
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
            )?;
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
    let _exclusive = Exclusive::take(&app)?;
    let catalog = catalog(&app)?;
    let (_, record) = state(&app)?.store.update(&job_id, |r| {
        let planned = r
            .plan
            .media
            .drives
            .get(index as usize)
            .ok_or_else(|| CommandError::new("prepare_unknown_drive"))?;
        if super::plan::writable(planned) || !r.drives_writable() {
            return Err(CommandError::new("prepare_stage_not_ready"));
        }
        let label = planned.label.clone();
        let plan = r.plan.clone();
        r.accept_drive(
            &plan,
            DriveRecord {
                index,
                label,
                size: None,
                manual: true,
                verified: false,
                at: now(),
            },
        )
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
    if !record.follows_saved_plan() {
        validate_recipe(&app, &record)?;
    }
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
    // A drive being written belongs to the stage it started in.
    let _exclusive = Exclusive::take(&app)?;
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
pub fn prepare_retry<R: Runtime>(app: AppHandle<R>, job_id: String) -> CommandResult<JobView> {
    let _exclusive = Exclusive::take(&app)?;
    let catalog = catalog(&app)?;
    let (_, record) = state(&app)?.store.update(&job_id, |job| {
        super::journey::retry(job, &catalog.content, &car(&app, &job.car_id)?)
    })?;
    Ok(record.view(&catalog.content))
}

#[tauri::command]
#[specta::specta]
pub fn prepare_install<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    car_id: String,
    train: String,
    mu: String,
) -> CommandResult<JobView> {
    let _exclusive = Exclusive::take(&app)?;
    let catalog = catalog(&app)?;
    let result = super::journey::confirm(
        &state(&app)?.store,
        &app.state::<Garage>(),
        &catalog.content,
        &job_id,
        &car_id,
        &train,
        &mu,
    )
    .inspect_err(|error| remember_failure(&app, &job_id, &error.code))?;
    Ok(result.view(&catalog.content))
}

#[tauri::command]
#[specta::specta]
pub fn prepare_finish<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    outcome: PrepareOutcome,
) -> CommandResult<JobView> {
    let _exclusive = Exclusive::take(&app)?;
    let catalog = catalog(&app)?;
    let (_, record) = state(&app)?.store.update(&job_id, |r| {
        if r.outcome.is_some()
            || (r.has_firmware()
                && (outcome == PrepareOutcome::Success
                    || r.journey.as_ref().is_some_and(|j| j.confirmed)))
        {
            return Err(CommandError::new("prepare_stage_not_ready"));
        }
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

pub(crate) fn validate_recipe<R: Runtime>(
    app: &AppHandle<R>,
    record: &JobRecord,
) -> CommandResult<()> {
    let catalog = catalog(app)?;
    if record.outcome.is_none() && !record.plan.recipe.packages.is_empty() {
        record.validate_recipe(&catalog.content, &car(app, &record.car_id)?)?;
    }
    Ok(())
}

#[derive(Serialize, specta::Type)]
pub struct StationPreview {
    file: String,
    station: String,
    image: String,
}

#[tauri::command]
#[specta::specta]
pub async fn station_previews<R: Runtime>(app: AppHandle<R>) -> CommandResult<Vec<StationPreview>> {
    let (path, root) = station_pack(app).await?;
    blocking(move || preview_pack(&path, &root)).await
}

pub(super) async fn station_pack<R: Runtime>(
    app: AppHandle<R>,
) -> CommandResult<(PathBuf, PathBuf)> {
    use vagflash_fetch::order_sources;
    let catalog = catalog(&app)?;
    let pkg = catalog
        .content
        .packages
        .iter()
        .find(|p| {
            p.logo_pack.is_some()
                && p.files
                    .first()
                    .is_some_and(|f| f.unpack_root.as_deref() == Some("*"))
        })
        .ok_or_else(|| CommandError::new("logos_empty"))?;
    let file = &pkg.files[0];
    let state = state(&app)?;
    let (root, _) = cache::root(&app)?;
    let lock = app.state::<CacheLock>();
    let cached = {
        let _guard = lock.lock();
        let cache = Cache::open(&root).map_err(|e| cache_error(&e))?.0;
        cache.get(&pkg.id, &file.name).is_some_and(|e| {
            Some(&e.sha256) == file.sha256.as_ref()
                && e.verification != vagflash_fetch::Verification::Failed
                && vagflash_verify::package::sha256_file(
                    &cache.path_of(e),
                    &AtomicBool::new(false),
                    &mut |_| {},
                )
                .is_ok_and(|hash| hash == e.sha256)
        })
    };
    if !cached {
        state
            .downloading
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| CommandError::new("prepare_busy"))?;
        let _running = Running(&state.downloading);
        let item = super::fetch::Missing {
            package: pkg.id.clone(),
            file: file.name.clone(),
            size: file.size,
            sha256: file.sha256.clone(),
            expect: pkg.expect.clone(),
            identity: pkg.identity.clone(),
            order: order_sources(pkg, &catalog.content.sources, &FailureLog::default(), 0),
        };
        let (tx, _) = watch::channel(Progress::default());
        match fetch(
            &state.downloader,
            &root,
            lock.mutex(),
            &item,
            &state.failures,
            &Control::new(),
            &tx,
        )
        .await
        {
            Fetched::Done(_) => {}
            Fetched::Failed(e) => return Err(e),
            Fetched::NeedsBrowser => return Err(CommandError::new("logos_empty")),
        }
    }
    let path = {
        let _guard = lock.lock();
        let cache = Cache::open(&root).map_err(|e| cache_error(&e))?.0;
        cache.path_of(
            cache
                .get(&pkg.id, &file.name)
                .ok_or_else(|| CommandError::new("logos_empty"))?,
        )
    };
    Ok((path, root))
}

fn preview_pack(
    path: &std::path::Path,
    root: &std::path::Path,
) -> CommandResult<Vec<StationPreview>> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use vagflash_content::{logopack, station};
    use vagflash_verify::archive;
    let unpack = root.join(format!("preview-{}", uuid::Uuid::new_v4()));
    let result = (|| {
        let source =
            archive::ArchiveSource::detect(path).map_err(|e| CommandError::new(e.code()))?;
        archive::extract(&source, &unpack, &mut |_| {}, &AtomicBool::new(false))
            .map_err(|e| CommandError::new(e.code()))?;
        let dir = super::stage::unpack_root(&unpack, Some("*"))?;
        let pack = logopack::validate_source(&dir).map_err(|e| {
            CommandError::new(e.code())
                .with("first", e)
                .with("count", 1)
        })?;
        pack.images
            .into_iter()
            .map(|entry| {
                let bytes = std::fs::read(dir.join(logopack::LOGOS_DIR).join(&entry.file))
                    .map_err(|_| CommandError::new("logopack_io"))?;
                let png = station::prepare_logo(&bytes, station::LogoSize::Mib2, &entry.file)
                    .map_err(|e| CommandError::new(e.code()))?;
                Ok(StationPreview {
                    file: entry.file,
                    station: entry.station,
                    image: format!("data:image/png;base64,{}", STANDARD.encode(png)),
                })
            })
            .collect()
    })();
    let _ = std::fs::remove_dir_all(unpack);
    result
}

#[tauri::command]
#[specta::specta]
pub fn prepare_select_logos<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    files: Vec<String>,
) -> CommandResult<JobView> {
    let catalog = catalog(&app)?;
    let _exclusive = Exclusive::take(&app)?;
    let (_, record) = state(&app)?
        .store
        .update(&job_id, |r| r.select_logos(&catalog.content, files))?;
    Ok(record.view(&catalog.content))
}

#[tauri::command]
#[specta::specta]
pub async fn prepare_audi_database<R: Runtime>(
    app: AppHandle<R>,
    job_id: String,
    title: Option<String>,
) -> CommandResult<JobView> {
    use super::radio::{self, AUDI_PACKAGE, DATABASE};
    let _exclusive = Exclusive::take(&app)?;
    let catalog = catalog(&app)?;
    let record = job(&app, &job_id)?;
    let index = record
        .plan
        .media
        .drives
        .iter()
        .position(|d| d.packages.iter().any(|p| p == AUDI_PACKAGE))
        .ok_or_else(|| CommandError::new("prepare_unknown_drive"))?;
    if record.stage != PrepareStage::Drives || record.outcome.is_some() {
        return Err(CommandError::new("prepare_stage_not_ready"));
    }
    let (root, _) = cache::root(&app)?;
    blocking(move || {
        let file = if let Some(title) = title {
            let path = radio::choose(&app, title, "sqlite")?;
            let lock = app.state::<CacheLock>();
            let _guard = lock.lock();
            let mut cache = Cache::open(&root).map_err(|e| cache_error(&e))?.0;
            Some(radio::cache_audi_database(&mut cache, &record, &path)?)
        } else {
            None
        };
        let (_, updated) = state(&app)?.store.update(&job_id, |r| {
            if r.stage != PrepareStage::Drives || r.outcome.is_some() {
                return Err(CommandError::new("prepare_stage_not_ready"));
            }
            r.files
                .retain(|f| f.package != AUDI_PACKAGE || f.name != DATABASE);
            if let Some(file) = file {
                r.record_file(file);
            }
            r.drives.retain(|d| d.index as usize != index);
            Ok(())
        })?;
        Ok(updated.view(&catalog.content))
    })
    .await
}
