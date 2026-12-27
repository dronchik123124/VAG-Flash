//! The catalog as input for the compatibility engine in `vagflash-core`.

use vagflash_core::compat;
use vagflash_core::{Build as CoreBuild, MuVersion};

use crate::bundle::Content;
use crate::types::*;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    #[error("package {package}: `{value}` is not an MU version")]
    MuVersion { package: String, value: String },
    #[error("package {package}: `{value}` is not a build")]
    Build { package: String, value: String },
}

pub fn listed_build<'a>(content: &'a Content, train: &str) -> Option<&'a Build> {
    let (branch, code) = train.trim().rsplit_once('_')?;
    content
        .builds
        .iter()
        .find(|b| branch.eq_ignore_ascii_case(&b.train) && code.eq_ignore_ascii_case(&b.code()))
}

/// Reference listings can corroborate an installed version without being update targets.
pub fn installed_status(
    content: &Content,
    graph: &vagflash_core::Firmware,
    train: &vagflash_core::Train,
    observed: Option<MuVersion>,
    brand: Option<compat::Brand>,
) -> vagflash_core::TrainStatus {
    use vagflash_core::{TrainStatus, status::matches_brand};
    if graph.get(train).is_some() {
        return graph.status(train, observed, brand);
    }
    let Some(build) = listed_build(content, &train.to_string()) else {
        return TrainStatus::NoData;
    };
    if brand.is_some_and(|b| !matches_brand(train, b))
        || observed
            .zip(build.mu_version.as_deref())
            .is_some_and(|(mu, listed)| mu.to_string() != listed)
    {
        return TrainStatus::Conflict;
    }
    TrainStatus::Unconfirmed
}

pub fn firmware(content: &Content) -> vagflash_core::Firmware {
    use vagflash_core::status::Release;
    let mut graph = vagflash_core::Firmware::default();
    for b in &content.builds {
        // Identification-only listings have no update policy.
        let Some(info) = b.firmware.as_ref() else {
            continue;
        };
        let id = format!("{}_{}", b.train, b.code()).to_ascii_uppercase();
        let mut node = Release {
            mu: b
                .mu_version
                .as_deref()
                .and_then(|s| MuVersion::parse(s).ok()),
            conflict: info.conflict || b.sources.is_empty() || graph.0.contains_key(&id),
            latest: info.latest,
            next: Vec::new(),
        };
        let mut targets = std::collections::BTreeSet::new();
        for edge in &info.transitions {
            if !targets.insert(&edge.to) {
                node.conflict = true;
            }
            if edge.status == TransitionStatus::Documented && !edge.sources.is_empty() {
                node.next
                    .push(format!("{}_{}", b.train, edge.to).to_ascii_uppercase());
            }
        }
        graph.0.insert(id, node);
    }
    graph
}

pub fn engine_catalog(content: &Content) -> Result<compat::Catalog, EngineError> {
    Ok(compat::Catalog {
        firmware: firmware(content),
        families: content
            .families
            .iter()
            .map(|f| compat::FamilyInfo {
                id: f.id.clone(),
                supported: f.supported,
            })
            .collect(),
        packages: content
            .packages
            .iter()
            .map(package)
            .collect::<Result<_, _>>()?,
        known_issues: content
            .known_issues
            .iter()
            .map(|i| compat::KnownIssue {
                id: i.id.clone(),
                applies_to: applies_to(&i.applies_to),
                severity: severity(i.severity),
            })
            .collect(),
        procedures: content
            .procedures
            .iter()
            .map(|p| compat::Procedure {
                id: p.id.clone(),
                shares_drive_with: p.shares_drive_with.iter().copied().map(role).collect(),
            })
            .collect(),
    })
}

fn package(p: &Package) -> Result<compat::Package, EngineError> {
    let mu = |value: &Option<String>| {
        value
            .as_deref()
            .map(|v| {
                MuVersion::parse(v).map_err(|_| EngineError::MuVersion {
                    package: p.id.clone(),
                    value: v.to_owned(),
                })
            })
            .transpose()
    };
    let requires = p
        .requires
        .iter()
        .map(|r| match r {
            Requirement::Package(id) => Ok(compat::Requirement::Package(id.clone())),
            Requirement::MinBuild(b) => CoreBuild::parse(b)
                .map(compat::Requirement::MinBuild)
                .ok_or_else(|| EngineError::Build {
                    package: p.id.clone(),
                    value: b.clone(),
                }),
        })
        .collect::<Result<_, _>>()?;
    Ok(compat::Package {
        id: p.id.clone(),
        kind: kind(p.kind),
        version: p.version.clone(),
        files: p
            .files
            .iter()
            .map(|f| compat::PackageFile {
                sha256: f.sha256.clone(),
                name: f.name.clone(),
                size: f.size,
            })
            .collect(),
        compatible: compat::Compatibility {
            trains: p.compatible.trains.clone(),
            mu: p
                .compatible
                .mu
                .iter()
                .map(|r| {
                    Ok(compat::MuRange {
                        min: mu(&r.min)?,
                        max: mu(&r.max)?,
                    })
                })
                .collect::<Result<_, _>>()?,
            hardware: p.compatible.hardware.clone(),
            exclude_trains: p.compatible.exclude_trains.clone(),
            hardware_versions: p.compatible.hardware_versions.clone(),
            exclude_hardware: p.compatible.exclude_hardware.clone(),
        },
        requires,
        medium: compat::Medium {
            role: role(p.medium.role),
            filesystem: filesystem(p.medium.filesystem),
            min_size: p.medium.min_size,
            max_size: p.medium.max_size,
            cluster_size: p.medium.cluster_size,
            mode: match p.medium.mode {
                MediumMode::Format => compat::MediumMode::Format,
                MediumMode::Clean => compat::MediumMode::Clean,
            },
        },
        procedure: p.procedure.clone(),
        expert_only: p.expert_only,
        warnings: p.warnings.clone(),
    })
}

fn applies_to(a: &AppliesTo) -> compat::AppliesTo {
    compat::AppliesTo {
        families: a.families.clone(),
        trains: a.trains.clone(),
        brands: a.brands.iter().copied().map(brand).collect(),
        package_kinds: a.package_kinds.iter().copied().map(kind).collect(),
    }
}

pub fn kind(k: PackageKind) -> compat::PackageKind {
    match k {
        PackageKind::Firmware => compat::PackageKind::Firmware,
        PackageKind::Toolbox => compat::PackageKind::Toolbox,
        PackageKind::Maps => compat::PackageKind::Maps,
        PackageKind::Poi => compat::PackageKind::Poi,
        PackageKind::Logos => compat::PackageKind::Logos,
        PackageKind::StationDatabase => compat::PackageKind::StationDatabase,
        PackageKind::Gracenote => compat::PackageKind::Gracenote,
        PackageKind::Activation => compat::PackageKind::Activation,
    }
}

pub fn brand(b: Brand) -> compat::Brand {
    match b {
        Brand::Volkswagen => compat::Brand::Volkswagen,
        Brand::Skoda => compat::Brand::Skoda,
        Brand::Seat => compat::Brand::Seat,
        Brand::Cupra => compat::Brand::Cupra,
        Brand::Audi => compat::Brand::Audi,
    }
}

fn role(r: MediumRole) -> compat::MediumRole {
    match r {
        MediumRole::Toolbox => compat::MediumRole::Toolbox,
        MediumRole::Firmware => compat::MediumRole::Firmware,
        MediumRole::Maps => compat::MediumRole::Maps,
        MediumRole::Extras => compat::MediumRole::Extras,
    }
}

fn filesystem(f: Filesystem) -> compat::Filesystem {
    match f {
        Filesystem::Fat32 => compat::Filesystem::Fat32,
        Filesystem::Exfat => compat::Filesystem::Exfat,
        Filesystem::Ntfs => compat::Filesystem::Ntfs,
    }
}

fn severity(s: Severity) -> compat::Severity {
    match s {
        Severity::Info => compat::Severity::Info,
        Severity::Warning => compat::Severity::Warning,
        Severity::Danger => compat::Severity::Danger,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date() -> Date {
        Date::parse("2026-12-05").unwrap()
    }

    fn text() -> Text {
        Text {
            en: "x".into(),
            uk: "x".into(),
        }
    }

    fn content() -> Content {
        Content {
            families: vec![Family {
                id: "mib2_high".into(),
                name: text(),
                prefixes: vec!["MHI2".into()],
                suppliers: vec![Supplier::HarmanAisin],
                supported: true,
                media: None,
                sources: vec![],
                checked: date(),
                todo: None,
            }],
            packages: vec![Package {
                id: "maps".into(),
                kind: PackageKind::Maps,
                name: text(),
                version: "1".into(),
                files: vec![PackageFile {
                    name: "maps.7z".into(),
                    size: Some(10),
                    sha256: None,
                    unpack_root: None,
                    download_name: None,
                }],
                sources: vec![],
                compatible: Compatibility {
                    trains: vec!["MHI2_*".into()],
                    mu: vec![MuRange {
                        min: Some("MU1300".into()),
                        max: None,
                    }],
                    hardware: vec![],
                    exclude_trains: vec![],
                    exclude_hardware: vec![],
                    hardware_versions: vec![],
                },
                requires: vec![
                    Requirement::Package("toolbox".into()),
                    Requirement::MinBuild("P0480T".into()),
                ],
                medium: Medium {
                    role: MediumRole::Maps,
                    filesystem: Filesystem::Fat32,
                    min_size: Some(64),
                    max_size: None,
                    cluster_size: Some(4096),
                    mode: MediumMode::Clean,
                    replace: vec!["maps".into()],
                },
                procedure: Some("maps/install".into()),
                expert_only: true,
                warnings: vec!["issue".into()],
                expect: vec![],
                identity: vec![],
                logo_pack: None,
                release: None,
                verified: false,
                citations: vec![],
                checked: date(),
                todo: None,
            }],
            known_issues: vec![KnownIssue {
                id: "issue".into(),
                applies_to: AppliesTo {
                    brands: vec![Brand::Skoda],
                    package_kinds: vec![PackageKind::Maps],
                    ..AppliesTo::default()
                },
                symptom: text(),
                cause: text(),
                fix: text(),
                severity: Severity::Danger,
                codes: vec![],
                sources: vec![],
                checked: date(),
                verified: false,
            }],
            ..Content::default()
        }
    }

    #[test]
    fn converts_every_field_the_engine_reads() {
        let catalog = engine_catalog(&content()).unwrap();
        assert_eq!(
            catalog.families,
            [compat::FamilyInfo {
                id: "mib2_high".into(),
                supported: true
            }]
        );
        let p = &catalog.packages[0];
        assert_eq!(p.kind, compat::PackageKind::Maps);
        assert_eq!(p.files[0].size, Some(10));
        assert_eq!(p.compatible.mu[0].min, MuVersion::parse("MU1300").ok());
        assert_eq!(
            p.requires,
            [
                compat::Requirement::Package("toolbox".into()),
                compat::Requirement::MinBuild(CoreBuild::parse("P0480T").unwrap()),
            ]
        );
        assert_eq!(p.medium.mode, compat::MediumMode::Clean);
        assert_eq!(p.medium.cluster_size, Some(4096));
        assert!(p.expert_only);
        let issue = &catalog.known_issues[0];
        assert_eq!(issue.severity, compat::Severity::Danger);
        assert_eq!(issue.applies_to.brands, [compat::Brand::Skoda]);
    }

    #[test]
    fn invalid_values_are_reported() {
        let mut c = content();
        c.packages[0].compatible.mu[0].min = Some("1300x".into());
        assert!(matches!(
            engine_catalog(&c),
            Err(EngineError::MuVersion { .. })
        ));
        let mut c = content();
        c.packages[0].requires[1] = Requirement::MinBuild("nope".into());
        assert!(matches!(engine_catalog(&c), Err(EngineError::Build { .. })));
    }
}
