//! What the assistant sees of the real catalog and garage: enough to answer,
//! citable, and nothing personal.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;
use vagflash_app::ai::tools;
use vagflash_app::garage::Car;
use vagflash_app::help::exact_issues;
use vagflash_app::prepare::plan::{Goal, plan_for};
use vagflash_app::prepare::record::{JobRecord, now};
use vagflash_app::prepare::steps::{GuideLanguage, steps};
use vagflash_catalog::Content;
use vagflash_catalog::types::{Brand, PackageKind};

fn content() -> Content {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data");
    vagflash_catalog::compile::load(&dir).content
}

fn car(train: &str) -> Car {
    Car {
        id: "3f8f7f61-4a4b-4f71-9f0c-8b9a2d1c0e5a".into(),
        name: "Touran SAMPLEVN000000001".into(),
        brand: Some(Brand::Volkswagen),
        model: Some("Touran".into()),
        year: Some(2017),
        train: train.into(),
        mu_version: None,
        hardware_part_number: None,
        hardware_version: None,
        navigation: Some(true),
        nav_button: None,
        component_versions: Default::default(),
        notes: "Private note".into(),
        created: now(),
        updated: now(),
    }
}

#[test]
fn a_car_shows_dates_reasons_and_no_personal_data() {
    let content = content();
    let car = car("MST2_EU_VW_ZR_P0478T");
    let out = tools::car_detail(&content, &car, false, GuideLanguage::Uk);
    assert_eq!(
        out["firmware"]["latest_compatible"]["confidence"],
        "documented"
    );
    assert_eq!(
        out["firmware"]["latest_compatible"]["train"],
        "MST2_EU_VW_ZR_P0480T"
    );
    let maps = out["goals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["goal"] == "maps")
        .unwrap();
    assert_eq!(maps["state"], "available");
    for package in maps["packages"].as_array().unwrap() {
        assert!(package["published"].is_string(), "{package}");
        assert!(package["download_size"].is_string());
    }
    let text = out.to_string();
    assert!(!text.contains("SAMPLEVN"), "{text}");
    assert!(!text.contains("Private note"));
}

#[test]
fn every_goal_state_is_explained() {
    let content = content();
    for train in [
        "MST2_EU_VW_E0220D",
        "MST2_EU_VW_ZR_P0369T",
        "MHI2_ER_VWG11_P2125",
        "MHI2Q_ER_AUG22_P5092",
        "MOI3_EU_VW_R9690L",
        "MH2p_ER_AUG35_P2718",
    ] {
        let mut car = car(train);
        car.navigation = None;
        let out = tools::car_detail(&content, &car, false, GuideLanguage::En);
        for goal in out["goals"].as_array().unwrap() {
            assert_ne!(goal["meaning"], "", "{train}: {goal}");
        }
    }
}

#[test]
fn a_job_lists_its_steps_and_only_catalog_links() {
    let content = content();
    let car = car("MHI2_ER_VWG11_K3342");
    let goals = vec![Goal::Toolbox];
    let planned = plan_for(&content, &car, &goals, false).unwrap();
    let job = JobRecord::new(
        "0b6a3f1e-3c1f-4c55-9a0e-2f0b8c1d2e3f".into(),
        car.id.clone(),
        car.train.clone(),
        goals,
        false,
        planned,
        &now(),
    );
    let steps = steps(&job, &content, GuideLanguage::Uk).unwrap();
    let out = tools::job_detail(
        &content,
        &job.view(&content),
        &steps,
        std::slice::from_ref(&car),
        GuideLanguage::Uk,
    );
    assert_eq!(out["steps"].as_array().unwrap().len(), steps.len());
    assert_eq!(out["files_ready"], "0 of 1");
    let mut links = BTreeSet::new();
    tools::links(&out, &mut links);
    assert!(!links.is_empty());
    assert!(!out.to_string().contains("Private note"));
}

#[test]
fn help_is_found_by_everyday_words_in_both_languages() {
    let content = content();
    let first = |query: &str| {
        let out = tools::search_help(&content, query, None, false, GuideLanguage::Uk);
        out["guides"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert!(
        first("як оновити карти навігації")
            .iter()
            .any(|g| g.starts_with("maps/"))
    );
    assert!(first("install maps").iter().any(|g| g.starts_with("maps/")));
    assert!(
        first("логотипи радіо")
            .iter()
            .any(|g| g.starts_with("logos/"))
    );
    assert!(first("zzzz").is_empty());

    let out = tools::search_help(&content, "speech check", None, false, GuideLanguage::En);
    let codes = &out["known_problems"][0]["codes"];
    assert!(codes.to_string().contains("Speech_Check"), "{out}");
}

#[test]
fn guides_read_without_placeholders_and_hide_expert_ones() {
    let content = content();
    for guide in &content.procedures {
        let read = tools::read_guide(&content, &guide.id, false, GuideLanguage::En);
        if guide.expert_only {
            assert!(read.is_err(), "{}", guide.id);
            continue;
        }
        let read = read.unwrap();
        assert!(!read["steps"].as_array().unwrap().is_empty());
        for step in read["steps"].as_array().unwrap() {
            assert!(!step["text"].as_str().unwrap().contains(['{', '}']));
        }
    }
}

#[test]
fn a_branch_listing_says_what_is_known_about_each_step() {
    let content = content();
    let out = tools::list_firmware(&content, "MST2_EU_VW_E0220D", GuideLanguage::En).unwrap();
    let builds = out["builds"].as_array().unwrap();
    let of = |code: &str| -> &Value { builds.iter().find(|b| b["build"] == code).unwrap() };
    assert_eq!(
        of("P0883D")["from_the_given_build"]["status"],
        "do not install"
    );
    assert!(tools::list_firmware(&content, "nonsense", GuideLanguage::En).is_err());
}

#[test]
fn every_map_package_in_the_catalog_has_a_date() {
    let content = content();
    let out = tools::browse(&content, PackageKind::Maps, GuideLanguage::Uk);
    let maps = out.as_array().unwrap();
    assert!(!maps.is_empty());
    assert!(maps.iter().all(|m| m["published"].is_string()));
}

#[test]
fn tool_definitions_leave_out_drives_writes_and_activation() {
    let json = serde_json::to_string(&tools::definitions()).unwrap();
    for word in ["activation", "format_drive", "write_drive", "erase"] {
        assert!(!json.contains(word), "{word}");
    }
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
