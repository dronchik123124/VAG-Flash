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
    let vw = car("MHI2_ER_VWG11_K4526", Brand::Volkswagen);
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
fn activation_is_offered_for_technisat_in_expert_mode_only() {
    let content = content();
    let tech = car("MST2_EU_VW_ZR_P0480T", Brand::Volkswagen);

    let off = goals_for(&content, &tech, false);
    assert!(
        !off.available.contains(&Goal::Activation),
        "{:?}",
        off.available
    );

    let on = goals_for(&content, &tech, true);
    assert!(
        on.available.contains(&Goal::Activation),
        "{:?}",
        on.available
    );

    // The activation goal plans and renders, with no codes in the steps.
    let keys = render(&content, &tech, &[Goal::Activation], true);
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

    let delphi = goals_for(&content, &car("MST2_US_VW_P0635D", Brand::Skoda), true);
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
