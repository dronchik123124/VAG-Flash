//! One prepare job per file, `jobs/<job id>.json` in the app data dir. The
//! wizard saves after every stage, and the same files are the job history.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use vagflash_catalog::Content;

use super::plan::{Goal, Planned, RecipeView, recipe_view};
use crate::error::{CommandError, CommandResult};
use crate::garage::write_atomic;

pub const JOBS_DIR: &str = "jobs";
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum PrepareStage {
    Download,
    Drives,
    Steps,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum PrepareOutcome {
    Success,
    Failed,
    Cancelled,
}

/// A package file once it is in the cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct FileRecord {
    pub package: String,
    pub name: String,
    #[specta(type = specta_typescript::Number)]
    pub size: u64,
    pub sha256: String,
    /// The SHA-256 matched the catalog.
    pub verified: bool,
}

/// A planned drive once it is written. Never a serial number or device path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct DriveRecord {
    pub index: u32,
    pub label: Option<String>,
    /// Bytes of the whole drive; unknown for drives the user prepared.
    #[specta(type = Option<specta_typescript::Number>)]
    pub size: Option<u64>,
    /// Prepared by the user from the staged files, not written by VAG Flash.
    pub manual: bool,
    /// Read back and compared with the staged files.
    pub verified: bool,
    /// RFC 3339, UTC.
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobRecord {
    pub schema_version: u32,
    /// UUID v4.
    pub id: String,
    pub car_id: String,
    pub train_before: String,
    #[serde(default)]
    pub journey: Option<super::journey::Journey>,
    #[serde(default)]
    pub mu_before: Option<String>,
    /// Archive digest and extracted bytes, separate from the original catalog plan.
    #[serde(default)]
    pub firmware_inspection: Option<(String, u64)>,
    pub goals: Vec<Goal>,
    pub expert: bool,
    pub stage: PrepareStage,
    pub plan: Planned,
    #[serde(default)]
    pub logo_files: Option<Vec<String>>,
    #[serde(default)]
    pub files: Vec<FileRecord>,
    #[serde(default)]
    pub drives: Vec<DriveRecord>,
    /// Keys of ticked steps, `procedure/part/step`.
    #[serde(default)]
    pub steps_done: Vec<String>,
    pub app_version: String,
    /// RFC 3339, UTC.
    pub created: String,
    pub updated: String,
    #[serde(default)]
    pub finished: Option<String>,
    #[serde(default)]
    pub outcome: Option<PrepareOutcome>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct JobView {
    #[specta(type = Option<specta_typescript::Number>)]
    pub unpacked: Option<u64>,
    pub journey: Option<super::journey::Journey>,
    pub id: String,
    pub car_id: String,
    pub train_before: String,
    pub goals: Vec<Goal>,
    pub expert: bool,
    pub stage: PrepareStage,
    pub recipe: RecipeView,
    pub logo_files: Option<Vec<String>>,
    pub files: Vec<FileRecord>,
    pub drives: Vec<DriveRecord>,
    pub steps_done: Vec<String>,
    pub created: String,
    pub updated: String,
    pub finished: Option<String>,
    pub outcome: Option<PrepareOutcome>,
}

/// Jobs saved before the catalog pinned a checksum or a size lack them. A
/// missing value takes the catalog's; a different one is a real change.
/// Recorded files are checked against the new checksums separately, and
/// staging measures the real bytes, so an older size estimate is harmless.
fn same_plan(saved: &Planned, fresh: &Planned) -> bool {
    let mut old = saved.clone();
    if old.recipe.packages.len() == fresh.recipe.packages.len() {
        for (package, current) in old.recipe.packages.iter_mut().zip(&fresh.recipe.packages) {
            if package.files.len() != current.files.len() {
                continue;
            }
            for (file, now) in package.files.iter_mut().zip(&current.files) {
                if file.name == now.name {
                    if file.sha256.is_none() {
                        file.sha256.clone_from(&now.sha256);
                    }
                    file.size = file.size.or(now.size);
                }
            }
        }
    }
    if old.media.drives.len() == fresh.media.drives.len() {
        for (drive, current) in old.media.drives.iter_mut().zip(&fresh.media.drives) {
            // Labels went from VAGFIX_* to VFLASH_* on 2026-12-18. The unit
            // ignores the label, so a job planned before keeps its own.
            if drive.label.is_some() && current.label.is_some() {
                drive.label.clone_from(&current.label);
            }
            if drive.files.len() != current.files.len() {
                continue;
            }
            for (file, now) in drive.files.iter_mut().zip(&current.files) {
                if file.package == now.package && file.name == now.name {
                    file.size = file.size.or(now.size);
                }
            }
            if !drive.sizes_complete {
                drive.content_size = current.content_size;
                drive.required_size = current.required_size;
                drive.sizes_complete = current.sizes_complete;
            }
        }
    }
    old.recipe.target_build == fresh.recipe.target_build
        && old.recipe.firmware_path == fresh.recipe.firmware_path
        && old.recipe.packages == fresh.recipe.packages
        && old.media == fresh.media
}

pub(super) fn firmware_space(bytes: u64) -> u64 {
    bytes.saturating_add(bytes.div_ceil(10))
}

impl JobRecord {
    pub fn has_firmware(&self) -> bool {
        self.goals.contains(&Goal::Firmware)
            || self
                .plan
                .recipe
                .packages
                .iter()
                .any(|p| p.kind == vagflash_core::compat::PackageKind::Firmware)
    }

    pub fn validate_recipe(
        &self,
        content: &Content,
        car: &crate::garage::Car,
    ) -> CommandResult<()> {
        let stale = || CommandError::new("firmware_job_changed");
        if self.car_id != car.id
            || self.train_before != car.train
            || self.mu_before != car.mu_version
        {
            return Err(stale());
        }
        if let Some(journey) = &self.journey {
            journey.validate(content, car)?;
        }
        // A newer map or toolbox release took the package's place. That is not
        // the user's mistake, and only a new job can fetch the newer files.
        if !self.plan.recipe.packages.iter().all(|p| {
            content
                .packages
                .iter()
                .any(|c| c.id == p.id && c.version == p.version)
        }) {
            return Err(CommandError::new("prepare_package_replaced"));
        }
        let picks: Vec<String> = self
            .plan
            .recipe
            .packages
            .iter()
            .filter(|p| p.kind == vagflash_core::compat::PackageKind::Maps)
            .map(|p| p.id.clone())
            .collect();
        if self.files.iter().any(|f| {
            self.catalog_digest(content, &f.package, &f.name)
                .is_some_and(|digest| !digest.eq_ignore_ascii_case(&f.sha256))
        }) {
            // The file this job holds, and may already have written, is no
            // longer the one the catalog vouches for.
            return Err(stale());
        }
        let fresh = super::plan::plan_selected(content, car, &self.goals, self.expert, &picks)?;
        if !same_plan(&self.plan, &fresh) {
            return Err(stale());
        }
        Ok(())
    }

    /// The cards are written and only the steps in the car are left. They come
    /// from the saved plan, so a catalog update or an edit in Garage must not
    /// lock the user out half way. Firmware stays strict: its next stage is
    /// planned from what the unit runs now.
    pub fn follows_saved_plan(&self) -> bool {
        matches!(self.stage, PrepareStage::Steps | PrepareStage::Done) && !self.has_firmware()
    }

    /// The SHA-256 the catalog now states for a file of this job, if any.
    fn catalog_digest<'a>(
        &self,
        content: &'a Content,
        package: &str,
        name: &str,
    ) -> Option<&'a str> {
        let entry = content.packages.iter().find(|p| p.id == package)?;
        if entry.kind == vagflash_catalog::types::PackageKind::Firmware
            && entry.version == vagflash_core::compat::IMPORT_VERSION
        {
            return super::stage::firmware_digest(content, &self.firmware_target().ok()?);
        }
        entry
            .files
            .iter()
            .find(|f| f.name == name)?
            .sha256
            .as_deref()
    }

    pub fn firmware_target(&self) -> CommandResult<String> {
        let train = vagflash_core::Train::parse(&self.train_before)
            .map_err(|_| CommandError::new("firmware_job_changed"))?;
        let build = self
            .plan
            .recipe
            .target_build
            .as_ref()
            .ok_or_else(|| CommandError::new("firmware_job_changed"))?;
        Ok(format!("{}_{build}", train.base()))
    }

    pub fn cache_name(&self, package: &str, file: &str) -> String {
        if (package == super::radio::AUDI_PACKAGE && file == super::radio::DATABASE)
            || self.plan.recipe.packages.iter().any(|p| {
                p.id == package
                    && ((p.kind == vagflash_core::compat::PackageKind::Firmware
                        && p.version == vagflash_core::compat::IMPORT_VERSION)
                        || (p.kind == vagflash_core::compat::PackageKind::Logos
                            && p.version == "local"))
            })
        {
            format!("{}-{file}", self.id)
        } else {
            file.to_owned()
        }
    }

    pub fn new(
        id: String,
        car_id: String,
        train: String,
        goals: Vec<Goal>,
        expert: bool,
        plan: Planned,
        now: &str,
    ) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id,
            car_id,
            train_before: train,
            journey: None,
            mu_before: None,
            firmware_inspection: None,
            goals,
            expert,
            stage: PrepareStage::Download,
            plan,
            logo_files: None,
            files: Vec::new(),
            drives: Vec::new(),
            steps_done: Vec::new(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            created: now.to_owned(),
            updated: now.to_owned(),
            finished: None,
            outcome: None,
        }
    }

    pub fn view(&self, content: &Content) -> JobView {
        let mut recipe = recipe_view(&self.plan, content, &self.train_before);
        if let Some((digest, bytes)) = &self.firmware_inspection {
            for drive in &mut recipe.drives {
                if drive
                    .roles
                    .contains(&vagflash_catalog::types::MediumRole::Firmware)
                    && self
                        .files
                        .iter()
                        .any(|f| drive.packages.contains(&f.package) && f.sha256 == *digest)
                {
                    drive.required_size = drive.required_size.max(firmware_space(*bytes));
                    drive.sizes_complete = true;
                }
            }
        }
        JobView {
            unpacked: self
                .firmware_inspection
                .as_ref()
                .filter(|(digest, _)| self.files.iter().any(|f| f.sha256 == *digest))
                .map(|(_, bytes)| *bytes),
            journey: self.journey.clone(),
            id: self.id.clone(),
            car_id: self.car_id.clone(),
            train_before: self.train_before.clone(),
            goals: self.goals.clone(),
            expert: self.expert,
            stage: self.stage,
            logo_files: self.logo_files.clone(),
            recipe,
            files: self.files.clone(),
            drives: self.drives.clone(),
            steps_done: self.steps_done.clone(),
            created: self.created.clone(),
            updated: self.updated.clone(),
            finished: self.finished.clone(),
            outcome: self.outcome,
        }
    }

    /// Every package file of the recipe, in recipe order.
    pub fn wanted_files(&self) -> impl Iterator<Item = (&str, &str)> {
        self.plan.recipe.packages.iter().flat_map(|p| {
            p.files
                .iter()
                .map(move |f| (p.id.as_str(), f.name.as_str()))
        })
    }

    pub fn has_file(&self, package: &str, name: &str) -> bool {
        self.files
            .iter()
            .any(|f| f.package == package && f.name == name)
    }

    pub fn record_file(&mut self, file: FileRecord) {
        self.files
            .retain(|f| !(f.package == file.package && f.name == file.name));
        self.files.push(file);
    }

    pub fn select_logos(&mut self, content: &Content, mut files: Vec<String>) -> CommandResult<()> {
        let is_manual = |id: &String| {
            content
                .packages
                .iter()
                .any(|p| p.id == *id && p.logo_pack.is_some())
        };
        let media = &self.plan.media.drives;
        if files.is_empty()
            || self.stage != PrepareStage::Drives
            || !self.goals.contains(&Goal::Logos)
            || !media.iter().any(|d| d.packages.iter().any(is_manual))
        {
            return Err(CommandError::new("logos_empty"));
        }
        files.sort_unstable();
        files.dedup();
        if self.logo_files.as_ref() != Some(&files) {
            self.drives.retain(|d| {
                media
                    .get(d.index as usize)
                    .is_some_and(|drive| !drive.packages.iter().any(is_manual))
            });
            self.logo_files = Some(files);
        }
        Ok(())
    }

    /// A drive lost or damaged after the last write can be written again
    /// until the user confirms the installation it was made for.
    pub fn drives_writable(&self) -> bool {
        self.outcome.is_none()
            && match self.stage {
                PrepareStage::Drives => true,
                PrepareStage::Steps => !self.journey.as_ref().is_some_and(|j| j.confirmed),
                PrepareStage::Download | PrepareStage::Done => false,
            }
    }

    /// Records a drive the writer finished. The job is read again after the
    /// write, so a stage change or a new plan saved meanwhile wins and the
    /// drive is not counted for a job it was not written for.
    pub fn accept_drive(&mut self, written_for: &Planned, drive: DriveRecord) -> CommandResult<()> {
        if !self.drives_writable() || self.plan != *written_for {
            return Err(CommandError::new("prepare_stage_changed"));
        }
        self.record_drive(drive);
        if self.all_drives_done() {
            self.stage = PrepareStage::Steps;
        }
        Ok(())
    }

    /// Drops the record of a drive that is about to be written again, so a
    /// failed rewrite does not leave the earlier card counted as done.
    pub fn forget_drive(&mut self, written_for: &Planned, index: usize) -> CommandResult<()> {
        if !self.drives_writable() || self.plan != *written_for {
            return Err(CommandError::new("prepare_stage_changed"));
        }
        self.drives.retain(|d| d.index as usize != index);
        if !self.all_drives_done() {
            self.stage = PrepareStage::Drives;
        }
        Ok(())
    }

    pub fn record_drive(&mut self, drive: DriveRecord) {
        self.drives.retain(|d| d.index != drive.index);
        self.drives.push(drive);
        self.drives.sort_by_key(|d| d.index);
    }

    pub fn all_files_present(&self) -> bool {
        self.wanted_files().all(|(p, n)| self.has_file(p, n))
    }

    pub fn all_drives_done(&self) -> bool {
        (0..self.plan.media.drives.len()).all(|i| self.drives.iter().any(|d| d.index as usize == i))
    }

    pub fn finish(&mut self, outcome: PrepareOutcome, now: &str) {
        self.outcome = Some(outcome);
        self.finished = Some(now.to_owned());
        self.stage = PrepareStage::Done;
    }
}

pub fn now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn valid_id(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok()
}

/// Brings an older file up to date; files from a newer app are refused so
/// they are never overwritten with less data.
pub fn migrate(value: Value) -> CommandResult<JobRecord> {
    let version = value
        .get("schema_version")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if version > u64::from(SCHEMA_VERSION) || version == 0 {
        return Err(CommandError::new("job_unknown_version").with("version", version));
    }
    serde_json::from_value(value)
        .map_err(|e| CommandError::new("job_read_failed").with("reason", e))
}

pub struct JobStore {
    dir: PathBuf,
    lock: Mutex<()>,
}

impl JobStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join(JOBS_DIR),
            lock: Mutex::new(()),
        }
    }

    fn path(&self, id: &str) -> CommandResult<PathBuf> {
        if !valid_id(id) {
            return Err(CommandError::new("job_not_found"));
        }
        Ok(self.dir.join(format!("{id}.json")))
    }

    fn read(path: &Path) -> CommandResult<JobRecord> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                CommandError::new("job_not_found")
            } else {
                CommandError::new("job_read_failed").with("reason", e)
            }
        })?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| CommandError::new("job_read_failed").with("reason", e))?;
        migrate(value)
    }

    pub fn get(&self, id: &str) -> CommandResult<JobRecord> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        Self::read(&self.path(id)?)
    }

    pub(super) fn create_once(&self, mut job: JobRecord) -> CommandResult<JobRecord> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.path(&job.id)?;
        if path.exists() {
            let existing = Self::read(&path)?;
            if !super::journey::same_child(&existing, &job) {
                return Err(CommandError::new("firmware_job_changed"));
            }
            return Ok(existing);
        }
        self.save_locked(&mut job)?;
        Ok(job)
    }

    pub fn save(&self, record: &mut JobRecord) -> CommandResult<()> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.save_locked(record)
    }

    fn save_locked(&self, record: &mut JobRecord) -> CommandResult<()> {
        record.schema_version = SCHEMA_VERSION;
        record.updated = now();
        let mut bytes = serde_json::to_vec_pretty(record)
            .map_err(|e| CommandError::new("job_save_failed").with("reason", e))?;
        bytes.push(b'\n');
        write_atomic(&self.path(&record.id)?, &bytes)
            .map_err(|e| CommandError::new("job_save_failed").with("reason", e))
    }

    /// Read, change and save one job without another command interleaving.
    pub fn update<T>(
        &self,
        id: &str,
        f: impl FnOnce(&mut JobRecord) -> CommandResult<T>,
    ) -> CommandResult<(T, JobRecord)> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut record = Self::read(&self.path(id)?)?;
        let out = f(&mut record)?;
        self.save_locked(&mut record)?;
        Ok((out, record))
    }

    /// Newest first. Files that cannot be read are skipped, not fatal: one
    /// damaged job must not hide the others.
    pub fn list(&self) -> Vec<JobRecord> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut jobs: Vec<JobRecord> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .filter_map(|p| match Self::read(&p) {
                Ok(job) => Some(job),
                Err(e) => {
                    tracing::warn!(path = %p.display(), code = %e.code, "skipping job file");
                    None
                }
            })
            .collect();
        jobs.sort_by(|a, b| b.created.cmp(&a.created));
        jobs
    }

    pub fn delete(&self, id: &str) -> CommandResult<()> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        match std::fs::remove_file(self.path(id)?) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(CommandError::new("job_save_failed").with("reason", e)),
        }
    }
}
