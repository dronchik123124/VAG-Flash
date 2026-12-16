//! Plans and renders the steps of the real catalog for sample trains, so a
//! broken template variable or condition in `catalog/data` fails here and not
//! in the car.

use std::path::Path;

use vagflash_app::garage::Car;
use vagflash_app::prepare::plan::{Goal, goals_for, plan_for};
use vagflash_app::prepare::record::{JobRecord, now};
use vagflash_app::prepare::steps::{GuideLanguage, steps};
use vagflash_catalog::Content;
use vagflash_catalog::types::Brand;

fn content() -> Content {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data");
    let loaded = vagflash_catalog::compile::load(&dir);
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    loaded.content
}

fn car(train: &str, brand: Brand) -> Car {
    Car {
        id: "3f8f7f61-4a4b-4f71-9f0c-8b9a2d1c0e5a".into(),
        name: "Sample".into(),
        brand: Some(brand),
        model: None,
        year: None,
        train: train.into(),
        mu_version: None,
        hardware_part_number: None,
        notes: String::new(),
        created: now(),
        updated: now(),
    }
}

fn render(content: &Content, car: &Car, goals: &[Goal], expert: bool) -> Vec<String> {
    let planned = plan_for(content, car, goals, expert)
        .unwrap_or_else(|e| panic!("{} {goals:?}: {e:?}", car.train));
    let record = JobRecord::new(
        "0b6a3f1e-3c1f-4c55-9a0e-2f0b8c1d2e3f".into(),
        car.id.clone(),
        car.train.clone(),
        goals.to_vec(),
        expert,
        planned,
        &now(),
    );
    let mut keys = Vec::new();
    for language in [GuideLanguage::En, GuideLanguage::Uk] {
        let rendered = steps(&record, content, language)
            .unwrap_or_else(|e| panic!("{} {goals:?} {language:?}: {e:?}", car.train));
        assert!(!rendered.is_empty(), "{} {goals:?}: no steps", car.train);
        for step in &rendered {
            assert!(!step.text.trim().is_empty(), "{}: empty text", step.key);
            assert!(
                !step.text.contains('{'),
                "{}: unrendered {}",
                step.key,
                step.text
            );
        }
        keys = rendered.into_iter().map(|s| s.key).collect();
    }
    keys
}

#[test]
fn mhi2_toolbox_and_maps() {
    let content = content();
    let vw = car("MHI2_ER_VWG11_K4526", Brand::Volkswagen);
    let keys = render(&content, &vw, &[Goal::Toolbox], false);
    assert!(keys.iter().any(|k| k.starts_with("toolbox/mib-install/")));
    let keys = render(&content, &vw, &[Goal::Maps], false);
    assert!(keys.iter().any(|k| k.starts_with("maps/mhi2-install/")));
}

#[test]
fn mhi2q_toolbox() {
    let content = content();
    let audi = car("MHI2Q_ER_AUG22_P5092", Brand::Audi);
    let keys = render(&content, &audi, &[Goal::Toolbox], false);
    assert!(keys.iter().any(|k| k.starts_with("toolbox/mib-install/")));
}

#[test]
fn mst2_toolbox_and_maps() {
    let content = content();
    let vw = car("MST2_EU_VW_ZR_P0480T", Brand::Volkswagen);
    let keys = render(&content, &vw, &[Goal::Toolbox], false);
    let developer = keys
        .iter()
        .position(|k| k.starts_with("developer-mode/5f/"));
    let install = keys
        .iter()
        .position(|k| k.starts_with("toolbox/olli991-install/"));
    assert!(developer.is_some() && install.is_some() && developer < install);
    let keys = render(&content, &vw, &[Goal::Maps], false);
    assert!(keys.iter().any(|k| k.starts_with("maps/mst2-install/")));
}

#[test]
fn region_conversion_is_expert_only() {
    let content = content();
    let vw = car("MHI2_US_VWG11_K4526", Brand::Volkswagen);
    let error = plan_for(&content, &vw, &[Goal::RegionConversion], false).unwrap_err();
    assert_eq!(error.code, "recipe_needs_expert_mode");
    let keys = render(&content, &vw, &[Goal::RegionConversion], true);
    assert!(
        keys.iter()
            .any(|k| k.starts_with("region-conversion/mhi2/"))
    );
}

#[test]
fn poi_for_mib2_high_and_standard_but_not_mib25() {
    let content = content();
    let vw = car("MHI2_ER_VWG11_K4526", Brand::Volkswagen);
    let keys = render(&content, &vw, &[Goal::Poi], false);
    assert!(keys.iter().any(|k| k.starts_with("poi/install/")));
    let mst2 = car("MST2_EU_VW_ZR_P0480T", Brand::Volkswagen);
    let keys = render(&content, &mst2, &[Goal::Poi], false);
    assert!(keys.iter().any(|k| k.starts_with("poi/install/")));
    // Audi MHI2 gets its own package, not the VW one.
    let audi_high = car("MHI2_ER_AU37X_P5089", Brand::Audi);
    let planned = plan_for(&content, &audi_high, &[Goal::Poi], false).unwrap();
    let ids: Vec<_> = planned
        .recipe
        .packages
        .iter()
        .filter(|p| p.id.starts_with("chefranov_poi"))
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(ids, ["chefranov_poi_audi"]);
    // MIB2.5 units do not support personal POI.
    let audi = car("MHI2Q_ER_AUG22_P5092", Brand::Audi);
    assert!(plan_for(&content, &audi, &[Goal::Poi], false).is_err());
}

#[test]
fn gracenote_for_mhi2_and_mhi2q_but_not_mib2_standard() {
    let content = content();
    for train in ["MHI2_ER_VWG11_K4526", "MHI2Q_ER_AUG22_P5092"] {
        let keys = render(
            &content,
            &car(train, Brand::Volkswagen),
            &[Goal::Gracenote],
            false,
        );
        assert!(
            keys.iter().any(|k| k.starts_with("gracenote/install/")),
            "{train}"
        );
    }
    let mst2 = car("MST2_EU_VW_ZR_P0480T", Brand::Volkswagen);
    assert!(plan_for(&content, &mst2, &[Goal::Gracenote], false).is_err());
}

#[test]
fn mib3_maps_and_logos_by_supplier() {
    let content = content();
    let lg = car("MOI3_EU_VW_R9690L", Brand::Volkswagen);
    let keys = render(&content, &lg, &[Goal::Maps], false);
    assert!(keys.iter().any(|k| k.starts_with("maps/mib3-install/")));
    let planned = plan_for(&content, &lg, &[Goal::Maps], false).unwrap();
    let drive = &planned.media.drives[0];
    assert_eq!(drive.filesystem, vagflash_core::compat::Filesystem::Exfat);
    assert!(vagflash_app::prepare::plan::writable(drive));

    for (train, package) in [
        ("MOI3_EU_VW_R9690L", "mib3_logos_lge_v1_31_70"),
        ("MOI3_EU_VWMQB_P33000P", "mib3_logos_jnd_v1_31_70"),
    ] {
        let unit = car(train, Brand::Volkswagen);
        let keys = render(&content, &unit, &[Goal::Logos], false);
        assert!(keys.iter().any(|k| k.starts_with("logos/mib3-station-db/")));
        let planned = plan_for(&content, &unit, &[Goal::Logos], false).unwrap();
        let ids: Vec<_> = planned.recipe.packages.iter().map(|p| &p.id).collect();
        assert_eq!(ids, [package], "{train}");
    }
    // phonostar names VW units only.
    let skoda = car("MOI3_EU_SK_R9410L", Brand::Skoda);
    assert!(plan_for(&content, &skoda, &[Goal::Logos], false).is_err());
}

#[test]
fn mmi3g_toolkit_card_is_capped_at_sdhc() {
    let content = content();
    for train in [
        "HNav_US_K0133_3",
        "HN+_US_AU3G_K0942_6",
        "HN+R_EU_AU_K0942_4",
    ] {
        let audi = car(train, Brand::Audi);
        let keys = render(&content, &audi, &[Goal::Toolbox], false);
        assert!(
            keys.iter()
                .any(|k| k.starts_with("toolbox/mmi3g-toolkit-install/")),
            "{train}"
        );
        let planned = plan_for(&content, &audi, &[Goal::Toolbox], false).unwrap();
        assert_eq!(planned.media.drives[0].max_size, Some(32 << 30), "{train}");
    }
    let basic = car("BBT_EU_P0029_D1", Brand::Audi);
    assert!(plan_for(&content, &basic, &[Goal::Toolbox], false).is_err());
    let maps = plan_for(
        &content,
        &car("HN+_US_AU3G_K0942_6", Brand::Audi),
        &[Goal::Maps],
        false,
    );
    assert!(maps.is_err());
}

#[test]
fn mh2p_modkit() {
    let content = content();
    let audi = car("MH2p_ER_AU_P2873", Brand::Audi);
    let keys = render(&content, &audi, &[Goal::Toolbox], false);
    assert!(
        keys.iter()
            .any(|k| k.starts_with("toolbox/mh2p-modkit-install/"))
    );
}

#[test]
fn activation_is_offered_for_delphi_in_expert_mode_only() {
    let content = content();
    let tech = car("MST2_EU_VW_ZR_P0480T", Brand::Volkswagen);

    let tech_goals = goals_for(&content, &tech, true);
    assert!(tech_goals.available.contains(&Goal::Toolbox));
    assert!(!tech_goals.available.contains(&Goal::Activation));
    let delphi = car("MST2_EU_VW_P0883D", Brand::Volkswagen);
    assert!(plan_for(&content, &delphi, &[Goal::Activation, Goal::Toolbox], true).is_err());
    let off = goals_for(&content, &delphi, false);
    assert!(
        !off.available.contains(&Goal::Activation),
        "{:?}",
        off.available
    );

    let on = goals_for(&content, &delphi, true);
    assert_eq!(on.available, [Goal::Activation]);
    assert!(
        on.available.contains(&Goal::Activation),
        "{:?}",
        on.available
    );

    // The activation goal plans and renders, with no codes in the steps.
    let keys = render(&content, &delphi, &[Goal::Activation], true);
    assert!(keys.iter().any(|k| k.starts_with("activation/congo/")));

    // Not for Audi MHI2Q (Harman): no activation package fits.
    let audi = goals_for(&content, &car("MHI2Q_ER_AUG22_P5092", Brand::Audi), true);
    assert!(
        !audi.available.contains(&Goal::Activation),
        "{:?}",
        audi.available
    );
}

#[test]
fn goals_follow_the_unit() {
    let content = content();

    let delphi = goals_for(&content, &car("MST2_US_VW_P0635D", Brand::Skoda), false);
    assert!(delphi.available.is_empty(), "{:?}", delphi.available);
    assert_eq!(
        delphi.blocked.map(|e| e.code),
        Some("recipe_supplier_not_supported".to_owned())
    );

    let mib3 = goals_for(
        &content,
        &car("MOI3_EU_VW_R9690L", Brand::Volkswagen),
        false,
    );
    assert!(mib3.blocked.is_none());
    assert!(
        !mib3.available.contains(&Goal::Toolbox),
        "{:?}",
        mib3.available
    );
    assert!(mib3.available.contains(&Goal::Maps), "{:?}", mib3.available);

    let technisat = goals_for(
        &content,
        &car("MST2_EU_VW_ZR_P0480T", Brand::Volkswagen),
        false,
    );
    assert!(
        technisat.available.contains(&Goal::Toolbox),
        "{:?}",
        technisat.available
    );
    assert!(!technisat.available.contains(&Goal::RegionConversion));
    assert!(!technisat.available.contains(&Goal::Gracenote));
}

#[test]
fn firmware_and_toolbox_sources_are_distinct_and_follow_the_train() {
    let content = content();
    for (train, brand, expected) in [
        ("MHI2_ER_AUG22_S2116", Brand::Audi, "K2161"),
        ("MHI2_ER_AU57x_P3634", Brand::Audi, "K3663"),
        ("MHI2_ER_SKG11_P2104", Brand::Skoda, "K3343"),
        ("MST2_EU_VW_ZR_P0478T", Brand::Volkswagen, "P0480T"),
        ("MST2_EU_SK_ZR_P0478T", Brand::Skoda, "P0480T"),
    ] {
        let unit = car(train, brand);
        assert!(
            goals_for(&content, &unit, false)
                .available
                .contains(&Goal::Firmware)
        );
        let plan = plan_for(&content, &unit, &[Goal::Firmware], false).unwrap();
        assert_eq!(
            plan.recipe.target_build,
            vagflash_core::Build::parse(expected)
        );
        let pkg = content
            .packages
            .iter()
            .find(|p| p.id == plan.recipe.packages[0].id)
            .unwrap();
        assert_eq!(
            pkg.sources
                .iter()
                .map(|s| s.source.as_str())
                .collect::<Vec<_>>(),
            ["mibsolution", "mibvault"]
        );
        let record = JobRecord::new(
            uuid::Uuid::new_v4().to_string(),
            unit.id,
            unit.train,
            vec![Goal::Firmware],
            false,
            plan,
            &now(),
        );
        for language in [GuideLanguage::En, GuideLanguage::Uk] {
            assert!(
                steps(&record, &content, language)
                    .unwrap()
                    .iter()
                    .any(|s| s.text.contains(expected))
            );
        }
    }
    for (train, brand) in [
        ("MHI2Q_ER_AUG22_P5092", Brand::Audi),
        ("MHI2Q_US_AUG22_P5145", Brand::Audi),
        ("MHI2_ER_AUG22_K2161", Brand::Audi),
        ("MHI2_ER_AUG22_K3346", Brand::Audi),
        ("MHI2_ER_VWG11_K4526", Brand::Volkswagen),
        ("MHI2_ER_VWG11_P2125", Brand::Volkswagen),
        ("MST2_EU_VW_ZR_P0369T", Brand::Volkswagen),
        ("MST2_EU_VW_ZR_P0480T", Brand::Volkswagen),
        ("MST2_EU_VW_ZR_P0478T", Brand::Skoda),
        ("MST2_EU_VW_PQ_P0478T", Brand::Volkswagen),
        ("MST2_EU_VW_ZR_P0478D", Brand::Volkswagen),
    ] {
        let unit = car(train, brand);
        assert!(
            !goals_for(&content, &unit, true)
                .available
                .contains(&Goal::Firmware),
            "{train}"
        );
        assert!(
            plan_for(&content, &unit, &[Goal::Firmware], true)
                .map_or(true, |p| p.recipe.target_build.is_none())
        );
    }
    let tech = car("MST2_EU_VW_ZR_P0480T", Brand::Volkswagen);
    let p = plan_for(&content, &tech, &[Goal::Toolbox], false).unwrap();
    let toolbox = content
        .packages
        .iter()
        .find(|p1| p1.id == p.recipe.packages[0].id)
        .unwrap();
    assert!(
        toolbox.sources[0]
            .url
            .starts_with("https://github.com/olli991/mib-std2-pq-zr-toolbox/releases/download/")
    );
    assert!(toolbox.files[0].sha256.is_some());
    assert_eq!(
        plan_for(&content, &tech, &[Goal::Logos], false)
            .unwrap()
            .recipe
            .packages[0]
            .id,
        "ua_radio_logos"
    );
    let audi = car("MHI2Q_ER_AUG22_P5092", Brand::Audi);
    assert_eq!(
        plan_for(&content, &audi, &[Goal::Logos], false)
            .unwrap()
            .recipe
            .packages[0]
            .id,
        "audi_rsdb"
    );
    assert_eq!(
        plan_for(&content, &audi, &[Goal::Gracenote], false)
            .unwrap()
            .recipe
            .packages[0]
            .version,
        "v26"
    );
}

#[test]
fn browser_plan_binds_only_the_first_step_of_a_documented_path() {
    use vagflash_catalog::types::TransitionStatus;
    let mut fixture = content();
    let car = car("MHI2_ER_SKG11_P0260", Brand::Skoda);
    assert!(plan_for(&fixture, &car, &[Goal::Firmware], false).is_err());
    // Simulate a future review of the missing first manifest in memory.
    let first = fixture
        .builds
        .iter_mut()
        .find(|b| b.train == "MHI2_ER_SKG11" && b.code() == "P0260")
        .unwrap();
    let step = first
        .firmware
        .as_mut()
        .unwrap()
        .transitions
        .iter_mut()
        .find(|e| e.to == "P2104")
        .unwrap();
    assert_eq!(step.status, TransitionStatus::Reported);
    step.status = TransitionStatus::Documented;
    let plan = plan_for(&fixture, &car, &[Goal::Firmware], false).unwrap();
    assert_eq!(plan.recipe.packages.len(), 1);
    assert_eq!(
        plan.recipe.target_build,
        vagflash_core::Build::parse("P2104")
    );
    assert_eq!(
        plan.recipe
            .firmware_path
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["P2104", "K3343"]
    );
}

#[test]
fn q5_guidance_follows_the_current_region() {
    let content = content();
    let us = car("MHI2Q_US_AUG22_P5145", Brand::Audi);
    let eu = car("MHI2Q_ER_AUG22_P5092", Brand::Audi);
    assert!(
        !goals_for(&content, &eu, true)
            .available
            .contains(&Goal::RegionConversion)
    );
    assert!(
        !goals_for(&content, &us, true)
            .available
            .contains(&Goal::Gracenote)
    );
    assert!(
        render(&content, &us, &[Goal::RegionConversion], true)
            .iter()
            .any(|k| k.ends_with("/q5_train"))
    );
    assert!(
        render(&content, &eu, &[Goal::Gracenote], false)
            .iter()
            .any(|k| k.ends_with("/q5_cockpit"))
    );
    for unit in [us, eu] {
        // Exercise the Q5 guide with a synthetic future release, independent of real availability.
        use vagflash_catalog::types::{Transition, TransitionStatus};
        let mut fixture = content.clone();
        let source = fixture
            .builds
            .iter_mut()
            .find(|b| format!("{}_{}", b.train, b.code()) == unit.train)
            .unwrap();
        let mut future = source.clone();
        future.number = "6000".into();
        future.mu_version = Some("MU9999".into());
        source
            .firmware
            .as_mut()
            .unwrap()
            .transitions
            .push(Transition {
                to: "P6000".into(),
                status: TransitionStatus::Documented,
                sources: source.sources.clone(),
                checked: source.checked.clone(),
                reason: "Synthetic".into(),
            });
        fixture.builds.push(future);
        let plan = plan_for(&fixture, &unit, &[Goal::Firmware], false).unwrap();
        assert!(plan.recipe.warnings.iter().any(|w| w.id == "q5_svm_1555"));
        assert_eq!(
            plan.recipe.target_build,
            vagflash_core::Build::parse("P6000")
        );
        let record = JobRecord::new(
            uuid::Uuid::new_v4().to_string(),
            unit.id,
            unit.train,
            vec![Goal::Firmware],
            false,
            plan,
            &now(),
        );
        for lang in [GuideLanguage::En, GuideLanguage::Uk] {
            let view = steps(&record, &content, lang).unwrap();
            assert!(view.iter().any(|s| s.id == "q5_language"));
            assert!(view.iter().any(|s| s.text.contains("1555")));
        }
    }
}

#[test]
fn audi_extras_get_distinct_cards_and_matching_step_labels() {
    let content = content();
    let unit = car("MHI2_ER_AUG22_K3346", Brand::Audi);
    let goals = vec![Goal::Poi, Goal::Logos, Goal::Gracenote];
    let plan = plan_for(&content, &unit, &goals, false).unwrap();
    let drives = &plan.media.drives;
    assert_eq!(drives.len(), 3);
    assert_eq!(
        drives
            .iter()
            .map(|d| d.label.clone().unwrap())
            .collect::<std::collections::HashSet<_>>()
            .len(),
        3
    );
    let label = drives
        .iter()
        .find(|d| d.packages == ["audi_rsdb"])
        .unwrap()
        .label
        .clone()
        .unwrap();
    let record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        unit.id,
        unit.train,
        goals,
        false,
        plan,
        &now(),
    );
    for lang in [GuideLanguage::En, GuideLanguage::Uk] {
        let view = steps(&record, &content, lang).unwrap();
        assert!(
            view.iter()
                .any(|s| s.procedure == "logos/audi-rsdb" && s.text.contains(&label))
        );
    }
}

#[test]
fn saved_logo_changes_require_only_the_affected_card_again() {
    use vagflash_app::prepare::record::{DriveRecord, PrepareStage};
    let content = content();
    let unit = car("MST2_EU_VW_ZR_P0480T", Brand::Volkswagen);
    let goals = vec![Goal::Toolbox, Goal::Logos];
    let plan = plan_for(&content, &unit, &goals, false).unwrap();
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        unit.id,
        unit.train,
        goals,
        false,
        plan,
        &now(),
    );
    record.stage = PrepareStage::Drives;
    record
        .select_logos(&content, vec!["a.png".into(), "b.png".into()])
        .unwrap();
    for index in 0..record.plan.media.drives.len() {
        record.record_drive(DriveRecord {
            index: index as u32,
            label: None,
            size: None,
            manual: false,
            verified: true,
            at: now(),
        });
    }
    let mut record: JobRecord =
        serde_json::from_str(&serde_json::to_string(&record).unwrap()).unwrap();
    record
        .select_logos(&content, vec!["b.png".into(), "a.png".into()])
        .unwrap();
    assert!(record.all_drives_done());
    record.select_logos(&content, vec!["a.png".into()]).unwrap();
    assert!(!record.all_drives_done());
    assert_eq!(record.drives.len(), 1);
    assert!(
        !record.plan.media.drives[record.drives[0].index as usize]
            .packages
            .iter()
            .any(|id| id == "ua_radio_logos")
    );
}

#[test]
fn mh2p_maps_keep_regions_and_modkit_media_separate() {
    let content = content();
    for train in [
        "MH2p_ER_AU_P2873",
        "MH2p_ER_AUG33_P2718",
        "MH2p_ER_AUG35_P2873",
        "MH2p_ER_VWG36_P2869",
    ] {
        let audi = train.contains("_AU");
        let unit = car(train, if audi { Brand::Audi } else { Brand::Volkswagen });
        let keys = render(&content, &unit, &[Goal::Maps], false);
        assert_eq!(keys.iter().any(|k| k.ends_with("/audi")), audi);
        let plan = plan_for(&content, &unit, &[Goal::Maps, Goal::Toolbox], false).unwrap();
        assert_eq!(plan.media.drives.len(), 2);
        let maps = plan
            .media
            .drives
            .iter()
            .find(|d| d.packages == ["mh2p_maps_eu_p0780"])
            .unwrap();
        assert_eq!(maps.filesystem, vagflash_core::compat::Filesystem::Exfat);
        assert_eq!(maps.content_size, 30408258810);
    }
    for train in [
        "MH2p_US_AU_P2711",
        "MH2p_AS_AUG35_P2482",
        "MH2p_ER_POG35_K2872",
    ] {
        assert!(
            !goals_for(&content, &car(train, Brand::Audi), false)
                .available
                .contains(&Goal::Maps)
        );
    }
}

#[test]
fn alpine_listings_identify_the_unit_but_never_authorize_firmware() {
    use vagflash_core::{MuVersion, Supplier, Train, TrainStatus};
    let c = content();
    let graph = vagflash_catalog::engine::firmware(&c);
    let mut count = 0;
    for release in c.builds.iter().filter(|b| b.train.starts_with("MH2p_")) {
        count += 1;
        let id = format!("{}_{}", release.train, release.code());
        let t = Train::parse(&id).unwrap();
        assert_eq!(t.supplier(), Supplier::Alpine);
        let brand = if id.contains("_VW") {
            Brand::Volkswagen
        } else {
            Brand::Audi
        };
        assert_eq!(
            graph.status(&t, None, Some(vagflash_catalog::engine::brand(brand))),
            TrainStatus::Unconfirmed,
            "{id}"
        );
        let unit = car(&id, brand);
        let goals = goals_for(&c, &unit, true);
        assert!(goals.alpine_firmware_unavailable, "{id}");
        assert!(!goals.available.contains(&Goal::Firmware));
        assert!(!goals.available.contains(&Goal::Gracenote));
        assert!(plan_for(&c, &unit, &[Goal::Firmware], true).is_err());
    }
    assert!(count >= 43);
    let train = Train::parse("MH2p_ER_AUG35_P2718").unwrap();
    assert_eq!(
        graph.status(&train, Some(MuVersion::parse("MU2718").unwrap()), None),
        TrainStatus::Conflict
    );
    assert_eq!(
        graph.status(&train, Some(MuVersion::parse("MU2711").unwrap()), None),
        TrainStatus::Unconfirmed
    );
    let mut forged = graph;
    let target = Train::parse("MH2p_ER_AUG35_P2873").unwrap();
    forged
        .0
        .get_mut("MH2P_ER_AUG35_P2718")
        .unwrap()
        .next
        .push(target.to_string().to_ascii_uppercase());
    assert!(forged.step(&train, None, &target).is_err());
}

#[test]
fn technisat_sd_exclusions_and_manual_guidance_apply_at_planning() {
    let c = content();
    let vw = car("MST2_EU_VW_ZR_P0478T", Brand::Volkswagen);
    for part in ["5C0035684F", "5F0035870A", "5QA035874B"] {
        let mut unit = vw.clone();
        unit.hardware_part_number = Some(part.into());
        assert!(
            plan_for(&c, &unit, &[Goal::Toolbox], true).is_err(),
            "{part}"
        );
    }
    for unit in [
        car("MST2_EU_VW_PQ_P0750T", Brand::Volkswagen),
        car("MST2_EU_VW_ZR_P1000T", Brand::Volkswagen),
        car("MST2_EU_SE_ZR_P0514T", Brand::Seat),
    ] {
        assert!(plan_for(&c, &unit, &[Goal::Toolbox], true).is_err());
    }
    for expert in [true, false] {
        let keys = render(&c, &vw, &[Goal::Firmware], expert);
        assert!(keys.iter().any(|k| k.ends_with("/standard")));
        assert_eq!(keys.iter().any(|k| k.ends_with("/manual_download")), expert);
        assert!(!keys.iter().any(|k| k.starts_with("developer-mode/")));
    }
}

#[test]
fn garage_to_pinned_firmware_plan_and_resumed_media_estimate() {
    use vagflash_app::catalog::{FirmwareStatus, firmware_status};
    use vagflash_app::garage::{CarInput, Garage};
    use vagflash_app::prepare::record::{FileRecord, JobStore};
    use vagflash_catalog::{Catalog, CatalogVersion};
    let dir = tempfile::tempdir().unwrap();
    let catalog = Catalog::new(CatalogVersion::parse("2026-12-16.1").unwrap(), content());
    let unit = Garage::new(dir.path())
        .create(CarInput {
            name: "Audi".into(),
            train: "MHI2_ER_AUG22_S2116".into(),
            brand: Some(Brand::Audi),
            mu_version: Some("MU0333".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(matches!(
        firmware_status(
            &catalog,
            &unit.train,
            unit.mu_version.as_deref(),
            unit.brand
        ),
        FirmwareStatus::NewerKnown { .. }
    ));
    let c = &catalog.content;
    let plan = plan_for(c, &unit, &[Goal::Firmware], false).unwrap();
    let mut job = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        unit.id,
        unit.train,
        vec![Goal::Firmware],
        false,
        plan,
        &now(),
    );
    let before = job.view(c).recipe;
    assert_eq!(
        before.firmware_target.as_deref(),
        Some("MHI2_ER_AUG22_K2161")
    );
    assert!(before.firmware_path[0].contains("MU"));
    assert!(before.packages[0].files[0].checksum);
    let (package, name) = job.wanted_files().next().unwrap();
    job.record_file(FileRecord {
        package: package.into(),
        name: name.into(),
        sha256: "ab".repeat(32),
        size: 100,
        verified: false,
    });
    job.firmware_inspection = Some(("ab".repeat(32), 10_000_000_000));
    let store = JobStore::new(dir.path());
    store.save(&mut job).unwrap();
    let mut resumed = store.get(&job.id).unwrap();
    assert_eq!(
        resumed.view(c).recipe.drives[0].required_size,
        11_000_000_000
    );
    resumed.files[0].sha256 = "cd".repeat(32);
    assert_eq!(
        resumed.view(c).recipe.drives[0].required_size,
        before.drives[0].required_size
    );
}
