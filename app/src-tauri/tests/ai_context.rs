//! The assistant's context from the real catalog: grounded, citable, and
//! without anything personal.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use vagflash_app::ai::context::{CarFacts, Input, build, exact_issues};
use vagflash_app::garage::Car;
use vagflash_app::prepare::plan::{Goal, plan_for};
use vagflash_app::prepare::record::{JobRecord, now};
use vagflash_app::prepare::steps::GuideLanguage;
use vagflash_catalog::Content;
use vagflash_catalog::types::Brand;

fn content() -> Content {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data");
    vagflash_catalog::compile::load(&dir).content
}

fn job(content: &Content) -> JobRecord {
    let car = Car {
        id: "3f8f7f61-4a4b-4f71-9f0c-8b9a2d1c0e5a".into(),
        name: "Private name".into(),
        brand: Some(Brand::Volkswagen),
        model: None,
        year: None,
        train: "MHI2_ER_VWG11_K3342".into(),
        mu_version: None,
        hardware_part_number: None,
        hardware_version: None,
        navigation: None,
        nav_button: None,
        component_versions: Default::default(),
        notes: "VIN SAMPLEVN000000001".into(),
        created: now(),
        updated: now(),
    };
    let goals = vec![Goal::Toolbox];
    let planned = plan_for(content, &car, &goals, false).unwrap();
    JobRecord::new(
        "0b6a3f1e-3c1f-4c55-9a0e-2f0b8c1d2e3f".into(),
        car.id,
        car.train,
        goals,
        false,
        planned,
        &now(),
    )
}

#[test]
fn job_context_has_recipe_steps_and_only_catalog_links() {
    let content = content();
    let job = job(&content);
    let built = build(
        &content,
        Input {
            language: GuideLanguage::Uk,
            car: None,
            job: Some(&job),
            problem: None,
        },
    )
    .unwrap();
    let doc: serde_json::Value = serde_json::from_str(&built.json).unwrap();
    assert_eq!(doc["language"], "uk");
    assert_eq!(doc["unit"]["train"], "MHI2_ER_VWG11_K3342");
    assert_eq!(doc["unit"]["family"], "mib2_high");
    assert!(!doc["recipe"]["packages"].as_array().unwrap().is_empty());
    assert!(!doc["recipe"]["steps"].as_array().unwrap().is_empty());
    assert!(!doc["toolboxes"].as_array().unwrap().is_empty());
    assert!(!built.links.is_empty());
    assert!(built.links.iter().all(|l| l.starts_with("https://")));
    assert!(!built.json.contains("Private name"));
    assert!(!built.json.contains("SAMPLEVN"));
    assert!(!built.json.contains(&job.car_id));
    assert!(!built.json.contains(&job.id));
}

#[test]
fn explanation_context_carries_the_step_and_its_recovery() {
    let content = content();
    let job = job(&content);
    let general = build(
        &content,
        Input {
            language: GuideLanguage::En,
            car: None,
            job: Some(&job),
            problem: None,
        },
    )
    .unwrap();
    let step = general.step_keys[0].clone();
    let built = build(
        &content,
        Input {
            language: GuideLanguage::En,
            car: None,
            job: Some(&job),
            problem: Some((Some(step.clone()), Some("SAMPLEVN000000001 E42".into()))),
        },
    )
    .unwrap();
    let doc: serde_json::Value = serde_json::from_str(&built.json).unwrap();
    assert_eq!(doc["problem"]["step"]["key"], step);
    assert_eq!(doc["problem"]["code"], "[VIN removed] E42");
}

#[test]
fn car_without_job_filters_issues_by_family() {
    let content = content();
    let built = build(
        &content,
        Input {
            language: GuideLanguage::En,
            car: Some(CarFacts {
                train: "MST2_EU_VW_ZR_P0480T".into(),
                brand: Some(Brand::Volkswagen),
                mu_version: None,
            }),
            job: None,
            problem: None,
        },
    )
    .unwrap();
    let doc: serde_json::Value = serde_json::from_str(&built.json).unwrap();
    assert!(doc.get("recipe").is_none());
    let ids: Vec<&str> = doc["known_issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    // An MHI2-only issue is not offered for an MST2 unit.
    assert!(!ids.contains(&"maps_refused_ukrainian_language"));
}

#[test]
fn known_error_code_is_found_without_the_api() {
    let content = content();
    let found = exact_issues(&content, " speech-check ");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "maps_refused_ukrainian_language");
    assert!(exact_issues(&content, "speech").is_empty());
    assert!(exact_issues(&content, "").is_empty());
}
