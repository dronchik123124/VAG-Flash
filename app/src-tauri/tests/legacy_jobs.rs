//! Jobs saved by the previous release (commit 0e5a32e), one per package
//! type, written by that release's own code rather than rebuilt from the
//! current structs.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use vagflash_app::garage::Car;
use vagflash_app::prepare::record::{FileRecord, JobRecord, PrepareStage, migrate};
use vagflash_catalog::Content;

fn content() -> Content {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data");
    vagflash_catalog::compile::load(&root).content
}

fn fixtures() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/legacy_jobs");
    let mut jobs: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "json")
                && !p.to_string_lossy().ends_with(".car.json")
        })
        .collect();
    jobs.sort();
    jobs
}

fn load(path: &Path) -> (JobRecord, Car) {
    let job =
        migrate(serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()).unwrap();
    let car = path.with_extension("car.json");
    let car: Car = serde_json::from_str(&std::fs::read_to_string(car).unwrap()).unwrap();
    (job, car)
}

#[test]
fn every_package_type_from_the_previous_release_still_resumes() {
    let content = content();
    let jobs = fixtures();
    let kinds: std::collections::BTreeSet<String> = jobs
        .iter()
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            name.split('-').next().unwrap().to_owned()
        })
        .collect();
    assert_eq!(
        kinds.into_iter().collect::<Vec<_>>(),
        ["firmware", "gracenote", "logos", "maps", "poi", "toolbox"]
    );
    for path in jobs {
        let (job, car) = load(&path);
        assert!(job.journey.is_none(), "{}", path.display());
        // P0780 made way for P810 on 2026-12-26; see the test below.
        if path.to_string_lossy().contains("maps-MH2P") {
            continue;
        }
        job.validate_recipe(&content, &car)
            .unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
    }
}

#[test]
fn a_job_for_a_replaced_package_says_so_until_its_card_is_written() {
    let content = content();
    let path = fixtures()
        .into_iter()
        .find(|p| p.to_string_lossy().contains("maps-MH2P"))
        .unwrap();
    let (mut job, car) = load(&path);
    assert_eq!(
        job.validate_recipe(&content, &car).unwrap_err().code,
        "prepare_package_replaced"
    );
    assert!(!job.follows_saved_plan());
    job.stage = PrepareStage::Steps;
    assert!(job.follows_saved_plan());
    let steps = vagflash_app::prepare::steps::steps(
        &job,
        &content,
        vagflash_app::prepare::steps::GuideLanguage::Uk,
    );
    assert!(!steps.unwrap().is_empty());
}

#[test]
fn an_old_job_holding_a_file_the_catalog_no_longer_vouches_for_is_stale() {
    let content = content();
    let path = fixtures()
        .into_iter()
        .find(|p| p.to_string_lossy().contains("toolbox-MST2"))
        .unwrap();
    let (mut job, car) = load(&path);
    // The olli991 file was downloaded and pinned before the checksum moved.
    assert_eq!(job.files.len(), 1);
    job.validate_recipe(&content, &car).unwrap();
    job.files[0].sha256 = "0".repeat(64);
    assert_eq!(
        job.validate_recipe(&content, &car).unwrap_err().code,
        "firmware_job_changed"
    );
}

fn digest<'a>(content: &'a mut Content, target: &str) -> &'a mut Option<String> {
    &mut content
        .builds
        .iter_mut()
        .find(|b| format!("{}_{}", b.train, b.code()).eq_ignore_ascii_case(target))
        .unwrap()
        .firmware
        .as_mut()
        .unwrap()
        .sha256
}

#[test]
fn an_old_firmware_job_is_stale_once_the_build_digest_changes() {
    let mut content = content();
    let path = fixtures()
        .into_iter()
        .find(|p| p.to_string_lossy().contains("firmware-MHI2"))
        .unwrap();
    let (mut job, car) = load(&path);
    let target = job.firmware_target().unwrap();
    let package = job.plan.recipe.packages[0].clone();
    // The archive was imported and maybe written before the catalog pinned
    // the release's checksum.
    job.files.push(FileRecord {
        package: package.id.clone(),
        name: package.files[0].name.clone(),
        size: 1,
        sha256: "a".repeat(64),
        verified: false,
    });
    *digest(&mut content, &target) = None;
    job.validate_recipe(&content, &car).unwrap();
    *digest(&mut content, &target) = Some("b".repeat(64));
    assert_eq!(
        job.validate_recipe(&content, &car).unwrap_err().code,
        "firmware_job_changed"
    );
    *digest(&mut content, &target) = Some("a".repeat(64));
    job.validate_recipe(&content, &car).unwrap();
}
