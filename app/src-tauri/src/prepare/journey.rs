//! Each verified firmware medium belongs to one observation. The parent
//! records the confirmation before Garage or the next job is changed.
use serde::{Deserialize, Serialize};
use vagflash_catalog::Content;
use vagflash_core::{MuVersion, Train, compat::MediumRole};

use super::plan::{Goal, ReleaseView, plan_selected, route_for};
use super::record::{JobRecord, JobStore, PrepareOutcome, PrepareStage, now};
use crate::error::{CommandError, CommandResult};
use crate::garage::{Car, Garage};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Journey {
    pub initial_train: String,
    pub initial_mu: Option<String>,
    pub route: Vec<ReleaseView>,
    pub completed: Vec<String>,
    pub next: Option<String>,
    pub confirmed: bool,
    #[serde(default)]
    pub review: Vec<Goal>,
    pub map_id: Option<String>,
    #[serde(default)]
    pub attempts: Vec<(String, PrepareOutcome)>,
    #[serde(default)]
    pub failures: Vec<String>,
    part: Option<String>,
    revision: Option<String>,
    navigation: Option<bool>,
}

fn stale() -> CommandError {
    CommandError::new("firmware_job_changed")
}

impl Journey {
    pub fn start(content: &Content, car: &Car) -> CommandResult<Self> {
        let route = route_for(content, car);
        if route.is_empty() {
            return Err(stale());
        }
        Ok(Self {
            initial_train: car.train.clone(),
            initial_mu: car.mu_version.clone(),
            route,
            completed: vec![],
            next: None,
            confirmed: false,
            review: vec![],
            map_id: None,
            attempts: vec![],
            failures: vec![],
            part: car.hardware_part_number.clone(),
            revision: car.hardware_version.clone(),
            navigation: car.navigation,
        })
    }

    pub fn validate(&self, content: &Content, car: &Car) -> CommandResult<()> {
        let left = self.route.get(self.completed.len()..).ok_or_else(stale)?;
        if self.part != car.hardware_part_number
            || self.revision != car.hardware_version
            || self.navigation != car.navigation
            || !same_route(left, &route_for(content, car))
        {
            return Err(stale());
        }
        Ok(())
    }

    /// Two records of the same journey agree on this even when each kept
    /// its own attempts and failures.
    fn same_lineage(&self, other: &Self) -> bool {
        self.initial_train == other.initial_train
            && self.initial_mu == other.initial_mu
            && same_route(&self.route, &other.route)
            && self.completed == other.completed
            && self.review == other.review
            && self.map_id == other.map_id
            && self.part == other.part
            && self.revision == other.revision
            && self.navigation == other.navigation
    }
}

/// The steps agree on what gets installed. Sources, check dates, sizes and
/// warning texts are shown to the user but do not change a step, so a
/// catalog that only rechecked a source keeps the route valid.
fn same_route(a: &[ReleaseView], b: &[ReleaseView]) -> bool {
    let key = |r: &ReleaseView| {
        (
            r.train.to_ascii_uppercase(),
            r.mu.clone(),
            r.transition,
            r.conflict,
            r.digest.clone(),
            r.media.clone(),
            r.filesystem,
        )
    };
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| key(x) == key(y))
}

/// Whether a saved job is the child this confirmation would create. A crash
/// between saving the child and finishing the parent leaves both, with the
/// parent's failure list grown meanwhile; the retry must find the child, not
/// refuse it.
pub(super) fn same_child(existing: &JobRecord, wanted: &JobRecord) -> bool {
    existing.car_id == wanted.car_id
        && match (&existing.journey, &wanted.journey) {
            (Some(a), Some(b)) => a.same_lineage(b),
            _ => false,
        }
}

pub fn confirm(
    store: &JobStore,
    garage: &Garage,
    content: &Content,
    id: &str,
    car_id: &str,
    train: &str,
    mu: &str,
) -> CommandResult<JobRecord> {
    let observed = Train::parse(train)
        .map_err(|_| CommandError::new("installation_train"))?
        .to_string();
    let mu = MuVersion::parse(mu)
        .map_err(|_| CommandError::new("garage_invalid_mu_version"))?
        .to_string();
    let car = garage.get(car_id)?;
    let (_, parent) = store.update(id, |job| {
        if job.car_id != car.id
            || job.stage != PrepareStage::Steps
            || job.outcome.is_some()
            || !job.all_files_present()
            || !job.all_drives_done()
            || !job.plan.media.drives.iter().enumerate().any(|(index, d)| {
                d.roles.contains(&MediumRole::Firmware)
                    && job
                        .drives
                        .iter()
                        .any(|r| r.index as usize == index && r.verified && !r.manual)
            })
        {
            return Err(CommandError::new("prepare_stage_not_ready"));
        }
        let confirmed = job.journey.as_ref().is_some_and(|j| j.confirmed);
        let mut before = car.clone();
        if confirmed
            && car.train.eq_ignore_ascii_case(&observed)
            && car.mu_version.as_ref() == Some(&mu)
        {
            before.train.clone_from(&job.train_before);
            before.mu_version.clone_from(&job.mu_before);
        }
        // Once confirmed, the unit already runs the new firmware: a Garage
        // edit or catalog update made since must not block recording it.
        if !confirmed {
            job.validate_recipe(content, &before)?;
        }
        if observed.eq_ignore_ascii_case(&before.train) {
            return Err(CommandError::new("installation_unchanged"));
        }
        if !job.firmware_target()?.eq_ignore_ascii_case(&observed) {
            return Err(CommandError::new("installation_train"));
        }
        if job.journey.is_none() {
            job.journey = Some(Journey::start(content, &before)?);
        }
        let journey = job.journey.as_mut().ok_or_else(stale)?;
        let expected = journey
            .route
            .get(journey.completed.len())
            .ok_or_else(stale)?;
        if !expected.train.eq_ignore_ascii_case(&observed)
            || expected
                .mu
                .as_deref()
                .and_then(|s| MuVersion::parse(s).ok())
                .map(|m| m.to_string())
                .as_ref()
                != Some(&mu)
        {
            return Err(CommandError::new("installation_mu"));
        }
        journey.confirmed = true;
        if journey.completed.len() + 1 < journey.route.len() && journey.next.is_none() {
            journey.next = Some(uuid::Uuid::new_v4().to_string());
        }
        Ok(())
    })?;
    let installed = garage.record_installation(&car, observed, mu)?;
    let mut journey = parent.journey.clone().ok_or_else(stale)?;
    journey.completed.push(parent.id.clone());
    let child = journey
        .next
        .take()
        .map(|next| next_stage(store, content, &parent, &installed, journey, next))
        .transpose();
    // The installation is recorded either way. When the next stage cannot be
    // planned any more, the user starts it again from the goals.
    let (_, finished) = store.update(id, |job| {
        job.finish(PrepareOutcome::Success, &now());
        Ok(())
    })?;
    Ok(child?.unwrap_or(finished))
}

fn next_stage(
    store: &JobStore,
    content: &Content,
    parent: &JobRecord,
    installed: &Car,
    mut journey: Journey,
    id: String,
) -> CommandResult<JobRecord> {
    // Saved before a crash: keep it even if the car or catalog changed since.
    if let Ok(existing) = store.get(&id)
        && existing.car_id == installed.id
        && existing
            .journey
            .as_ref()
            .is_some_and(|j| j.same_lineage(&journey))
    {
        return Ok(existing);
    }
    journey.confirmed = false;
    // Each stage keeps its own history; the parent's stays with the parent.
    journey.attempts.clear();
    journey.failures.clear();
    journey.validate(content, installed)?;
    let goals = vec![Goal::Firmware];
    let plan = plan_selected(content, installed, &goals, parent.expert, None)?;
    let mut job = JobRecord::new(
        id,
        installed.id.clone(),
        installed.train.clone(),
        goals,
        parent.expert,
        plan,
        &now(),
    );
    job.mu_before.clone_from(&installed.mu_version);
    job.journey = Some(journey);
    store.create_once(job)
}

pub fn retry(job: &mut JobRecord, content: &Content, car: &Car) -> CommandResult<()> {
    job.validate_recipe(content, car)?;
    let Some(outcome @ (PrepareOutcome::Cancelled | PrepareOutcome::Failed)) = job.outcome else {
        return Err(stale());
    };
    let journey = job
        .journey
        .as_mut()
        .filter(|j| !j.confirmed)
        .ok_or_else(stale)?;
    journey
        .attempts
        .push((job.finished.take().unwrap_or_default(), outcome));
    job.outcome = None;
    job.steps_done.clear();
    job.stage = if job.all_drives_done()
        && job.drives.iter().all(|d| d.verified)
        && job.all_files_present()
    {
        PrepareStage::Steps
    } else {
        PrepareStage::Download
    };
    Ok(())
}
