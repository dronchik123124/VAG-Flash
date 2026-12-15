//! The compatibility engine (PLAN §5.3): which packages a unit gets for its
//! goals, in which order, with which procedures and warnings.
//!
//! The engine reads only its arguments. `vagflash-catalog` converts the signed
//! catalog into the [`Catalog`] defined here; the types carry just the fields
//! the engine needs.

use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::ident::{HardwarePartNumber, MuVersion};
use crate::pattern;
use crate::train::{Build, BuildSuffix, Train};

/// Intermediate firmware installs the engine chains before a target build.
pub const MAX_INTERMEDIATE_BUILDS: usize = 3;

/// Declaration order is the default install order. Firmware comes first
/// because flashing firmware removes a toolbox installed before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageKind {
    Firmware,
    Toolbox,
    Maps,
    Poi,
    Logos,
    Gracenote,
    /// A function-activation package (writes FEC/SWaP codes on the unit). The
    /// package and its procedure come from a third-party tool; VAG Flash only
    /// delivers them, like any toolbox.
    Activation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediumRole {
    Toolbox,
    Firmware,
    Maps,
    Extras,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filesystem {
    Fat32,
    Exfat,
    Ntfs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediumMode {
    Format,
    Clean,
}

/// Ordered from least to most severe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Brand {
    Volkswagen,
    Skoda,
    Seat,
    Cupra,
    Audi,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Medium {
    pub role: MediumRole,
    pub filesystem: Filesystem,
    /// Bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_size: Option<u64>,
    /// Bytes: the largest drive the unit reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_size: Option<u64>,
    /// Bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster_size: Option<u32>,
    pub mode: MediumMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageFile {
    pub name: String,
    /// Bytes, when the catalog states it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuRange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<MuVersion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<MuVersion>,
}

impl MuRange {
    pub fn contains(&self, mu: MuVersion) -> bool {
        self.min.is_none_or(|min| mu >= min) && self.max.is_none_or(|max| mu <= max)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compatibility {
    /// Train patterns, matched against the train with and without its build.
    pub trains: Vec<String>,
    /// Any range may match. Empty means any MU version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mu: Vec<MuRange>,
    /// Hardware part number patterns. Empty means any hardware.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hardware: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Requirement {
    /// This package is installed first.
    Package(String),
    /// The unit runs this build or a newer one before the install.
    MinBuild(Build),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub id: String,
    pub kind: PackageKind,
    /// For firmware, the build it installs (`P3301`, `P0480T`).
    pub version: String,
    pub files: Vec<PackageFile>,
    pub compatible: Compatibility,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<Requirement>,
    pub medium: Medium,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub procedure: Option<String>,
    #[serde(default)]
    pub expert_only: bool,
    /// Known issue ids shown whenever the package is in a recipe.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FamilyInfo {
    pub id: String,
    #[serde(default)]
    pub supported: bool,
}

/// Empty lists mean "any".
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppliesTo {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub families: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trains: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub brands: Vec<Brand>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub package_kinds: Vec<PackageKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnownIssue {
    pub id: String,
    #[serde(default)]
    pub applies_to: AppliesTo,
    pub severity: Severity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Procedure {
    pub id: String,
    /// Roles whose files may sit on the same drive as the package this
    /// procedure installs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shares_drive_with: Vec<MediumRole>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    #[serde(default)]
    pub families: Vec<FamilyInfo>,
    #[serde(default)]
    pub packages: Vec<Package>,
    #[serde(default)]
    pub known_issues: Vec<KnownIssue>,
    #[serde(default)]
    pub procedures: Vec<Procedure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unit {
    pub train: Train,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mu: Option<MuVersion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware: Option<HardwarePartNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<Brand>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    #[serde(default)]
    pub expert: bool,
}

/// Why a package is in the recipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Goal,
    /// A firmware build the target build needs first.
    Intermediate,
    RequiredBy(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipePackage {
    pub id: String,
    pub kind: PackageKind,
    pub version: String,
    pub reason: Reason,
    pub files: Vec<PackageFile>,
    pub medium: Medium,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub procedure: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub expert_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warning {
    /// Known issue id.
    pub id: String,
    pub severity: Severity,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Recipe {
    /// In install order.
    pub packages: Vec<RecipePackage>,
    /// The build the unit runs after the recipe's firmware, if it has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_build: Option<Build>,
    /// Goals that need nothing because the unit already has the newest package.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub up_to_date: Vec<PackageKind>,
    /// Procedure ids in install order.
    pub procedures: Vec<String>,
    /// Most severe first.
    pub warnings: Vec<Warning>,
}

/// Why no recipe can be made. `code()` names the UI message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Unsupported {
    #[error("family {family} is not supported")]
    FamilyNotSupported { family: String },
    #[error("no {kind:?} package fits this train")]
    NoPackage { kind: PackageKind },
    #[error("the {kind:?} package for this unit is for expert mode only")]
    NeedsExpertMode { kind: PackageKind },
    #[error("the MU version is needed to choose the {kind:?} package")]
    NeedsMuVersion { kind: PackageKind },
    #[error("the hardware part number is needed to choose the {kind:?} package")]
    NeedsHardwarePartNumber { kind: PackageKind },
    #[error("the train has no build to compare firmware with")]
    BuildUnknown,
    #[error("package {package} needs build {min_build} or newer")]
    NeedsBuild { package: String, min_build: Build },
    #[error("no chain of known firmware builds leads to a newer build")]
    NoUpgradePath,
    #[error("package {package} requires {required}, which does not fit this unit")]
    RequirementUnavailable { package: String, required: String },
    #[error("the requirements of package {package} form a cycle")]
    RequirementCycle { package: String },
    #[error("packages {first} and {second} are both needed but only one {kind:?} can be installed")]
    ConflictingPackages {
        kind: PackageKind,
        first: String,
        second: String,
    },
}

impl Unsupported {
    pub fn code(&self) -> &'static str {
        match self {
            Self::FamilyNotSupported { .. } => "family_not_supported",
            Self::NoPackage { .. } => "no_package",
            Self::NeedsExpertMode { .. } => "needs_expert_mode",
            Self::NeedsMuVersion { .. } => "needs_mu_version",
            Self::NeedsHardwarePartNumber { .. } => "needs_hardware_part_number",
            Self::BuildUnknown => "build_unknown",
            Self::NeedsBuild { .. } => "needs_build",
            Self::NoUpgradePath => "no_upgrade_path",
            Self::RequirementUnavailable { .. } => "requirement_unavailable",
            Self::RequirementCycle { .. } => "requirement_cycle",
            Self::ConflictingPackages { .. } => "conflicting_packages",
        }
    }
}

pub fn plan(
    unit: &Unit,
    goals: &[PackageKind],
    catalog: &Catalog,
    options: Options,
) -> Result<Recipe, Unsupported> {
    Engine::new(unit, catalog, options).plan(goals)
}

/// Compares versions with digit runs as numbers: `2.10` is newer than `2.9`.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    fn digit_run(s: &[u8]) -> (&[u8], &[u8]) {
        let end = s
            .iter()
            .position(|c| !c.is_ascii_digit())
            .unwrap_or(s.len());
        let (run, rest) = s.split_at(end);
        let zeros = run.iter().take_while(|&&c| c == b'0').count();
        (&run[zeros..], rest)
    }
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let (x, rest_a) = digit_run(a);
                let (y, rest_b) = digit_run(b);
                let order = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
                if order != Ordering::Equal {
                    return order;
                }
                (a, b) = (rest_a, rest_b);
            }
            (Some(x), Some(y)) => {
                let order = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                (a, b) = (&a[1..], &b[1..]);
            }
        }
    }
}

pub const IMPORT_VERSION: &str = "import";

fn firmware_build(package: &Package) -> Option<Build> {
    Build::parse(package.version.trim())
}

fn min_build(package: &Package) -> Option<&Build> {
    package
        .requires
        .iter()
        .filter_map(|r| match r {
            Requirement::MinBuild(build) => Some(build),
            Requirement::Package(_) => None,
        })
        .max_by_key(|b| b.number())
}

/// The package's minimum build when the unit at `state` does not reach it.
fn unmet_build(package: &Package, state: Option<u32>) -> Option<&Build> {
    min_build(package).filter(|b| state.is_none_or(|s| s < b.number()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fit {
    Fits,
    NeedsMu,
    NeedsHardware,
    ExpertOnly,
    No,
}

struct Engine<'a> {
    unit: &'a Unit,
    catalog: &'a Catalog,
    options: Options,
    base: String,
    full: String,
    current: Option<u32>,
    suffix: Option<BuildSuffix>,
}

impl<'a> Engine<'a> {
    fn new(unit: &'a Unit, catalog: &'a Catalog, options: Options) -> Self {
        let build = unit.train.build();
        Self {
            unit,
            catalog,
            options,
            base: unit.train.base(),
            full: unit.train.to_string(),
            current: build.map(Build::number),
            suffix: build.and_then(Build::suffix),
        }
    }

    fn plan(&self, goals: &[PackageKind]) -> Result<Recipe, Unsupported> {
        let family = self.unit.train.family().id();
        if !self
            .catalog
            .families
            .iter()
            .any(|f| f.id == family && f.supported)
        {
            return Err(Unsupported::FamilyNotSupported {
                family: family.to_owned(),
            });
        }

        let goals: BTreeSet<PackageKind> = goals.iter().copied().collect();
        let mut up_to_date = Vec::new();
        let mut chain = Vec::new();
        if goals.contains(&PackageKind::Firmware) {
            match self.firmware()? {
                Some(found) => chain = found,
                None => up_to_date.push(PackageKind::Firmware),
            }
        }
        let after_firmware = chain
            .last()
            .and_then(|p| firmware_build(p))
            .map(|b| b.number())
            .or(self.current);

        // A requirement can name a different package of a goal's kind than
        // the engine would pick; the required one then replaces the pick.
        let mut forced: BTreeMap<PackageKind, &'a Package> = BTreeMap::new();
        let selected = loop {
            let mut roots: Vec<(&'a Package, Reason)> = Vec::new();
            for (i, package) in chain.iter().enumerate() {
                let reason = if i + 1 == chain.len() {
                    Reason::Goal
                } else {
                    Reason::Intermediate
                };
                roots.push((package, reason));
            }
            for &kind in goals.iter().filter(|&&k| k != PackageKind::Firmware) {
                let package = match forced.get(&kind) {
                    Some(&package) => package,
                    None => self.pick(kind, after_firmware)?,
                };
                roots.push((package, Reason::Goal));
            }
            let selected = self.resolve(roots)?;
            match self.conflict(&selected, &goals, &forced)? {
                Some((kind, package)) => {
                    forced.insert(kind, package);
                }
                None => break selected,
            }
        };

        let ordered = self.order(selected)?;
        let target_build = self.simulate(&ordered)?;

        let mut procedures: Vec<String> = Vec::new();
        for (package, _) in &ordered {
            if let Some(id) = &package.procedure
                && !procedures.contains(id)
            {
                procedures.push(id.clone());
            }
        }
        let warnings = self.warnings(&ordered);
        let packages = ordered
            .into_iter()
            .map(|(p, reason)| RecipePackage {
                id: p.id.clone(),
                kind: p.kind,
                version: p.version.clone(),
                reason,
                files: p.files.clone(),
                medium: p.medium.clone(),
                procedure: p.procedure.clone(),
                expert_only: p.expert_only,
            })
            .collect();
        Ok(Recipe {
            packages,
            target_build,
            up_to_date,
            procedures,
            warnings,
        })
    }

    fn matches_train(&self, patterns: &[String]) -> bool {
        patterns
            .iter()
            .any(|p| pattern::matches(p, &self.base) || pattern::matches(p, &self.full))
    }

    fn fit(&self, package: &Package) -> Fit {
        if !self.matches_train(&package.compatible.trains) {
            return Fit::No;
        }
        if package.kind == PackageKind::Firmware && package.version != IMPORT_VERSION {
            // MIB2 Standard Technisat (T) and Delphi (D) units share trains but
            // never firmware, so the supplier letter of the build must match.
            match firmware_build(package) {
                Some(build) if build.suffix() == self.suffix => {}
                _ => return Fit::No,
            }
        }
        let compatible = &package.compatible;
        if !compatible.mu.is_empty() {
            match self.unit.mu {
                None => return Fit::NeedsMu,
                Some(mu) if !compatible.mu.iter().any(|r| r.contains(mu)) => return Fit::No,
                Some(_) => {}
            }
        }
        if !compatible.hardware.is_empty() {
            match &self.unit.hardware {
                None => return Fit::NeedsHardware,
                Some(hw)
                    if !compatible
                        .hardware
                        .iter()
                        .any(|p| pattern::matches(p, hw.as_str())) =>
                {
                    return Fit::No;
                }
                Some(_) => {}
            }
        }
        if package.expert_only && !self.options.expert {
            return Fit::ExpertOnly;
        }
        Fit::Fits
    }

    /// The most useful reason when none of `fits` is `Fits`: missing input
    /// first, because entering it may make a regular package fit.
    fn unavailable(kind: PackageKind, fits: &[Fit]) -> Unsupported {
        if fits.contains(&Fit::NeedsMu) {
            Unsupported::NeedsMuVersion { kind }
        } else if fits.contains(&Fit::NeedsHardware) {
            Unsupported::NeedsHardwarePartNumber { kind }
        } else if fits.contains(&Fit::ExpertOnly) {
            Unsupported::NeedsExpertMode { kind }
        } else {
            Unsupported::NoPackage { kind }
        }
    }

    fn candidates(&self, kind: PackageKind) -> Vec<(&'a Package, Fit)> {
        self.catalog
            .packages
            .iter()
            .filter(|p| p.kind == kind)
            .map(|p| (p, self.fit(p)))
            .filter(|(_, fit)| *fit != Fit::No)
            .collect()
    }

    /// The firmware chain ending at the newest reachable build, `None` when
    /// the unit already runs the newest build the catalog knows.
    fn firmware(&self) -> Result<Option<Vec<&'a Package>>, Unsupported> {
        let current = self.current.ok_or(Unsupported::BuildUnknown)?;
        let candidates: Vec<(&'a Package, u32, Fit)> = self
            .candidates(PackageKind::Firmware)
            .into_iter()
            .filter_map(|(p, fit)| firmware_build(p).map(|b| (p, b.number(), fit)))
            .collect();
        if candidates.is_empty() {
            // An import never promises a target build before its manifest has been read.
            if let Some((p, _)) = self
                .candidates(PackageKind::Firmware)
                .into_iter()
                .find(|(p, fit)| p.version == IMPORT_VERSION && *fit == Fit::Fits)
            {
                return Ok(Some(vec![p]));
            }
            return Err(Unsupported::NoPackage {
                kind: PackageKind::Firmware,
            });
        }
        let newer: Vec<_> = candidates.iter().filter(|c| c.1 > current).collect();
        if newer.is_empty() {
            return Ok(None);
        }
        let newest_first = |list: &mut Vec<(&'a Package, u32)>| {
            list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));
        };
        let mut targets: Vec<(&'a Package, u32)> = newer
            .iter()
            .filter(|c| c.2 == Fit::Fits)
            .map(|c| (c.0, c.1))
            .collect();
        if targets.is_empty() {
            let fits: Vec<Fit> = newer.iter().map(|c| c.2).collect();
            return Err(Self::unavailable(PackageKind::Firmware, &fits));
        }
        newest_first(&mut targets);
        let mut steps: Vec<(&'a Package, u32)> = candidates
            .iter()
            .filter(|c| c.2 == Fit::Fits)
            .map(|c| (c.0, c.1))
            .collect();
        newest_first(&mut steps);
        for (target, build) in targets {
            if let Some(chain) = Self::chain(current, target, build, &steps) {
                return Ok(Some(chain));
            }
        }
        Err(Unsupported::NoUpgradePath)
    }

    /// Breadth-first search for the fewest intermediate builds that satisfy
    /// the target's minimum build. Within one depth, higher builds win.
    fn chain(
        current: u32,
        target: &'a Package,
        target_build: u32,
        steps: &[(&'a Package, u32)],
    ) -> Option<Vec<&'a Package>> {
        let need = min_build(target).map_or(0, Build::number);
        if current >= need {
            return Some(vec![target]);
        }
        let mut frontier: Vec<(u32, Vec<&'a Package>)> = vec![(current, Vec::new())];
        let mut seen = BTreeSet::from([current]);
        for _ in 0..MAX_INTERMEDIATE_BUILDS {
            let mut next = Vec::new();
            for (state, path) in &frontier {
                for &(step, build) in steps {
                    if build <= *state
                        || build >= target_build
                        || unmet_build(step, Some(*state)).is_some()
                        || !seen.insert(build)
                    {
                        continue;
                    }
                    let mut path = path.clone();
                    path.push(step);
                    if build >= need {
                        path.push(target);
                        return Some(path);
                    }
                    next.push((build, path));
                }
            }
            frontier = next;
        }
        None
    }

    /// The newest fitting package of a kind whose minimum build the unit
    /// reaches with the recipe's firmware.
    fn pick(&self, kind: PackageKind, state: Option<u32>) -> Result<&'a Package, Unsupported> {
        let candidates = self.candidates(kind);
        let mut fitting: Vec<&'a Package> = candidates
            .iter()
            .filter(|(_, fit)| *fit == Fit::Fits)
            .map(|(p, _)| *p)
            .collect();
        if fitting.is_empty() {
            let fits: Vec<Fit> = candidates.iter().map(|(_, fit)| *fit).collect();
            return Err(Self::unavailable(kind, &fits));
        }
        fitting.sort_by(|a, b| compare_versions(&b.version, &a.version).then(a.id.cmp(&b.id)));
        let mut unmet = Vec::new();
        for package in fitting {
            match unmet_build(package, state) {
                None => return Ok(package),
                Some(build) => unmet.push(Unsupported::NeedsBuild {
                    package: package.id.clone(),
                    min_build: build.clone(),
                }),
            }
        }
        // Reports the newest package's requirement; `fitting` was not empty.
        Err(unmet
            .into_iter()
            .next()
            .unwrap_or(Unsupported::NoPackage { kind }))
    }

    /// Adds every package the roots require, transitively.
    fn resolve(
        &self,
        roots: Vec<(&'a Package, Reason)>,
    ) -> Result<Vec<(&'a Package, Reason)>, Unsupported> {
        let mut selected: Vec<(&'a Package, Reason)> = Vec::new();
        let mut queue = std::collections::VecDeque::from(roots);
        while let Some((package, reason)) = queue.pop_front() {
            if selected.iter().any(|(p, _)| p.id == package.id) {
                continue;
            }
            for requirement in &package.requires {
                let Requirement::Package(id) = requirement else {
                    continue;
                };
                let unavailable = || Unsupported::RequirementUnavailable {
                    package: package.id.clone(),
                    required: id.clone(),
                };
                let required = self
                    .catalog
                    .packages
                    .iter()
                    .find(|p| &p.id == id)
                    .ok_or_else(unavailable)?;
                match self.fit(required) {
                    Fit::Fits => {}
                    Fit::No => return Err(unavailable()),
                    other => return Err(Self::unavailable(required.kind, &[other])),
                }
                queue.push_back((required, Reason::RequiredBy(package.id.clone())));
            }
            selected.push((package, reason));
        }
        Ok(selected)
    }

    /// At most one package of each kind except firmware. Returns the package
    /// that must replace the engine's pick for a goal, if any.
    fn conflict(
        &self,
        selected: &[(&'a Package, Reason)],
        goals: &BTreeSet<PackageKind>,
        forced: &BTreeMap<PackageKind, &'a Package>,
    ) -> Result<Option<(PackageKind, &'a Package)>, Unsupported> {
        let mut by_kind: BTreeMap<PackageKind, Vec<&(&'a Package, Reason)>> = BTreeMap::new();
        for entry in selected {
            if entry.0.kind != PackageKind::Firmware {
                by_kind.entry(entry.0.kind).or_default().push(entry);
            }
        }
        for (kind, entries) in by_kind {
            if entries.len() < 2 {
                continue;
            }
            let conflicting = || Unsupported::ConflictingPackages {
                kind,
                first: entries[0].0.id.clone(),
                second: entries[1].0.id.clone(),
            };
            let required: Vec<&'a Package> = entries
                .iter()
                .filter(|(_, reason)| *reason != Reason::Goal)
                .map(|(p, _)| *p)
                .collect();
            if required.len() != 1 || !goals.contains(&kind) || forced.contains_key(&kind) {
                return Err(conflicting());
            }
            return Ok(Some((kind, required[0])));
        }
        Ok(None)
    }

    /// Topological order over requirements; ties go by kind, then build for
    /// firmware, then id.
    fn order(
        &self,
        selected: Vec<(&'a Package, Reason)>,
    ) -> Result<Vec<(&'a Package, Reason)>, Unsupported> {
        let index: BTreeMap<&str, usize> = selected
            .iter()
            .enumerate()
            .map(|(i, (p, _))| (p.id.as_str(), i))
            .collect();
        let firmware: Vec<usize> = selected
            .iter()
            .enumerate()
            .filter(|(_, (p, _))| p.kind == PackageKind::Firmware)
            .map(|(i, _)| i)
            .collect();
        let mut before: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); selected.len()];
        for (i, (package, _)) in selected.iter().enumerate() {
            for requirement in &package.requires {
                if let Requirement::Package(id) = requirement
                    && let Some(&j) = index.get(id.as_str())
                {
                    before[i].insert(j);
                }
            }
            if package.kind != PackageKind::Firmware && unmet_build(package, self.current).is_some()
            {
                before[i].extend(firmware.iter().copied());
            }
        }
        let rank = |i: usize| {
            let package = selected[i].0;
            let build = (package.kind == PackageKind::Firmware)
                .then(|| firmware_build(package).map(|b| b.number()))
                .flatten()
                .unwrap_or(0);
            (package.kind, build, package.id.as_str(), i)
        };
        let mut done = vec![false; selected.len()];
        let mut order = Vec::with_capacity(selected.len());
        while order.len() < selected.len() {
            let next = (0..selected.len())
                .filter(|&i| !done[i] && before[i].iter().all(|&j| done[j]))
                .min_by_key(|&i| rank(i));
            let Some(next) = next else {
                let stuck = (0..selected.len())
                    .filter(|&i| !done[i])
                    .min_by_key(|&i| rank(i))
                    .map(|i| selected[i].0.id.clone())
                    .unwrap_or_default();
                return Err(Unsupported::RequirementCycle { package: stuck });
            };
            done[next] = true;
            order.push(next);
        }
        let mut slots: Vec<Option<(&'a Package, Reason)>> =
            selected.into_iter().map(Some).collect();
        Ok(order.into_iter().filter_map(|i| slots[i].take()).collect())
    }

    /// Walks the install order and checks every minimum build against the
    /// build the unit runs at that point. Returns the final firmware build.
    fn simulate(&self, ordered: &[(&'a Package, Reason)]) -> Result<Option<Build>, Unsupported> {
        let mut state = self.current;
        let mut target = None;
        for (package, _) in ordered {
            if let Some(build) = unmet_build(package, state) {
                return Err(Unsupported::NeedsBuild {
                    package: package.id.clone(),
                    min_build: build.clone(),
                });
            }
            if package.kind == PackageKind::Firmware && package.version != IMPORT_VERSION {
                let Some(build) = firmware_build(package) else {
                    return Err(Unsupported::NoUpgradePath);
                };
                if state.is_some_and(|s| build.number() <= s) {
                    return Err(Unsupported::NoUpgradePath);
                }
                state = Some(build.number());
                target = Some(build);
            }
        }
        Ok(target)
    }

    /// An issue with no conditions at all is shown only through a package's
    /// `warnings`; otherwise it would land in every recipe.
    fn applies(&self, applies: &AppliesTo, kinds: &BTreeSet<PackageKind>) -> bool {
        if *applies == AppliesTo::default() {
            return false;
        }
        let family = self.unit.train.family().id();
        (applies.families.is_empty() || applies.families.iter().any(|f| f == family))
            && (applies.trains.is_empty() || self.matches_train(&applies.trains))
            // Without a known brand the warning is shown: missing it is worse
            // than reading one that does not apply.
            && (applies.brands.is_empty()
                || self.unit.brand.is_none_or(|b| applies.brands.contains(&b)))
            && (applies.package_kinds.is_empty()
                || applies.package_kinds.iter().any(|k| kinds.contains(k)))
    }

    fn warnings(&self, ordered: &[(&'a Package, Reason)]) -> Vec<Warning> {
        let kinds: BTreeSet<PackageKind> = ordered.iter().map(|(p, _)| p.kind).collect();
        let mut ids: BTreeSet<&str> = ordered
            .iter()
            .flat_map(|(p, _)| p.warnings.iter().map(String::as_str))
            .collect();
        ids.extend(
            self.catalog
                .known_issues
                .iter()
                .filter(|issue| self.applies(&issue.applies_to, &kinds))
                .map(|issue| issue.id.as_str()),
        );
        let mut warnings: Vec<Warning> = ids
            .into_iter()
            .filter_map(|id| {
                self.catalog
                    .known_issues
                    .iter()
                    .find(|issue| issue.id == id)
                    .map(|issue| Warning {
                        id: issue.id.clone(),
                        severity: issue.severity,
                    })
            })
            .collect();
        warnings.sort_by_key(|w| (Reverse(w.severity), w.id.clone()));
        warnings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_digit_runs_as_numbers() {
        assert_eq!(compare_versions("2.10", "2.9"), Ordering::Greater);
        assert_eq!(compare_versions("P470", "P480"), Ordering::Less);
        assert_eq!(compare_versions("v1.02", "V1.2"), Ordering::Equal);
        assert_eq!(compare_versions("1.0", "1.0.1"), Ordering::Less);
        assert_eq!(compare_versions("2023.1", "2022.12"), Ordering::Greater);
    }

    #[test]
    fn mu_ranges_are_inclusive() {
        let range = MuRange {
            min: MuVersion::parse("MU1300").ok(),
            max: MuVersion::parse("MU1400").ok(),
        };
        for (mu, inside) in [
            ("MU1299", false),
            ("MU1300", true),
            ("MU1400", true),
            ("MU1401", false),
        ] {
            assert_eq!(
                range.contains(MuVersion::parse(mu).unwrap()),
                inside,
                "{mu}"
            );
        }
        assert!(MuRange::default().contains(MuVersion::parse("MU0001").unwrap()));
    }

    #[test]
    fn unsupported_serializes_with_its_code() {
        let error = Unsupported::NeedsExpertMode {
            kind: PackageKind::Maps,
        };
        let value = serde_json::to_value(&error).unwrap();
        assert_eq!(value["code"], error.code());
        assert_eq!(value["kind"], "maps");
        assert_eq!(
            serde_json::to_value(Unsupported::BuildUnknown).unwrap()["code"],
            "build_unknown"
        );
    }
}
