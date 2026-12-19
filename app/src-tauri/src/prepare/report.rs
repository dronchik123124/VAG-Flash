//! The opt-in success report: a prefilled GitHub issue (PLAN §3 item 16).
//! It carries the train, the packages, the result and the app version, and
//! nothing that identifies the user, the car or the drives.

use serde::{Deserialize, Serialize};
use vagflash_catalog::Content;

use super::plan::Goal;
use super::record::{JobRecord, PrepareOutcome};

pub const ISSUES_URL: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new");
pub const LABEL: &str = "report";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ReportView {
    pub title: String,
    pub body: String,
    pub url: String,
}

fn goal_name(goal: Goal) -> &'static str {
    match goal {
        Goal::Firmware => "firmware",
        Goal::Toolbox => "toolbox",
        Goal::Maps => "maps",
        Goal::Poi => "poi",
        Goal::Logos => "logos",
        Goal::StationDatabase => "station_database",
        Goal::Gracenote => "gracenote",
        Goal::Activation => "activation",
        Goal::RegionConversion => "region_conversion",
    }
}

fn outcome_name(outcome: Option<PrepareOutcome>) -> &'static str {
    match outcome {
        Some(PrepareOutcome::Success) => "success",
        Some(PrepareOutcome::Failed) => "failed",
        Some(PrepareOutcome::Cancelled) => "cancelled",
        None => "unfinished",
    }
}

/// Characters outside RFC 3986's unreserved set are percent-encoded.
pub fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Report text in English, since it goes to a public English issue tracker.
pub fn report(record: &JobRecord, content: &Content) -> ReportView {
    let result = outcome_name(record.outcome);
    let title = format!("Report: {} {}", record.train_before, result);
    let mut body = String::new();
    body.push_str(&format!("Train: {}\n", record.train_before));
    if let Some(build) = &record.plan.recipe.target_build {
        body.push_str(&format!("Target build: {build}\n"));
    }
    let goals: Vec<&str> = record.goals.iter().map(|g| goal_name(*g)).collect();
    body.push_str(&format!("Goals: {}\n", goals.join(", ")));
    body.push_str(&format!("Result: {result}\n"));
    body.push_str(&format!("App version: {}\n", record.app_version));
    body.push_str(&format!("Catalog: {}\n", content_version(content)));
    body.push_str("\nPackages:\n");
    for package in &record.plan.recipe.packages {
        body.push_str(&format!("- {} {}\n", package.id, package.version));
        for file in record.files.iter().filter(|f| f.package == package.id) {
            body.push_str(&format!("  - {} sha256:{}\n", file.name, file.sha256));
        }
    }
    let url = format!(
        "{ISSUES_URL}?title={}&body={}&labels={LABEL}",
        encode(&title),
        encode(&body)
    );
    ReportView { title, body, url }
}

// The catalog content carries no version of its own; the number of entries
// is enough to tell old reports from new ones without a timestamp.
fn content_version(content: &Content) -> String {
    format!(
        "{} packages, {} procedures",
        content.packages.len(),
        content.procedures.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prepare::plan::Planned;
    use crate::prepare::record::{DriveRecord, FileRecord};
    use vagflash_core::compat::{
        Filesystem, Medium, MediumMode, MediumRole, PackageKind, Reason, Recipe, RecipePackage,
    };
    use vagflash_core::media_plan::MediaPlan;

    fn record() -> JobRecord {
        let recipe = Recipe {
            packages: vec![RecipePackage {
                id: "mib_toolbox_v3_6_0".into(),
                kind: PackageKind::Toolbox,
                version: "V3.6.0".into(),
                reason: Reason::Goal,
                files: vec![],
                medium: Medium {
                    role: MediumRole::Toolbox,
                    filesystem: Filesystem::Fat32,
                    min_size: None,
                    max_size: None,
                    cluster_size: None,
                    mode: MediumMode::Format,
                },
                procedure: None,
                expert_only: false,
            }],
            ..Recipe::default()
        };
        let mut job = JobRecord::new(
            "0b6a3f1e-3c1f-4c55-9a0e-2f0b8c1d2e3f".into(),
            "car-uuid-should-not-leak".into(),
            "MHI2_ER_VWG11_K4526".into(),
            vec![Goal::Toolbox],
            false,
            Planned {
                recipe,
                media: MediaPlan::default(),
                procedures: vec![],
            },
            "2026-12-05T10:00:00Z",
        );
        job.files.push(FileRecord {
            package: "mib_toolbox_v3_6_0".into(),
            name: "M.I.B._More-Incredible-Bash-3.6.0.zip".into(),
            size: 10,
            sha256: "ab".repeat(32),
            verified: false,
        });
        job.drives.push(DriveRecord {
            index: 0,
            label: Some("VFLASH_TB".into()),
            size: Some(31_037_849_600),
            manual: false,
            verified: true,
            at: "2026-12-05T10:30:00Z".into(),
        });
        job.finish(PrepareOutcome::Success, "2026-12-05T11:00:00Z");
        job
    }

    #[test]
    fn body_has_train_packages_result_and_version_only() {
        let r = report(&record(), &Content::default());
        assert_eq!(r.title, "Report: MHI2_ER_VWG11_K4526 success");
        assert!(r.body.contains("Train: MHI2_ER_VWG11_K4526\n"));
        assert!(r.body.contains("- mib_toolbox_v3_6_0 V3.6.0\n"));
        assert!(r.body.contains("Result: success\n"));
        assert!(
            r.body
                .contains(&format!("App version: {}\n", env!("CARGO_PKG_VERSION")))
        );
        assert!(r.body.contains(&format!("sha256:{}", "ab".repeat(32))));
    }

    #[test]
    fn body_has_no_ids_paths_names_or_drive_details() {
        let r = report(&record(), &Content::default());
        for leak in [
            "car-uuid-should-not-leak",
            "0b6a3f1e",
            "VFLASH_TB",
            "31037849600",
            "/Users",
            "C:\\",
            "2026-12-05T",
        ] {
            assert!(!r.body.contains(leak), "{leak} in {}", r.body);
            assert!(!r.url.contains(&encode(leak)), "{leak} in url");
        }
    }

    #[test]
    fn url_is_a_prefilled_issue() {
        let r = report(&record(), &Content::default());
        assert!(r.url.starts_with(&format!(
            "{}/issues/new?title=Report%3A%20MHI2_ER_VWG11_K4526",
            env!("CARGO_PKG_REPOSITORY")
        )));
        assert!(r.url.ends_with("&labels=report"));
        assert!(!r.url.contains(' ') && !r.url.contains('\n'));
    }

    #[test]
    fn encoding() {
        assert_eq!(encode("a b&c=d\n+é"), "a%20b%26c%3Dd%0A%2B%C3%A9");
        assert_eq!(encode("MHI2_ER-1.0~"), "MHI2_ER-1.0~");
    }
}
