//! What the assistant can look at: read-only views of the garage, the catalog
//! and the jobs, as compact JSON. Everything about compatibility comes from
//! the engine through `prepare::plan`; nothing here decides on its own.
//! Car notes, VINs, drive serial numbers and file paths are never included.

use serde::Serialize;
use serde_json::{Value, json};
use vagflash_ai::{Tool, vin};
use vagflash_catalog::Content;
use vagflash_catalog::types::{
    KnownIssue, Package, PackageKind, Procedure, SkinState, SourceAccess, Step, Text,
    TransitionStatus,
};
use vagflash_core::Train;

use crate::drives::DriveView;
use crate::error::{CommandError, CommandResult};
use crate::garage::Car;
use crate::help::{self, section_steps};
use crate::prepare::plan::{
    Goal, GoalsView, RecipePackageView, RecipeView, ReleaseView, goals_for,
};
use crate::prepare::record::JobView;
use crate::prepare::steps::{GuideLanguage, StepView};

fn nullable(description: &str) -> Value {
    json!({ "type": ["string", "null"], "description": description })
}

/// Activation is left out on purpose: the assistant does not help with
/// feature codes.
const GOALS: [&str; 8] = [
    "firmware",
    "toolbox",
    "maps",
    "poi",
    "logos",
    "station_database",
    "gracenote",
    "region_conversion",
];

/// Sorted by purpose and never changed within a conversation.
pub fn definitions() -> Vec<Tool> {
    let car_id = json!({ "type": "string", "description": "Car id from list_cars or app_state." });
    let brand = json!({
        "anyOf": [
            { "type": "string", "enum": ["volkswagen", "skoda", "seat", "cupra", "audi"] },
            { "type": "null" }
        ],
        "description": "Null when unknown."
    });
    let car_fields = json!({
        "name": nullable("A short name for the list, such as the model."),
        "brand": brand,
        "model": nullable("Such as Touran or Octavia."),
        "year": { "type": ["integer", "null"], "description": "Model year." },
        "train": nullable("The software name exactly as the version screen shows it."),
        "mu_version": nullable("MU version from the version screen, such as 0624."),
        "hardware_part_number": nullable("Part number from the version screen, such as 3Q0035846."),
        "hardware_version": nullable("Hardware revision from the version screen."),
        "navigation": { "type": ["boolean", "null"], "description": "Whether the unit has factory navigation." },
        "map_version": nullable("Navigation database version from the version screen."),
    });
    let mut update_fields = car_fields.clone();
    update_fields["car_id"] = car_id.clone();
    vec![
        Tool::new(
            "list_cars",
            "Lists the cars in the garage with their units. Call it when the person talks about their car and app_state has none selected.",
            json!({}),
        ),
        Tool::new(
            "get_car",
            "Everything the app knows about one car: the unit, the newest firmware it can take and how sure that is, installed and offered maps with their dates, and for every goal whether it is available and why not. Call it before answering any question about what a car can get or how current something is.",
            json!({ "car_id": car_id }),
        ),
        Tool::new(
            "decode_train",
            "Explains a train (software name) that is not in the garage yet: unit family, supplier, region, brand and build, or why it cannot be read. Call it to check a train the person typed before adding a car.",
            json!({ "train": { "type": "string" } }),
        ),
        Tool::new(
            "plan_recipe",
            "Asks the app which packages, drives and warnings a car needs for the chosen goals. Nothing is saved or downloaded. Call it when the person wants to know what an update involves.",
            json!({
                "car_id": car_id,
                "goals": { "type": "array", "items": { "type": "string", "enum": GOALS } },
                "package_ids": {
                    "type": ["array", "null"],
                    "items": { "type": "string" },
                    "description": "Which of several offered packages to use, such as a map region. Ids come from get_car. Null for the app's choice."
                }
            }),
        ),
        Tool::new(
            "list_firmware",
            "Every firmware build the catalog lists for the branch of a train, with MU, date, what is known about updating to it and sources. Call it for questions about particular versions.",
            json!({ "train": { "type": "string" } }),
        ),
        Tool::new(
            "browse_catalog",
            "Lists the catalog's packages of one kind for all units, with dates and the units they are for. Call it for general questions not tied to a car in the garage.",
            json!({ "kind": { "type": "string", "enum": ["toolbox", "maps", "poi", "logos", "station_database", "gracenote"] } }),
        ),
        Tool::new(
            "list_skins",
            "Skins (other looks for the unit's menus) the app knows about and how each fits a unit. Call it for questions about skins, themes or the look of the menus. The app does not install skins; it shows the ones that fit in the car's card in the garage.",
            json!({ "train": nullable("The unit's train, to see what fits it. Null lists skins for all units.") }),
        ),
        Tool::new(
            "search_help",
            "Searches the app's guides, known problems with error codes, and the glossary. Call it for how-to questions, error messages, symptoms and unknown words. Search in the person's language with two to five key words.",
            json!({
                "query": { "type": "string" },
                "car_id": nullable("Limits results to what applies to this car.")
            }),
        ),
        Tool::new(
            "read_guide",
            "The full steps of one guide with menu names and sources. Call it before explaining any steps in the car.",
            json!({ "guide_id": { "type": "string", "description": "Id from search_help or a recipe." } }),
        ),
        Tool::new(
            "list_jobs",
            "The person's prepare jobs, newest first: goals, stage and result.",
            json!({}),
        ),
        Tool::new(
            "get_job",
            "One job in detail: recipe, which files and drives are ready, and the steps in the car. Call it when the person asks what to do next in a job or has trouble with a step.",
            json!({ "job_id": { "type": "string" } }),
        ),
        Tool::new(
            "list_drives",
            "The SD cards and USB sticks connected right now, with size and label. Call it before telling the person which drive to use.",
            json!({}),
        ),
        Tool::new(
            "open_page",
            "Shows a page of the app to the person. Call it when they should look at or do something there.",
            json!({
                "page": { "type": "string", "enum": ["start", "garage", "add_car", "car", "prepare", "job", "library", "drives", "guides", "settings"] },
                "id": nullable("The car for car and prepare, the job for job, the guide for guides.")
            }),
        ),
        Tool::new(
            "add_car",
            "Adds a car to the garage after the person confirms the values. The train is required.",
            car_fields,
        ),
        Tool::new(
            "update_car",
            "Changes a car after the person confirms. Null leaves a field as it is.",
            update_fields,
        ),
        Tool::new(
            "start_job",
            "Creates a prepare job for a car after the person confirms the recipe, and opens it. Nothing is downloaded yet.",
            json!({
                "car_id": car_id,
                "goals": { "type": "array", "items": { "type": "string", "enum": GOALS } },
                "package_ids": { "type": ["array", "null"], "items": { "type": "string" }, "description": "As in plan_recipe." }
            }),
        ),
        Tool::new(
            "start_download",
            "Starts downloading a job's files after the person confirms the size, and shows the progress. Some files need the person to download them in the browser; the page explains it.",
            json!({ "job_id": { "type": "string" } }),
        ),
    ]
}

pub fn pick(text: &Text, language: GuideLanguage) -> &str {
    match language {
        GuideLanguage::En => &text.en,
        GuideLanguage::Uk => &text.uk,
    }
}

fn keyword<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or_default()
}

fn gigabytes(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let bytes = bytes as f64;
    if bytes >= 1e9 {
        format!("{:.1} GB", bytes / 1e9)
    } else {
        format!("{:.1} MB", bytes / 1e6)
    }
}

pub fn car_summary(car: &Car) -> Value {
    json!({
        "id": car.id,
        "name": vin::redact(&car.name),
        "brand": car.brand,
        "model": car.model.as_deref().map(vin::redact),
        "year": car.year,
        "train": car.train,
        "mu_version": car.mu_version,
    })
}

fn release(r: &ReleaseView) -> Value {
    json!({
        "train": r.train,
        "mu_version": r.mu,
        "archive_size": r.size,
        "checked": r.checked,
        "sources": r.sources,
    })
}

fn package(p: &RecipePackageView, language: GuideLanguage) -> Value {
    let size: Option<u64> = p.files.iter().map(|f| f.size).sum();
    json!({
        "id": p.id,
        "name": p.name.as_ref().map(|n| pick(n, language)),
        "version": p.version,
        "published": p.release.as_ref().map(|r| r.published.as_str()),
        "edition": p.release.as_ref().and_then(|r| r.label.as_deref()),
        "newest_known": p.release.as_ref().map(|r| r.newest),
        "last_checked": p.checked.as_ref().map(ToString::to_string),
        "download_size": size.map(gigabytes),
    })
}

/// Why a goal's state is what it is, in words a model can pass on.
fn state_note(state: &Value) -> &'static str {
    match state.as_str().unwrap_or_default() {
        "available" => "The app can prepare this now.",
        "update" => "A newer firmware can be prepared now.",
        "current" => "The newest confirmed firmware is already installed.",
        "need_mu" => "The MU version is missing in the garage.",
        "need_part" => "The hardware part number is missing in the garage.",
        "need_revision" => "The hardware revision is missing in the garage.",
        "need_navigation" => {
            "The garage does not say whether the unit has factory navigation; ask the person and update the car."
        }
        "no_navigation" => "The unit has no factory navigation.",
        "need_build" => "The train in the garage has no build at the end.",
        "prerequisite" => "Another firmware has to be installed first.",
        "no_package" => "The app has no package for this unit.",
        "incompatible" => "The packages the app has do not fit this unit.",
        "conflict" => {
            "The values in the garage contradict the catalog; check the train and MU on the version screen."
        }
        "unknown_train" => "This firmware is not in the catalog.",
        "no_path" => "No documented update from this firmware is known.",
        "series" => {
            "Newer firmware exists only for another hardware series; it must not be installed here."
        }
        "unconfirmed" => {
            "Newer firmware exists, but no documented update from this one is known, so the app does not prepare it."
        }
        _ => "",
    }
}

pub fn car_detail(content: &Content, car: &Car, expert: bool, language: GuideLanguage) -> Value {
    let view = goals_for(content, car, expert);
    let mut out = car_summary(car);
    out["hardware_part_number"] = json!(car.hardware_part_number);
    out["hardware_version"] = json!(car.hardware_version);
    out["has_navigation"] = json!(car.navigation);
    if let Ok(unit) = crate::identify::decode(&car.train) {
        out["unit"] = decoded(content, &unit, language);
    }
    if let Some(blocked) = &view.blocked {
        out["blocked"] = json!(blocked.code);
        return out;
    }
    out["firmware"] = firmware(&view, language);
    out["installed_maps"] = view.maps_installed.as_ref().map_or(Value::Null, |m| {
        json!({
            "entered": vin::redact(&m.entered),
            "version": m.version,
            "published": m.published.as_ref().map(|p| p.as_str()),
        })
    });
    out["goals"] = view
        .cards
        .iter()
        .map(|card| {
            let state = keyword(&card.state);
            let packages: Vec<Value> = if card.goal == Goal::Maps && !view.maps.is_empty() {
                view.maps.iter().map(|p| package(p, language)).collect()
            } else {
                card.package.iter().map(|p| package(p, language)).collect()
            };
            json!({
                "goal": card.goal,
                "state": state,
                "meaning": state_note(&state),
                "packages": packages,
            })
        })
        .collect();
    out
}

fn firmware(view: &GoalsView, language: GuideLanguage) -> Value {
    json!({
        "latest_compatible": view.firmware.as_ref().map(|a| {
            let mut r = release(&a.release);
            r["confidence"] = keyword(&a.confidence);
            r
        }),
        "confidence_meaning": "installed: already runs it. documented: the app can prepare it. reported: owners of such units report it works, the app does not prepare it. workshop: covered by a dealer bulletin.",
        "steps_there": view.route.iter().map(release).collect::<Vec<_>>(),
        "highest_listed_for_the_branch": view.newest_listed.as_ref().map(release),
        "listed_meaning": "A listing only says the build exists. Whether this unit takes it is not known.",
        "note": view.notice.as_ref().map(|n| pick(n, language)),
    })
}

fn decoded(
    content: &Content,
    unit: &crate::identify::DecodedTrain,
    language: GuideLanguage,
) -> Value {
    let family = content.families.iter().find(|f| f.id == unit.family);
    json!({
        "train": unit.canonical,
        "family": family.map(|f| pick(&f.name, language)),
        "supported_by_the_app": family.is_some_and(|f| f.supported),
        "supplier": unit.supplier,
        "region": unit.region,
        "brand_code": unit.brand,
        "likely_brand": unit.suggested_brand,
        "platform": unit.platform,
        "build": unit.build,
    })
}

pub fn decode_train(
    content: &Content,
    train: &str,
    language: GuideLanguage,
) -> CommandResult<Value> {
    let unit = crate::identify::decode(train)?;
    let mut out = decoded(content, &unit, language);
    let listed = vagflash_catalog::engine::listed_build(content, &unit.canonical);
    out["in_catalog"] = json!(listed.is_some());
    out["mu_version_in_catalog"] = json!(listed.and_then(|b| b.mu_version.clone()));
    Ok(out)
}

pub fn recipe(content: &Content, view: &RecipeView, language: GuideLanguage) -> Value {
    json!({
        "packages": view.packages.iter().map(|p| {
            let mut out = package(p, language);
            out["kind"] = keyword(&p.kind);
            out["why"] = keyword(&p.reason);
            out["browser_download"] = json!(browser_only(content, &p.id));
            out
        }).collect::<Vec<_>>(),
        "drives": view.drives.iter().map(|d| json!({
            "for": d.roles,
            "filesystem": d.filesystem,
            "erased": d.mode == vagflash_catalog::types::MediumMode::Format,
            "smallest": (d.required_size > 0).then(|| gigabytes(d.required_size)),
            "largest": d.max_size.map(gigabytes),
        })).collect::<Vec<_>>(),
        "warnings": view.warnings.iter().map(|w| json!({
            "severity": w.severity,
            "problem": w.symptom.as_ref().map(|t| pick(t, language)),
            "what_to_do": w.fix.as_ref().map(|t| pick(t, language)),
        })).collect::<Vec<_>>(),
        "firmware_steps": view.firmware_path,
        "already_current": view.up_to_date,
        "guides": view.procedures,
    })
}

/// The person has to fetch these in the browser themselves.
fn browser_only(content: &Content, id: &str) -> bool {
    content
        .packages
        .iter()
        .find(|p| p.id == id)
        .is_some_and(|p| {
            !p.sources.iter().any(|s| {
                content
                    .sources
                    .iter()
                    .any(|c| c.id == s.source && c.access == SourceAccess::Auto)
            })
        })
}

pub fn list_firmware(
    content: &Content,
    train: &str,
    language: GuideLanguage,
) -> CommandResult<Value> {
    let train = Train::parse(train)
        .map_err(|e| CommandError::new("garage_invalid_train").with("reason", e.code()))?;
    let base = train.base();
    let installed = train.build().map(ToString::to_string);
    let own = content
        .builds
        .iter()
        .find(|b| b.train.eq_ignore_ascii_case(&base) && Some(b.code()) == installed);
    let edges = own
        .and_then(|b| b.firmware.as_ref())
        .map(|f| f.transitions.as_slice())
        .unwrap_or_default();
    let builds: Vec<Value> = content
        .builds
        .iter()
        .filter(|b| b.train.eq_ignore_ascii_case(&base))
        .map(|b| {
            let info = b.firmware.as_ref();
            let edge = edges.iter().find(|e| e.to == b.code());
            json!({
                "build": b.code(),
                "mu_version": b.mu_version,
                "released": b.released.as_ref().map(ToString::to_string),
                "newest_of_its_series": info.is_some_and(|i| i.latest),
                "sources_disagree": info.is_some_and(|i| i.conflict),
                "from_the_given_build": edge.map(|e| json!({
                    "status": match e.status {
                        TransitionStatus::Documented => "documented",
                        TransitionStatus::Reported => "reported by owners only",
                        TransitionStatus::Service => "workshop only",
                        TransitionStatus::Blocked => "do not install",
                    },
                    "reason": e.reason,
                })),
                "note": info.and_then(|i| i.notice.as_ref()).map(|n| pick(n, language)),
                "sources": b.sources.iter().map(|c| &c.url).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({ "branch": base, "builds": builds }))
}

pub fn browse(content: &Content, kind: PackageKind, language: GuideLanguage) -> Value {
    let entry = |p: &Package| {
        json!({
            "id": p.id,
            "name": pick(&p.name, language),
            "version": p.version,
            "published": p.release.as_ref().map(|r| r.published.as_str()),
            "newest_known": p.release.as_ref().map(|r| r.newest),
            "last_checked": p.checked.to_string(),
            "for_trains": p.compatible.trains,
            "expert_only": p.expert_only,
            "sources": p.citations.iter().map(|c| &c.url).collect::<Vec<_>>(),
        })
    };
    content
        .packages
        .iter()
        .filter(|p| p.kind == kind)
        .map(entry)
        .collect()
}

pub fn skins(content: &Content, train: Option<&str>, language: GuideLanguage) -> Value {
    crate::skins::skins_for(content, train)
        .iter()
        // With a unit named, skins for other units only invite a mistake.
        .filter(|v| train.is_none() || v.fit != crate::skins::SkinFit::OtherUnit)
        .map(|v| {
            json!({
                "name": pick(&v.skin.name, language),
                "summary": pick(&v.skin.summary, language),
                "fit": train.map(|_| keyword(&v.fit)),
                "state": keyword(&v.skin.state),
                "for_trains": v.skin.trains,
                "made_from_releases": v.skin.builds,
                "note": v.skin.note.as_ref().map(|n| pick(n, language)),
                // Archives with protection patches are named but not linked.
                "page": (v.skin.state != SkinState::Patched).then_some(&v.skin.page),
                "last_checked": v.skin.checked.to_string(),
            })
        })
        .collect()
}

pub fn issue(i: &KnownIssue, language: GuideLanguage) -> Value {
    json!({
        "problem": pick(&i.symptom, language),
        "cause": pick(&i.cause, language),
        "fix": pick(&i.fix, language),
        "codes": i.codes,
        "severity": i.severity,
        "sources": i.sources.iter().map(|c| &c.url).collect::<Vec<_>>(),
    })
}

pub fn search_help(
    content: &Content,
    query: &str,
    car: Option<&Car>,
    expert: bool,
    language: GuideLanguage,
) -> Value {
    let found = help::search(content, query, car, expert);
    json!({
        "guides": found.guides.iter()
            .map(|p| json!({ "id": p.id, "title": pick(&p.title, language) }))
            .collect::<Vec<_>>(),
        "known_problems": found.problems.iter().map(|i| issue(i, language)).collect::<Vec<_>>(),
        "glossary": found.terms.iter()
            .map(|t| json!({ "term": pick(&t.term, language), "meaning": pick(&t.text, language) }))
            .collect::<Vec<_>>(),
    })
}

fn guide_step(step: &Step, language: GuideLanguage) -> Value {
    // Recipe values are not known outside a job; the names stay readable.
    let plain = |t: &Text| {
        pick(t, language)
            .replace("{{", "{")
            .replace("}}", "}")
            .replace(['{', '}'], "")
    };
    json!({
        "type": step.kind,
        "text": plain(&step.text),
        "detail": step.detail.as_ref().map(plain),
        "menu": step.menu,
        "minutes": step.duration,
        "only_for": step.when,
        "sources": step.sources,
    })
}

pub fn read_guide(
    content: &Content,
    id: &str,
    expert: bool,
    language: GuideLanguage,
) -> CommandResult<Value> {
    let guide = content
        .procedures
        .iter()
        .find(|p| p.id == id && (expert || !p.expert_only))
        .ok_or_else(|| CommandError::new("guide_unknown_procedure").with("id", id))?;
    let steps = |p: &[Step]| {
        p.iter()
            .map(|s| guide_step(s, language))
            .collect::<Vec<_>>()
    };
    let before: Vec<Value> = guide
        .before
        .iter()
        .filter_map(|b| content.procedures.iter().find(|p| &p.id == b))
        .map(|p: &Procedure| json!({ "title": pick(&p.title, language), "steps": steps(&p.steps) }))
        .collect();
    Ok(json!({
        "id": guide.id,
        "title": pick(&guide.title, language),
        "applies_to": guide.applies_to,
        "do_first": before,
        "steps": steps(&guide.steps),
        "if_it_fails": steps(section_steps(content, guide.if_it_fails.as_ref())),
        "afterwards": steps(section_steps(content, guide.after_update.as_ref())),
        "sources": guide.sources.iter().map(|c| &c.url).collect::<Vec<_>>(),
        "last_checked": guide.checked.to_string(),
        "tried_on_a_car": guide.verified,
    }))
}

fn stage_note(job: &JobView) -> &'static str {
    use crate::prepare::record::PrepareStage as S;
    if job.outcome.is_some() {
        return "Finished.";
    }
    match job.stage {
        S::Download => "Files still have to be downloaded.",
        S::Drives => "Files are ready; the drives still have to be written.",
        S::Steps => "The drives are ready; the steps in the car come next.",
        S::Done => "Finished.",
    }
}

pub fn job_summary(job: &JobView, cars: &[Car]) -> Value {
    json!({
        "id": job.id,
        "car_id": job.car_id,
        "car": cars.iter().find(|c| c.id == job.car_id).map(|c| vin::redact(&c.name)),
        "goals": job.goals,
        "stage": job.stage,
        "meaning": stage_note(job),
        "outcome": job.outcome,
        "created": job.created,
    })
}

pub fn job_detail(
    content: &Content,
    job: &JobView,
    steps: &[StepView],
    cars: &[Car],
    language: GuideLanguage,
) -> Value {
    let mut out = job_summary(job, cars);
    out["recipe"] = recipe(content, &job.recipe, language);
    let wanted: usize = job.recipe.packages.iter().map(|p| p.files.len()).sum();
    out["files_ready"] = json!(format!("{} of {wanted}", job.files.len()));
    out["drives_ready"] = json!(format!(
        "{} of {}",
        job.drives.len(),
        job.recipe.drives.len()
    ));
    out["steps"] = steps
        .iter()
        .map(|s| {
            json!({
                "key": s.key,
                "part": s.part,
                "done": job.steps_done.contains(&s.key),
                "text": s.text,
                "detail": s.detail,
                "menu": s.menu,
                "sources": s.sources,
            })
        })
        .collect();
    out
}

pub fn drives(list: &[DriveView]) -> Value {
    list.iter()
        .map(|d| {
            json!({
                "label": d.label,
                "model": d.model,
                "size": gigabytes(d.size),
                "kind": d.bus,
            })
        })
        .collect()
}

/// Every page a tool result cites: the only links an answer may carry.
pub fn links(value: &Value, out: &mut std::collections::BTreeSet<String>) {
    match value {
        Value::String(s) if s.starts_with("https://") && !s.contains(char::is_whitespace) => {
            out.insert(s.clone());
        }
        Value::Array(items) => items.iter().for_each(|v| links(v, out)),
        Value::Object(map) => map.values().for_each(|v| links(v, out)),
        _ => {}
    }
}
