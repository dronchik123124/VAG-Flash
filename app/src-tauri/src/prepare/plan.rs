//! From a saved car and the goals the user ticked to a recipe, its drives and
//! the procedures to show. The compatibility engine decides; this only
//! translates between the garage, the catalog and the engine.

use serde::{Deserialize, Serialize};
use vagflash_catalog::Content;
use vagflash_catalog::engine::{self, engine_catalog};
use vagflash_catalog::types::{
    AppliesTo, Filesystem, MediumMode, MediumRole, PackageKind, ProcedureGoal, Severity, Text,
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
    if goals.is_empty() {
        return Err(CommandError::new("recipe_no_goals"));
    }
    let unit = unit_of(car)?;
    if unit.train.supplier() == Supplier::Delphi
        && !(expert && goals == [Goal::Activation] && unit.train.prefix().as_str() == "MST2")
    {
        return Err(CommandError::new("recipe_supplier_not_supported").with("train", &car.train));
    }
    if goals.contains(&Goal::Activation) && unit.train.supplier() != Supplier::Delphi {
        return Err(CommandError::new("recipe_no_package").with("kind", "activation"));
    }
    let catalog = engine_catalog(content)
        .map_err(|e| CommandError::new("catalog_invalid").with("reason", e))?;
    let kinds: Vec<compat::PackageKind> = goals.iter().filter_map(|g| g.package_kind()).collect();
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
    /// In install order.
    pub available: Vec<Goal>,
    /// Why nothing can be offered for this unit at all, for example an
    /// unsupported supplier.
    pub blocked: Option<CommandError>,
    pub alpine_firmware_unavailable: bool,
}

const ALL_GOALS: [Goal; 8] = [
    Goal::Firmware,
    Goal::Toolbox,
    Goal::Maps,
    Goal::Poi,
    Goal::Logos,
    Goal::Gracenote,
    Goal::Activation,
    Goal::RegionConversion,
];

/// Plans each goal on its own and keeps those the catalog has something
/// for, so a unit without a toolbox (Delphi, MIB3) is never offered one.
/// A goal that only needs more details from the user or a firmware update
/// first still counts: the Recipe step explains what is missing.
pub fn goals_for(content: &Content, car: &Car, expert: bool) -> GoalsView {
    if expert
        && unit_of(car).is_ok_and(|u| u.train.supplier() == Supplier::Delphi)
        && plan_for(content, car, &[Goal::Activation], true).is_ok()
    {
        return GoalsView {
            available: vec![Goal::Activation],
            blocked: None,
            alpine_firmware_unavailable: false,
        };
    }
    let mut available = Vec::new();
    for goal in ALL_GOALS {
        if matches!(goal, Goal::RegionConversion | Goal::Activation) && !expert {
            continue;
        }
        match plan_for(content, car, &[goal], expert) {
            Ok(plan) if goal == Goal::Firmware && plan.recipe.packages.is_empty() => {}
            Ok(_) => available.push(goal),
            Err(error) => match error.code.as_str() {
                "recipe_needs_mu_version"
                | "recipe_needs_hardware_part_number"
                | "recipe_needs_build"
                | "recipe_build_unknown" => available.push(goal),
                "recipe_supplier_not_supported"
                | "recipe_family_not_supported"
                | "garage_invalid_train"
                | "catalog_invalid" => {
                    return GoalsView {
                        available: Vec::new(),
                        blocked: Some(error),
                        alpine_firmware_unavailable: false,
                    };
                }
                _ => {}
            },
        }
    }
    GoalsView {
        available,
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
