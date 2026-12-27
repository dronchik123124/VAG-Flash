#![allow(clippy::unwrap_used)]

use vagflash_catalog::Content;
use vagflash_catalog::types::*;
use vagflash_core::compat::{self, Reason, Recipe, RecipePackage};
use vagflash_core::media_plan::{MediaPlan, media_plan};
use vagflash_core::template::{TemplateError, Variable};
use vagflash_core::{Build as CoreBuild, Train};
use vagflash_guide::{Context, Language, Part, RenderError, render};

fn date() -> Date {
    Date::parse("2026-12-05").unwrap()
}

fn text(en: &str, uk: &str) -> Text {
    Text {
        en: en.into(),
        uk: uk.into(),
    }
}

fn step(id: &str, en: &str, uk: &str, when: Option<StepCondition>) -> Step {
    Step {
        id: id.into(),
        kind: StepType::CarAction,
        text: text(en, uk),
        detail: None,
        menu: vec![],
        duration: None,
        image: None,
        when,
        sources: vec!["https://example.org/a".into()],
    }
}

fn procedure(
    id: &str,
    steps: Vec<Step>,
    if_it_fails: Option<Section>,
    after_update: Option<Section>,
) -> Procedure {
    Procedure {
        id: id.into(),
        title: text(&format!("Title {id}"), &format!("Назва {id}")),
        applies_to: AppliesTo::default(),
        goal: None,
        expert_only: false,
        before: vec![],
        steps,
        if_it_fails,
        after_update,
        shares_drive_with: vec![],
        sources: vec![Citation {
            source: None,
            url: "https://example.org/a".into(),
        }],
        checked: date(),
        verified: false,
        todo: None,
    }
}

fn when(f: impl FnOnce(&mut StepCondition)) -> Option<StepCondition> {
    let mut condition = StepCondition::default();
    f(&mut condition);
    Some(condition)
}

fn catalog() -> Content {
    let shared = |id: &str| Some(Section::Procedure(id.into()));
    Content {
        packages: vec![Package {
            id: "tb".into(),
            kind: PackageKind::Toolbox,
            name: text("Example toolbox", "Приклад тулбокса"),
            version: "1.10".into(),
            files: vec![PackageFile {
                name: "tb.zip".into(),
                size: Some(10),
                sha256: None,
                unpack_root: None,
                download_name: None,
            }],
            sources: vec![],
            compatible: Compatibility {
                trains: vec!["MHI2_*".into()],
                mu: vec![],
                hardware: vec![],
                exclude_trains: vec![],
                exclude_hardware: vec![],
                hardware_versions: vec![],
            },
            requires: vec![],
            medium: Medium {
                role: MediumRole::Toolbox,
                filesystem: Filesystem::Fat32,
                min_size: None,
                max_size: None,
                cluster_size: None,
                mode: MediumMode::Format,
                replace: vec![],
            },
            procedure: Some("toolbox/install".into()),
            expert_only: false,
            warnings: vec![],
            expect: vec![],
            identity: vec![],
            logo_pack: None,
            release: None,
            verified: false,
            citations: vec![],
            checked: date(),
            todo: None,
        }],
        procedures: vec![
            procedure(
                "firmware/install",
                vec![
                    step(
                        "insert",
                        "Insert {firmware_label}.",
                        "Вставте {firmware_label}.",
                        None,
                    ),
                    step(
                        "choose",
                        "Choose {target_build}.",
                        "Виберіть {target_build}.",
                        when(|w| w.packages = vec!["fw".into()]),
                    ),
                    step(
                        "expert",
                        "Expert step.",
                        "Крок для експертів.",
                        when(|w| w.expert = Some(true)),
                    ),
                    step(
                        "train",
                        "Unit {train}.",
                        "Блок {train}.",
                        when(|w| w.trains = vec!["MHI2_ER_*".into()]),
                    ),
                    step(
                        "standard",
                        "Standard only.",
                        "Лише Standard.",
                        when(|w| w.families = vec!["mib2_standard".into()]),
                    ),
                    step(
                        "other",
                        "Other package.",
                        "Інший пакет.",
                        when(|w| w.packages = vec!["other".into()]),
                    ),
                ],
                shared("shared/recovery"),
                Some(Section::Steps(vec![step(
                    "note",
                    "Write down {target_build}.",
                    "Запишіть {target_build}.",
                    None,
                )])),
            ),
            procedure(
                "toolbox/install",
                vec![step(
                    "install",
                    "Install {toolbox_name} {toolbox_version} from {toolbox_label}.",
                    "Встановіть {toolbox_name} {toolbox_version} з {toolbox_label}.",
                    None,
                )],
                shared("shared/recovery"),
                shared("shared/after"),
            ),
            procedure(
                "shared/recovery",
                vec![step("recover", "Recover.", "Відновіть.", None)],
                None,
                None,
            ),
            procedure(
                "shared/after",
                vec![step(
                    "presets",
                    "Restore {{presets}}.",
                    "Відновіть {{пресети}}.",
                    None,
                )],
                None,
                None,
            ),
            procedure(
                "broken/unknown",
                vec![step("bad", "Train {trian}.", "Потяг {trian}.", None)],
                None,
                None,
            ),
            procedure(
                "broken/unavailable",
                vec![step(
                    "maps",
                    "Maps {map_version}.",
                    "Карти {map_version}.",
                    None,
                )],
                None,
                None,
            ),
            procedure(
                "broken/translation",
                vec![step("half", "English only.", " ", None)],
                None,
                None,
            ),
        ],
        ..Content::default()
    }
}

fn recipe_package(id: &str, kind: compat::PackageKind, role: compat::MediumRole) -> RecipePackage {
    RecipePackage {
        id: id.into(),
        kind,
        version: "1.10".into(),
        reason: Reason::Goal,
        files: vec![compat::PackageFile {
            sha256: None,
            name: format!("{id}.zip"),
            size: Some(10),
        }],
        medium: compat::Medium {
            role,
            filesystem: compat::Filesystem::Fat32,
            min_size: None,
            max_size: None,
            cluster_size: None,
            mode: compat::MediumMode::Format,
        },
        procedure: None,
        expert_only: false,
    }
}

fn recipe() -> Recipe {
    Recipe {
        packages: vec![
            recipe_package(
                "fw",
                compat::PackageKind::Firmware,
                compat::MediumRole::Firmware,
            ),
            recipe_package(
                "tb",
                compat::PackageKind::Toolbox,
                compat::MediumRole::Toolbox,
            ),
        ],
        target_build: CoreBuild::parse("P0300"),
        ..Recipe::default()
    }
}

struct Setup {
    catalog: Content,
    train: Train,
    recipe: Recipe,
    media: MediaPlan,
}

fn setup() -> Setup {
    let recipe = recipe();
    Setup {
        catalog: catalog(),
        train: Train::parse("MHI2_ER_XXX00_P0100").unwrap(),
        media: media_plan(&recipe, &[]),
        recipe,
    }
}

impl Setup {
    fn render(
        &self,
        ids: &[&str],
        expert: bool,
        language: Language,
    ) -> Result<Vec<vagflash_guide::RenderedStep>, RenderError> {
        let ids: Vec<String> = ids.iter().map(|s| (*s).to_owned()).collect();
        let context = Context {
            catalog: &self.catalog,
            train: &self.train,
            recipe: &self.recipe,
            media: &self.media,
            expert,
        };
        render(&ids, &context, language)
    }
}

#[test]
fn main_steps_first_then_each_section_once() {
    let s = setup();
    let steps = s
        .render(
            &["firmware/install", "toolbox/install", "firmware/install"],
            false,
            Language::En,
        )
        .unwrap();
    let order: Vec<(&str, &str, Part)> = steps
        .iter()
        .map(|r| (r.procedure.as_str(), r.id.as_str(), r.part))
        .collect();
    assert_eq!(
        order,
        [
            ("firmware/install", "insert", Part::Steps),
            ("firmware/install", "choose", Part::Steps),
            ("firmware/install", "train", Part::Steps),
            ("toolbox/install", "install", Part::Steps),
            ("shared/recovery", "recover", Part::IfItFails),
            ("firmware/install", "note", Part::AfterUpdate),
            ("shared/after", "presets", Part::AfterUpdate),
        ]
    );
    let texts: Vec<&str> = steps.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Insert VFLASH_FW.",
            "Choose P0300.",
            "Unit MHI2_ER_XXX00_P0100.",
            "Install Example toolbox 1.10 from VFLASH_TB.",
            "Recover.",
            "Write down P0300.",
            "Restore {presets}.",
        ]
    );
    assert_eq!(steps[0].procedure_title, "Title firmware/install");
    assert_eq!(steps[4].procedure_title, "Title shared/recovery");
}

#[test]
fn expert_condition() {
    let s = setup();
    let ids = |expert| -> Vec<String> {
        s.render(&["firmware/install"], expert, Language::En)
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect()
    };
    assert!(!ids(false).contains(&"expert".to_owned()));
    assert!(ids(true).contains(&"expert".to_owned()));
}

#[test]
fn train_and_family_conditions() {
    let mut s = setup();
    s.train = Train::parse("MHI2_US_XXX00_P0100").unwrap();
    let ids: Vec<String> = s
        .render(&["firmware/install"], false, Language::En)
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert!(!ids.contains(&"train".to_owned()));
    assert!(!ids.contains(&"standard".to_owned()));

    s.train = Train::parse("MST2_EU_XX_ZR_P0400T").unwrap();
    let ids: Vec<String> = s
        .render(&["firmware/install"], false, Language::En)
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert!(ids.contains(&"standard".to_owned()));
}

#[test]
fn ukrainian() {
    let s = setup();
    let steps = s.render(&["toolbox/install"], false, Language::Uk).unwrap();
    assert_eq!(
        steps[0].text,
        "Встановіть Приклад тулбокса 1.10 з VFLASH_TB."
    );
    assert_eq!(steps[0].procedure_title, "Назва toolbox/install");
}

#[test]
fn missing_translation_is_an_error() {
    let s = setup();
    assert!(
        s.render(&["broken/translation"], false, Language::En)
            .is_ok()
    );
    assert_eq!(
        s.render(&["broken/translation"], false, Language::Uk),
        Err(RenderError::MissingTranslation {
            procedure: "broken/translation".into(),
            step: Some("half".into()),
            language: Language::Uk,
        })
    );
    let mut s = setup();
    s.catalog.procedures[2].title.uk = String::new();
    let error = s
        .render(&["shared/recovery"], false, Language::Uk)
        .unwrap_err();
    assert_eq!(error.code(), "guide_missing_translation");
}

#[test]
fn unknown_and_unavailable_variables_are_errors() {
    let s = setup();
    assert_eq!(
        s.render(&["broken/unknown"], false, Language::En),
        Err(RenderError::Template {
            procedure: "broken/unknown".into(),
            step: "bad".into(),
            error: TemplateError::Unknown("trian".into()),
        })
    );
    assert_eq!(
        s.render(&["broken/unavailable"], false, Language::En),
        Err(RenderError::Template {
            procedure: "broken/unavailable".into(),
            step: "maps".into(),
            error: TemplateError::Unavailable(Variable::MapVersion),
        })
    );
}

#[test]
fn unknown_procedure_is_an_error() {
    let s = setup();
    assert_eq!(
        s.render(&["missing"], false, Language::En),
        Err(RenderError::UnknownProcedure("missing".into()))
    );
}

#[test]
fn before_procedures_come_first_and_once() {
    let mut s = setup();
    s.catalog.procedures.push(procedure(
        "shared/prepare",
        vec![step(
            "charger",
            "Connect a charger.",
            "Підключіть зарядний пристрій.",
            None,
        )],
        None,
        None,
    ));
    for p in &mut s.catalog.procedures {
        match p.id.as_str() {
            "firmware/install" | "toolbox/install" => p.before = vec!["shared/prepare".into()],
            // A cycle back to a procedure being expanded must not recurse.
            "shared/prepare" => p.before = vec!["toolbox/install".into()],
            _ => {}
        }
    }
    let steps = s
        .render(
            &["firmware/install", "toolbox/install"],
            false,
            Language::En,
        )
        .unwrap();
    let main: Vec<(&str, &str)> = steps
        .iter()
        .filter(|r| r.part == Part::Steps)
        .map(|r| (r.procedure.as_str(), r.id.as_str()))
        .collect();
    assert_eq!(
        main,
        [
            ("toolbox/install", "install"),
            ("shared/prepare", "charger"),
            ("firmware/install", "insert"),
            ("firmware/install", "choose"),
            ("firmware/install", "train"),
        ]
    );
}

#[test]
fn unknown_before_procedure_is_an_error() {
    let mut s = setup();
    s.catalog.procedures[1].before = vec!["missing".into()];
    assert_eq!(
        s.render(&["toolbox/install"], false, Language::En),
        Err(RenderError::UnknownProcedure("missing".into()))
    );
}
