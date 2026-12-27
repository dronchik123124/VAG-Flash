//! From a saved car and the goals the user ticked to a recipe, its drives and
//! the procedures to show. The compatibility engine decides; this only
//! translates between the garage, the catalog and the engine.

use serde::{Deserialize, Serialize};
use vagflash_catalog::Content;
use vagflash_catalog::engine::{self, engine_catalog};
use vagflash_catalog::types::{
    AppliesTo, Citation, Date, Filesystem, MediumMode, MediumRole, Month, PackageKind,
    ProcedureGoal, ReleaseInfo, Severity, SourceKind, Text, TransitionStatus,
};
use vagflash_core::compat::{self, Reason, Recipe, Unit};
use vagflash_core::media_plan::{MediaPlan, PlannedDrive, media_plan_with_roots};
use vagflash_core::{HardwarePartNumber, MuVersion, Supplier, Train, pattern};

use crate::error::{CommandError, CommandResult};
use crate::garage::Car;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum Goal {
    Firmware,
    Toolbox,
    Maps,
    Poi,
    Logos,
    StationDatabase,
    Gracenote,
    /// A function-activation package, expert mode only.
    Activation,
    /// A procedure, not a package; expert mode only.
    RegionConversion,
}

impl Goal {
    fn package_kind(self) -> Option<compat::PackageKind> {
        Some(match self {
            Goal::Firmware => compat::PackageKind::Firmware,
            Goal::Toolbox => compat::PackageKind::Toolbox,
            Goal::Maps => compat::PackageKind::Maps,
            Goal::Poi => compat::PackageKind::Poi,
            Goal::Logos => compat::PackageKind::Logos,
            Goal::StationDatabase => compat::PackageKind::StationDatabase,
            Goal::Gracenote => compat::PackageKind::Gracenote,
            Goal::Activation => compat::PackageKind::Activation,
            Goal::RegionConversion => return None,
        })
    }
}

/// What the engine made of one request. Stored in the job so a later catalog
/// update does not change a job that is already half done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Planned {
    pub recipe: Recipe,
    pub media: MediaPlan,
    /// Recipe procedures plus procedures for goals that are not packages.
    pub procedures: Vec<String>,
}

pub fn unit_of(car: &Car) -> CommandResult<Unit> {
    let train = Train::parse(&car.train)
        .map_err(|e| CommandError::new("garage_invalid_train").with("reason", e.code()))?;
    let mu = car
        .mu_version
        .as_deref()
        .map(MuVersion::parse)
        .transpose()
        .map_err(|_| CommandError::new("garage_invalid_mu_version"))?;
    let hardware = car
        .hardware_part_number
        .as_deref()
        .map(HardwarePartNumber::parse)
        .transpose()
        .map_err(|_| CommandError::new("garage_invalid_hardware_part_number"))?;
    Ok(Unit {
        train,
        mu,
        hardware,
        hardware_version: car.hardware_version.clone(),
        navigation: car.navigation,
        brand: car.brand.map(engine::brand),
    })
}

fn unsupported(error: &compat::Unsupported) -> CommandError {
    let mut out = CommandError::new(format!("recipe_{}", error.code()));
    if let Ok(serde_json::Value::Object(fields)) = serde_json::to_value(error) {
        for (key, value) in fields {
            if key == "code" {
                continue;
            }
            let value = match value {
                serde_json::Value::String(s) => s,
                other => other.to_string(),
            };
            out = out.with(key, value);
        }
    }
    out
}

fn applies(applies_to: &AppliesTo, unit: &Unit) -> bool {
    let family = unit.train.family().id();
    let (base, full) = (unit.train.base(), unit.train.to_string());
    (applies_to.families.is_empty() || applies_to.families.iter().any(|f| f == family))
        && (applies_to.trains.is_empty()
            || applies_to
                .trains
                .iter()
                .any(|t| pattern::matches(t, &base) || pattern::matches(t, &full)))
        // A car saved without a brand sees brand-limited procedures, as the
        // engine does for known issues.
        && (applies_to.brands.is_empty()
            || unit.brand.is_none_or(|b| {
                applies_to.brands.iter().any(|a| engine::brand(*a) == b)
            }))
}

pub fn plan_for(
    content: &Content,
    car: &Car,
    goals: &[Goal],
    expert: bool,
) -> CommandResult<Planned> {
    plan_selected(content, car, goals, expert, &[])
}

/// `picks` are the packages the user chose where a unit has a choice, such as
/// a map region. The engine still checks that each one fits.
pub fn plan_selected(
    content: &Content,
    car: &Car,
    goals: &[Goal],
    expert: bool,
    picks: &[String],
) -> CommandResult<Planned> {
    if goals.is_empty() {
        return Err(CommandError::new("recipe_no_goals"));
    }
    let unit = unit_of(car)?;
    if unit.train.supplier() == Supplier::Delphi
        && vagflash_core::status::check_unit(&unit.train, unit.brand).is_err()
    {
        return Err(CommandError::new("recipe_supplier_not_supported").with("train", &car.train));
    }
    if goals.contains(&Goal::Activation) && unit.train.supplier() != Supplier::Delphi {
        return Err(CommandError::new("recipe_no_package").with("kind", "activation"));
    }
    if unit.train.supplier() == Supplier::Delphi
        && goals.iter().any(|g| {
            !matches!(
                g,
                Goal::Activation | Goal::Maps | Goal::Poi | Goal::Logos | Goal::StationDatabase
            )
        })
    {
        return Err(CommandError::new("recipe_no_package").with("kind", "firmware"));
    }
    let mut catalog = engine_catalog(content)
        .map_err(|e| CommandError::new("catalog_invalid").with("reason", e))?;
    let kinds: Vec<compat::PackageKind> = goals.iter().filter_map(|g| g.package_kind()).collect();
    for id in picks {
        let Some(kind) = catalog
            .packages
            .iter()
            .find(|p| &p.id == id)
            .map(|p| p.kind)
            .filter(|kind| kinds.contains(kind))
        else {
            return Err(CommandError::new("recipe_no_package").with("kind", id));
        };
        catalog.packages.retain(|p| p.kind != kind || &p.id == id);
    }
    let recipe = compat::plan(&unit, &kinds, &catalog, compat::Options { expert })
        .map_err(|e| unsupported(&e))?;

    let mut procedures = recipe.procedures.clone();
    if goals.contains(&Goal::RegionConversion) {
        if !expert {
            return Err(
                CommandError::new("recipe_needs_expert_mode").with("kind", "region_conversion")
            );
        }
        let found: Vec<&str> = content
            .procedures
            .iter()
            .filter(|p| p.goal == Some(ProcedureGoal::RegionConversion))
            .filter(|p| applies(&p.applies_to, &unit))
            .map(|p| p.id.as_str())
            .collect();
        if found.is_empty() {
            return Err(CommandError::new("recipe_no_procedure").with("kind", "region_conversion"));
        }
        procedures.extend(found.into_iter().map(str::to_owned));
    }
    let roots: Vec<_> = content
        .packages
        .iter()
        .filter(|p| {
            p.expect
                .iter()
                .any(|path| path.eq_ignore_ascii_case("metainfo2.txt"))
        })
        .map(|p| p.id.as_str())
        .collect();
    let media = media_plan_with_roots(&recipe, &catalog.procedures, &roots);
    Ok(Planned {
        recipe,
        media,
        procedures,
    })
}

/// The goals the Goals step offers for a car.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct GoalsView {
    pub cards: Vec<GoalCard>,
    /// The newest firmware this unit can take, as far as anyone knows.
    pub firmware: Option<FirmwareAnswer>,
    /// The highest build listed for the unit's branch, when that is another one.
    pub newest_listed: Option<ReleaseView>,
    /// The release the maps in the car come from, when the owner entered it.
    pub maps_installed: Option<InstalledMaps>,
    pub candidates: Vec<ReleaseView>,
    pub route: Vec<ReleaseView>,
    /// In install order.
    pub available: Vec<Goal>,
    /// Why nothing can be offered for this unit at all, for example an
    /// unsupported supplier.
    pub blocked: Option<CommandError>,
    pub alpine_firmware_unavailable: bool,
    pub maps: Vec<RecipePackageView>,
    pub delphi: bool,
    pub notice: Option<Text>,
}

const ALL_GOALS: [Goal; 9] = [
    Goal::Firmware,
    Goal::Toolbox,
    Goal::Maps,
    Goal::Poi,
    Goal::Logos,
    Goal::StationDatabase,
    Goal::Gracenote,
    Goal::Activation,
    Goal::RegionConversion,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum GoalState {
    Available,
    Update,
    Current,
    NeedMu,
    NeedPart,
    NeedRevision,
    NeedNavigation,
    /// The owner recorded that the unit has no factory navigation.
    NoNavigation,
    NeedBuild,
    Prerequisite,
    NoPackage,
    Incompatible,
    Conflict,
    UnknownTrain,
    NoPath,
    Series,
    Unconfirmed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct GoalCard {
    pub goal: Goal,
    pub state: GoalState,
    pub package: Option<RecipePackageView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ReleaseView {
    pub train: String,
    pub mu: Option<String>,
    pub sources: Vec<String>,
    pub checked: Option<String>,
    pub latest: bool,
    pub conflict: bool,
    pub size: Option<String>,
    pub transition: Option<TransitionStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<Text>,
    pub digest: Option<String>,
    pub checksum: bool,
    pub media: Option<String>,
    pub filesystem: Option<Filesystem>,
    /// Who stands behind each source; jobs saved before this field read it as empty.
    #[serde(default)]
    pub evidence: Vec<Evidence>,
}

/// What stands behind "this unit can take that firmware".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// The unit already runs it.
    Installed,
    /// Every step there is documented; the app can prepare it.
    Documented,
    /// Owners of the same unit report it; the app does not prepare it.
    Reported,
    /// A workshop bulletin covers it.
    Workshop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct FirmwareAnswer {
    pub confidence: Confidence,
    pub release: ReleaseView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct InstalledMaps {
    /// As the owner typed it.
    pub entered: String,
    pub version: Option<String>,
    /// For a version the catalog does not list, the last release before it.
    pub published: Option<Month>,
    pub exact: bool,
    pub label: Option<String>,
    /// As new as the maps the app offers.
    pub newest: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    Manufacturer,
    ThirdParty,
    OwnerReport,
    Unclassified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Evidence {
    pub url: String,
    pub kind: EvidenceKind,
}

fn page(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    rest.trim_end_matches('/').to_ascii_lowercase()
}

/// Classifies a page by the catalog source it was cited from, or else by the
/// most specific source whose address it sits under: mibvault.com is an
/// archive, while mibvault.com/wiki is community writing. A page under no
/// known source stays unclassified rather than being promoted to anything.
pub fn evidence_kind(content: &Content, citation: &Citation) -> EvidenceKind {
    let source = match &citation.source {
        Some(id) => content.sources.iter().find(|s| &s.id == id),
        None => {
            let cited = page(&citation.url);
            content
                .sources
                .iter()
                .filter(|s| {
                    let base = page(&s.url);
                    cited == base
                        || cited
                            .strip_prefix(&base)
                            .is_some_and(|rest| rest.starts_with('/'))
                })
                .max_by_key(|s| page(&s.url).len())
        }
    };
    match source.map(|s| s.kind) {
        Some(SourceKind::Official) => EvidenceKind::Manufacturer,
        Some(SourceKind::Archive | SourceKind::Dataset | SourceKind::Toolbox) => {
            EvidenceKind::ThirdParty
        }
        Some(SourceKind::Community) => EvidenceKind::OwnerReport,
        None => EvidenceKind::Unclassified,
    }
}

fn releases(content: &Content, unit: &Unit) -> Vec<ReleaseView> {
    let graph = engine::firmware(content);
    let base = unit.train.base();
    let installed = unit.train.to_string();
    let origin = engine::listed_build(content, &installed).filter(|o| {
        unit.mu
            .is_none_or(|mu| o.mu_version.as_ref() == Some(&mu.to_string()))
    });
    content
        .builds
        .iter()
        .filter(|b| b.train.eq_ignore_ascii_case(&base))
        .filter_map(|b| {
            let train = format!("{}_{}", b.train, b.code());
            let parsed = Train::parse(&train).ok()?;
            if parsed.supplier() != unit.train.supplier() {
                return None;
            }
            let node = graph.get(&parsed)?;
            let edge = origin
                .and_then(|o| o.firmware.as_ref())
                .and_then(|f| f.transitions.iter().find(|e| e.to == b.code()));
            let mut cited: Vec<&Citation> = b.sources.iter().collect();
            if let Some(edge) = edge {
                cited.extend(edge.sources.iter());
                cited.sort_by(|a, b| a.url.cmp(&b.url));
                cited.dedup_by(|a, b| a.url == b.url);
            }
            let sources: Vec<_> = cited.iter().map(|c| c.url.clone()).collect();
            let evidence = cited
                .iter()
                .map(|c| Evidence {
                    url: c.url.clone(),
                    kind: evidence_kind(content, c),
                })
                .collect();
            Some(ReleaseView {
                train,
                mu: b.mu_version.clone(),
                sources,
                checked: Some(edge.map_or(&b.checked, |e| &e.checked).to_string()),
                latest: node.latest
                    && !node.conflict
                    && node.next.is_empty()
                    && node.mu.is_some()
                    && parsed.build().and_then(vagflash_core::status::series)
                        == unit.train.build().and_then(vagflash_core::status::series),
                conflict: node.conflict,
                size: b.firmware.as_ref().and_then(|i| i.archive_size.clone()),
                transition: edge.map(|e| e.status),
                variants: b
                    .firmware
                    .as_ref()
                    .map(|f| f.variants.clone())
                    .unwrap_or_default(),
                warnings: vec![],
                digest: b.firmware.as_ref().and_then(|f| f.sha256.clone()),
                checksum: b.firmware.as_ref().is_some_and(|i| i.sha256.is_some()),
                media: None,
                filesystem: None,
                evidence,
            })
        })
        .collect()
}

/// Each release must itself be plannable from the preceding observed state.
pub fn route_for(content: &Content, car: &Car) -> Vec<ReleaseView> {
    let Ok(unit) = unit_of(car) else {
        return vec![];
    };
    let mut from = car.clone();
    let mut route = vec![];
    let Ok(first) = plan_for(content, car, &[Goal::Firmware], false) else {
        return vec![];
    };
    let path = &first.recipe.firmware_path;
    for (i, build) in path.iter().enumerate() {
        let Ok(plan) = plan_for(content, &from, &[Goal::Firmware], false) else {
            return vec![];
        };
        if plan.recipe.firmware_path != path[i..] {
            return vec![];
        }
        let Some(package) = plan
            .recipe
            .packages
            .iter()
            .find(|p| p.kind == compat::PackageKind::Firmware)
        else {
            return vec![];
        };
        let Ok(previous) = unit_of(&from) else {
            return vec![];
        };
        let full = format!("{}_{build}", unit.train.base());
        let Some(mut target) = releases(content, &previous).into_iter().find(|r| {
            r.train.eq_ignore_ascii_case(&full)
                && r.transition == Some(TransitionStatus::Documented)
                && !r.conflict
                && r.mu.is_some()
        }) else {
            return vec![];
        };
        target.warnings = plan
            .recipe
            .warnings
            .iter()
            .filter_map(|w| {
                content
                    .known_issues
                    .iter()
                    .find(|issue| issue.id == w.id)
                    .map(|issue| issue.fix.clone())
            })
            .collect();
        target.filesystem = Some(catalog_filesystem(package.medium.filesystem));
        target.media = package
            .medium
            .min_size
            .map(|n| format!("≥ {} GB", n.div_ceil(1_000_000_000)));
        from.train.clone_from(&target.train);
        from.mu_version.clone_from(&target.mu);
        route.push(target);
    }
    route
}

fn release_mu(release: &ReleaseView) -> Option<MuVersion> {
    release.mu.as_deref().and_then(|m| MuVersion::parse(m).ok())
}

/// The best target anyone vouches for, and the highest build merely listed
/// for the branch. A listing says a build exists, not that this unit takes it.
fn firmware_answer(
    content: &Content,
    unit: &Unit,
    candidates: &[ReleaseView],
    route: &[ReleaseView],
) -> (Option<FirmwareAnswer>, Option<ReleaseView>) {
    use vagflash_core::{TrainStatus, status::series};
    let installed = unit.train.to_string();
    let own = candidates
        .iter()
        .find(|r| r.train.eq_ignore_ascii_case(&installed));
    let current = unit.mu.or_else(|| own.and_then(release_mu));
    let newer = |r: &&ReleaseView| {
        !r.conflict
            && !r.train.eq_ignore_ascii_case(&installed)
            && release_mu(r).is_some_and(|mu| current.is_none_or(|c| mu > c))
    };
    let highest = |status: TransitionStatus| {
        candidates
            .iter()
            .filter(|r| r.transition == Some(status))
            .filter(newer)
            .max_by_key(|r| release_mu(r))
            .cloned()
    };
    let answer = |confidence, release| {
        Some(FirmwareAnswer {
            confidence,
            release,
        })
    };
    let graph = engine::firmware(content);
    let up_to_date = engine::installed_status(content, &graph, &unit.train, unit.mu, unit.brand)
        == TrainStatus::UpToDate;
    let best = if let Some(target) = route.last() {
        answer(Confidence::Documented, target.clone())
    } else if let Some(own) = own.filter(|_| up_to_date) {
        answer(Confidence::Installed, own.clone())
    } else if let Some(target) = highest(TransitionStatus::Reported) {
        answer(Confidence::Reported, target)
    } else if let Some(target) = highest(TransitionStatus::Service) {
        answer(Confidence::Workshop, target)
    } else {
        None
    };
    let own_series = unit.train.build().and_then(series);
    let listed = candidates
        .iter()
        .filter(|r| r.transition != Some(TransitionStatus::Blocked))
        .filter(newer)
        .filter(|r| Train::parse(&r.train).is_ok_and(|t| t.build().and_then(series) == own_series))
        .max_by_key(|r| release_mu(r))
        .filter(|r| {
            best.as_ref()
                .is_none_or(|b| !b.release.train.eq_ignore_ascii_case(&r.train))
        })
        .cloned();
    (best, listed)
}

/// The number in a map version: `P470`, `0470` and `V03959822PE0470` are all
/// 470. MIB2 High prints it right after the part number.
fn map_number(word: &str) -> Option<u32> {
    let head = word.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &word[head.len()..];
    let plain = head.len() <= 1;
    let after_part = head.len() >= 8 && head.ends_with(|c: char| c.is_ascii_alphabetic());
    ((plain || after_part) && (3..=4).contains(&digits.len()))
        .then(|| digits.parse().ok())
        .flatten()
}

/// Dates the map version the owner copied from the unit's screen. A version
/// between two known releases gets the date of the older one.
fn installed_maps(content: &Content, unit: &Unit, entered: &str) -> InstalledMaps {
    let (base, full) = (unit.train.base(), unit.train.to_string());
    let known: Vec<_> = content
        .map_releases
        .iter()
        .filter(|r| {
            r.trains
                .iter()
                .any(|t| pattern::matches(t, &base) || pattern::matches(t, &full))
        })
        .collect();
    let words: Vec<&str> = entered
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .map(|w| w.trim_matches('.'))
        .filter(|w| !w.is_empty())
        .collect();
    let number = |r: &&&vagflash_catalog::types::MapRelease| map_number(&r.version);
    let exact = words.iter().find_map(|w| {
        known.iter().find(|r| {
            r.version.eq_ignore_ascii_case(w)
                || (map_number(w).is_some() && number(r) == map_number(w))
        })
    });
    let near = || {
        // The year comes after the number on every screen seen so far.
        let wanted = words.iter().find_map(|w| map_number(w))?;
        known
            .iter()
            .filter(|r| number(r).is_some_and(|n| n < wanted))
            .max_by_key(number)
    };
    let release = exact.or_else(near);
    InstalledMaps {
        entered: entered.to_owned(),
        exact: exact.is_some(),
        version: exact.map(|r| r.version.clone()),
        published: release.map(|r| r.published.clone()),
        label: exact.and_then(|r| r.label.clone()),
        newest: false,
    }
}

fn firmware_state(content: &Content, unit: &Unit, candidates: &[ReleaseView]) -> GoalState {
    use vagflash_core::{TrainStatus, status::series};
    if unit.train.build().is_none() {
        return GoalState::NeedBuild;
    }
    let graph = engine::firmware(content);
    match engine::installed_status(content, &graph, &unit.train, unit.mu, unit.brand) {
        TrainStatus::UpToDate => GoalState::Current,
        TrainStatus::Conflict => GoalState::Conflict,
        TrainStatus::NoData => GoalState::UnknownTrain,
        TrainStatus::Update(_) => {
            unavailable(content, unit, Goal::Firmware, "").unwrap_or(GoalState::NoPackage)
        }
        TrainStatus::Unconfirmed => {
            let Some(current) = graph.get(&unit.train).and_then(|r| r.mu) else {
                return GoalState::NoPath;
            };
            let mut other_series = false;
            for r in candidates.iter().filter(|r| !r.conflict) {
                let Ok(parsed) = Train::parse(&r.train) else {
                    continue;
                };
                if graph
                    .get(&parsed)
                    .and_then(|b| b.mu)
                    .is_some_and(|mu| mu > current)
                {
                    if parsed.build().and_then(series) == unit.train.build().and_then(series) {
                        return GoalState::Unconfirmed;
                    }
                    other_series = true;
                }
            }
            if other_series {
                GoalState::Series
            } else {
                GoalState::NoPath
            }
        }
    }
}

fn unavailable(content: &Content, unit: &Unit, goal: Goal, error: &str) -> Option<GoalState> {
    let kind = catalog_kind(goal.package_kind()?);
    let matches = |p: &String| {
        pattern::matches(p, &unit.train.base()) || pattern::matches(p, &unit.train.to_string())
    };
    let entries: Vec<_> = content
        .packages
        .iter()
        .filter(|p| p.kind == kind && p.compatible.trains.iter().any(matches))
        .collect();
    if entries.is_empty()
        && !matches!(goal, Goal::Maps | Goal::Logos | Goal::Poi)
        && !(goal == Goal::StationDatabase && unit.train.supplier() == Supplier::Delphi)
    {
        return None;
    }
    Some(match error {
        "recipe_needs_mu_version" => GoalState::NeedMu,
        "recipe_needs_hardware_part_number" => GoalState::NeedPart,
        "recipe_needs_build" => GoalState::Prerequisite,
        "recipe_build_unknown" => GoalState::NeedBuild,
        "recipe_needs_expert_mode" => return None,
        _ if entries.is_empty() => GoalState::NoPackage,
        // Known absent is an answer, not missing data: asking the owner to
        // check the equipment again would not change it.
        _ if matches!(goal, Goal::Maps | Goal::Poi) && unit.navigation == Some(false) => {
            GoalState::NoNavigation
        }
        _ if matches!(goal, Goal::Maps | Goal::Poi) && unit.navigation.is_none() => {
            GoalState::NeedNavigation
        }
        _ if unit.mu.is_none() && entries.iter().all(|p| !p.compatible.mu.is_empty()) => {
            GoalState::NeedMu
        }
        _ if unit.hardware.is_none()
            && entries.iter().all(|p| !p.compatible.hardware.is_empty()) =>
        {
            GoalState::NeedPart
        }
        _ if unit.hardware_version.is_none()
            && entries.iter().any(|p| {
                !p.compatible.hardware_versions.is_empty()
                    && (p.compatible.hardware.is_empty()
                        || unit.hardware.as_ref().is_some_and(|hw| {
                            p.compatible
                                .hardware
                                .iter()
                                .any(|pat| pattern::matches(pat, hw.as_str()))
                        }))
            }) =>
        {
            GoalState::NeedRevision
        }
        _ => GoalState::Incompatible,
    })
}

pub fn goals_for(content: &Content, car: &Car, expert: bool) -> GoalsView {
    let blocked = |error| GoalsView {
        available: vec![],
        maps: vec![],
        delphi: false,
        notice: None,
        blocked: Some(error),
        alpine_firmware_unavailable: false,
        cards: vec![],
        candidates: vec![],
        route: vec![],
        firmware: None,
        newest_listed: None,
        maps_installed: None,
    };
    let unit = match unit_of(car) {
        Ok(u) => u,
        Err(e) => return blocked(e),
    };
    let candidates = releases(content, &unit);
    let route = route_for(content, car);
    let (firmware, newest_listed) = firmware_answer(content, &unit, &candidates, &route);
    let maps_installed = car
        .component_versions
        .get("maps")
        .map(|entered| installed_maps(content, &unit, entered));
    let mut cards = vec![];
    let mut available = vec![];
    for goal in ALL_GOALS {
        if matches!(goal, Goal::RegionConversion | Goal::Activation) && !expert {
            continue;
        }
        let mut package = None;
        let state = match plan_for(content, car, &[goal], expert) {
            Ok(plan) => {
                package = recipe_view(&plan, content, &car.train)
                    .packages
                    .into_iter()
                    .find(|p| Some(p.kind) == goal.package_kind().map(catalog_kind));
                if goal == Goal::Firmware {
                    if route.is_empty() {
                        firmware_state(content, &unit, &candidates)
                    } else {
                        GoalState::Update
                    }
                } else {
                    GoalState::Available
                }
            }
            Err(error) => match error.code.as_str() {
                "recipe_supplier_not_supported"
                | "recipe_family_not_supported"
                | "garage_invalid_train"
                | "catalog_invalid" => return blocked(error),
                _ if goal == Goal::Firmware => firmware_state(content, &unit, &candidates),
                _ => match unavailable(content, &unit, goal, &error.code) {
                    Some(s) => s,
                    None => continue,
                },
            },
        };
        if matches!(state, GoalState::Available | GoalState::Update) {
            available.push(goal);
        }
        cards.push(GoalCard {
            goal,
            state,
            package,
        });
    }
    let mut maps = vec![];
    if available.contains(&Goal::Maps) {
        for entry in content
            .packages
            .iter()
            .filter(|p| p.kind == PackageKind::Maps)
        {
            let pick = std::slice::from_ref(&entry.id);
            if let Ok(plan) = plan_selected(content, car, &[Goal::Maps], expert, pick) {
                maps.extend(
                    recipe_view(&plan, content, &car.train)
                        .packages
                        .into_iter()
                        .filter(|p| p.id == entry.id),
                );
            }
        }
        maps.sort_by(|a, b| compat::compare_versions(&b.version, &a.version).then(a.id.cmp(&b.id)));
        if let Some(first) = maps.first() {
            let version = first.version.clone();
            maps.retain(|m| m.version == version);
        }
    }
    let mut maps_installed = maps_installed;
    if let Some(installed) = &mut maps_installed {
        installed.newest = installed.exact
            && maps
                .iter()
                .filter_map(|m| m.release.as_ref())
                .any(|r| installed.published.as_ref() >= Some(&r.published));
    }
    let delphi = unit_of(car).is_ok_and(|u| u.train.supplier() == Supplier::Delphi);
    let notice = content
        .builds
        .iter()
        .find(|b| {
            format!("{}_{}", b.train, b.code()).eq_ignore_ascii_case(&car.train)
                && car
                    .mu_version
                    .as_ref()
                    .is_none_or(|mu| b.mu_version.as_ref() == Some(mu))
        })
        .and_then(|b| b.firmware.as_ref()?.notice.clone());
    GoalsView {
        firmware,
        newest_listed,
        maps_installed,
        cards,
        candidates,
        route,
        available,
        maps,
        delphi,
        notice,
        blocked: None,
        alpine_firmware_unavailable: unit_of(car)
            .is_ok_and(|u| u.train.supplier() == Supplier::Alpine),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ReasonView {
    Goal,
    Intermediate,
    Required,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct RecipeFileView {
    pub name: String,
    #[specta(type = Option<specta_typescript::Number>)]
    pub size: Option<u64>,
    /// The catalog has a SHA-256 for the file.
    pub checksum: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct RecipePackageView {
    pub id: String,
    pub kind: PackageKind,
    pub name: Option<Text>,
    pub version: String,
    /// How old the data is; maps always have it.
    pub release: Option<ReleaseInfo>,
    /// When the catalog entry was last compared with its sources.
    pub checked: Option<Date>,
    pub reason: ReasonView,
    pub files: Vec<RecipeFileView>,
    pub role: MediumRole,
    pub manual_logos: bool,
    pub expert_only: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct PlannedDriveView {
    pub index: u32,
    pub roles: Vec<MediumRole>,
    pub label: Option<String>,
    pub filesystem: Filesystem,
    pub mode: MediumMode,
    pub cluster_size: Option<u32>,
    pub packages: Vec<String>,
    #[specta(type = specta_typescript::Number)]
    pub required_size: u64,
    /// The largest card the unit reads, when it has a limit (SDHC slots).
    #[specta(type = Option<specta_typescript::Number>)]
    pub max_size: Option<u64>,
    pub sizes_complete: bool,
    /// FAT32 in either mode and exFAT in format mode; the rest is prepared by hand.
    pub writable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct RecipeWarningView {
    pub id: String,
    pub severity: Severity,
    pub symptom: Option<Text>,
    pub cause: Option<Text>,
    pub fix: Option<Text>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct RecipeView {
    pub packages: Vec<RecipePackageView>,
    pub drives: Vec<PlannedDriveView>,
    pub warnings: Vec<RecipeWarningView>,
    pub target_build: Option<String>,
    pub firmware_path: Vec<String>,
    pub firmware_target: Option<String>,
    pub firmware_size: Option<String>,
    pub up_to_date: Vec<PackageKind>,
    pub procedures: Vec<String>,
}

fn catalog_kind(kind: compat::PackageKind) -> PackageKind {
    match kind {
        compat::PackageKind::Firmware => PackageKind::Firmware,
        compat::PackageKind::Toolbox => PackageKind::Toolbox,
        compat::PackageKind::Maps => PackageKind::Maps,
        compat::PackageKind::Poi => PackageKind::Poi,
        compat::PackageKind::Logos => PackageKind::Logos,
        compat::PackageKind::StationDatabase => PackageKind::StationDatabase,
        compat::PackageKind::Gracenote => PackageKind::Gracenote,
        compat::PackageKind::Activation => PackageKind::Activation,
    }
}

pub fn catalog_role(role: compat::MediumRole) -> MediumRole {
    match role {
        compat::MediumRole::Toolbox => MediumRole::Toolbox,
        compat::MediumRole::Firmware => MediumRole::Firmware,
        compat::MediumRole::Maps => MediumRole::Maps,
        compat::MediumRole::Extras => MediumRole::Extras,
    }
}

fn catalog_filesystem(f: compat::Filesystem) -> Filesystem {
    match f {
        compat::Filesystem::Fat32 => Filesystem::Fat32,
        compat::Filesystem::Exfat => Filesystem::Exfat,
        compat::Filesystem::Ntfs => Filesystem::Ntfs,
    }
}

fn catalog_severity(s: compat::Severity) -> Severity {
    match s {
        compat::Severity::Info => Severity::Info,
        compat::Severity::Warning => Severity::Warning,
        compat::Severity::Danger => Severity::Danger,
    }
}

/// FAT32 drives are written raw in either mode; exFAT drives only in format
/// mode, through the OS formatter. NTFS and exFAT clean mode stay manual.
pub fn writable(drive: &PlannedDrive) -> bool {
    match drive.filesystem {
        compat::Filesystem::Fat32 => true,
        compat::Filesystem::Exfat => drive.mode == compat::MediumMode::Format,
        compat::Filesystem::Ntfs => false,
    }
}

pub fn planned_drive_view(index: usize, drive: &PlannedDrive) -> PlannedDriveView {
    PlannedDriveView {
        index: u32::try_from(index).unwrap_or(u32::MAX),
        roles: drive.roles.iter().copied().map(catalog_role).collect(),
        label: drive.label.clone(),
        filesystem: catalog_filesystem(drive.filesystem),
        mode: match drive.mode {
            compat::MediumMode::Format => MediumMode::Format,
            compat::MediumMode::Clean => MediumMode::Clean,
        },
        cluster_size: drive.cluster_size,
        packages: drive.packages.clone(),
        required_size: drive.required_size,
        max_size: drive.max_size,
        sizes_complete: drive.sizes_complete,
        writable: writable(drive),
    }
}

pub fn recipe_view(planned: &Planned, content: &Content, train: &str) -> RecipeView {
    let recipe = &planned.recipe;
    let base = Train::parse(train)
        .ok()
        .map(|t| t.base().to_ascii_uppercase());
    let release = |build: &vagflash_core::Build| {
        let id = format!("{}_{build}", base.as_ref()?);
        content
            .builds
            .iter()
            .find(|b| format!("{}_{}", b.train, b.code()).eq_ignore_ascii_case(&id))
    };
    let target = recipe.firmware_path.first().and_then(release);
    let info = target.and_then(|b| b.firmware.as_ref());
    RecipeView {
        packages: recipe
            .packages
            .iter()
            .map(|p| {
                let entry = content.packages.iter().find(|c| c.id == p.id);
                RecipePackageView {
                    id: p.id.clone(),
                    kind: catalog_kind(p.kind),
                    manual_logos: entry.is_some_and(|pkg| pkg.logo_pack.is_some()),
                    name: entry.map(|e| e.name.clone()),
                    version: p.version.clone(),
                    release: entry.and_then(|e| e.release.clone()),
                    checked: entry.map(|e| e.checked.clone()),
                    reason: match p.reason {
                        Reason::Goal => ReasonView::Goal,
                        Reason::Intermediate => ReasonView::Intermediate,
                        Reason::RequiredBy(_) => ReasonView::Required,
                    },
                    files: p
                        .files
                        .iter()
                        .map(|f| RecipeFileView {
                            name: f.name.clone(),
                            size: f.size,
                            checksum: (p.kind == compat::PackageKind::Firmware
                                && info.is_some_and(|i| i.sha256.is_some()))
                                || entry
                                    .and_then(|e| e.files.iter().find(|c| c.name == f.name))
                                    .is_some_and(|c| c.sha256.is_some()),
                        })
                        .collect(),
                    role: catalog_role(p.medium.role),
                    expert_only: p.expert_only,
                }
            })
            .collect(),
        drives: planned
            .media
            .drives
            .iter()
            .enumerate()
            .map(|(i, d)| planned_drive_view(i, d))
            .collect(),
        warnings: recipe
            .warnings
            .iter()
            .map(|w| {
                let issue = content.known_issues.iter().find(|i| i.id == w.id);
                RecipeWarningView {
                    id: w.id.clone(),
                    severity: catalog_severity(w.severity),
                    symptom: issue.map(|i| i.symptom.clone()),
                    cause: issue.map(|i| i.cause.clone()),
                    fix: issue.map(|i| i.fix.clone()),
                }
            })
            .collect(),
        target_build: recipe.target_build.as_ref().map(ToString::to_string),
        firmware_target: target.map(|b| format!("{}_{}", b.train, b.code())),
        firmware_size: info.and_then(|i| i.archive_size.clone()),
        firmware_path: recipe
            .firmware_path
            .iter()
            .map(|b| match release(b).and_then(|r| r.mu_version.as_deref()) {
                Some(mu) => format!("{b} ({mu})"),
                None => b.to_string(),
            })
            .collect(),
        up_to_date: recipe
            .up_to_date
            .iter()
            .copied()
            .map(catalog_kind)
            .collect(),
        procedures: planned.procedures.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_numbers_are_read_however_the_unit_prints_them() {
        for (word, number) in [
            ("2710", Some(2710)),
            ("0470", Some(470)),
            ("P470", Some(470)),
            ("V03959822PE0470", Some(470)),
            ("V03959828BT", None),
            ("ECE1", None),
            ("26.6", None),
            ("44", None),
        ] {
            assert_eq!(map_number(word), number, "{word}");
        }
    }
}
