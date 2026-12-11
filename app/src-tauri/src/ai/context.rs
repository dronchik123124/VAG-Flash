//! The catalog context sent with assistant and explanation requests: what
//! the model may cite, and nothing personal. Car names, notes, VINs, drive
//! labels and paths are never part of it.

use std::collections::BTreeSet;

use serde::Serialize;
use vagflash_catalog::Content;
use vagflash_catalog::types::{AppliesTo, Brand, Severity, Text};

use crate::error::CommandResult;
use crate::prepare::plan::ReasonView;
use crate::prepare::record::JobRecord;
use crate::prepare::steps::{GuideLanguage, StepView, steps};

#[derive(Debug, Clone, Serialize)]
struct Unit {
    train: String,
    family: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    brand: Option<Brand>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mu_version: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct Package {
    id: String,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    version: String,
    reason: ReasonView,
}

#[derive(Debug, Clone, Serialize)]
struct Recipe {
    packages: Vec<Package>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_build: Option<String>,
    up_to_date: Vec<String>,
    /// Rendered for this unit, in the answer language.
    steps: Vec<Step>,
}

#[derive(Debug, Clone, Serialize)]
struct Step {
    key: String,
    procedure: String,
    kind: String,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    menu: Vec<String>,
    sources: Vec<String>,
}

impl From<&StepView> for Step {
    fn from(s: &StepView) -> Self {
        Self {
            key: s.key.clone(),
            procedure: s.procedure_title.clone(),
            kind: keyword(&s.kind),
            text: s.text.clone(),
            detail: s.detail.clone(),
            menu: s.menu.clone(),
            sources: s.sources.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct Issue {
    id: String,
    severity: Severity,
    symptom: String,
    cause: String,
    fix: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    codes: Vec<String>,
    sources: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct NotePoint {
    text: String,
    source: String,
}

#[derive(Debug, Clone, Serialize)]
struct ToolboxDocs {
    name: String,
    documentation: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    #[serde(skip_serializing_if = "Option::is_none")]
    step: Option<Step>,
    /// The step's procedure's "If it fails" and "After the update" parts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    recovery: Vec<Step>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct Document {
    language: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    unit: Option<Unit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recipe: Option<Recipe>,
    known_issues: Vec<Issue>,
    notes: Vec<NotePoint>,
    toolboxes: Vec<ToolboxDocs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<Problem>,
}

/// A car without its name, notes or creation dates.
#[derive(Debug, Clone, Default)]
pub struct CarFacts {
    pub train: String,
    pub brand: Option<Brand>,
    pub mu_version: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Built {
    pub json: String,
    /// Every URL in the document: the only links an answer may carry.
    pub links: Vec<String>,
    /// Keys of the steps in the recipe, for the explain picker.
    pub step_keys: Vec<String>,
}

fn keyword<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn pick(text: &Text, language: GuideLanguage) -> String {
    match language {
        GuideLanguage::En => text.en.clone(),
        GuideLanguage::Uk => text.uk.clone(),
    }
}

fn applies(applies_to: &AppliesTo, family: Option<&str>, brand: Option<Brand>) -> bool {
    let family_ok = match family {
        Some(f) => applies_to.families.is_empty() || applies_to.families.iter().any(|x| x == f),
        None => true,
    };
    let brand_ok = match brand {
        Some(b) => applies_to.brands.is_empty() || applies_to.brands.contains(&b),
        None => true,
    };
    family_ok && brand_ok
}

pub struct Input<'a> {
    pub language: GuideLanguage,
    pub car: Option<CarFacts>,
    pub job: Option<&'a JobRecord>,
    /// For explanations: the step key the user picked and what they saw.
    pub problem: Option<(Option<String>, Option<String>)>,
}

pub fn build(content: &Content, input: Input<'_>) -> CommandResult<Built> {
    let language = input.language;
    let mut car = input.car;
    if let Some(job) = input.job {
        let facts = car.get_or_insert_with(CarFacts::default);
        facts.train.clone_from(&job.train_before);
    }
    let unit = car.as_ref().and_then(|c| {
        let decoded = crate::identify::decode(&c.train).ok()?;
        Some(Unit {
            train: decoded.canonical,
            family: decoded.family,
            brand: c.brand,
            mu_version: c.mu_version.clone(),
        })
    });
    let family = unit.as_ref().map(|u| u.family.as_str());
    let brand = unit.as_ref().and_then(|u| u.brand);

    let rendered = match input.job {
        Some(job) => steps(job, content, language)?,
        None => Vec::new(),
    };
    let recipe = input.job.map(|job| {
        let view = job.view(content).recipe;
        Recipe {
            packages: view
                .packages
                .iter()
                .map(|p| Package {
                    id: p.id.clone(),
                    kind: keyword(&p.kind),
                    name: p.name.as_ref().map(|n| pick(n, language)),
                    version: p.version.clone(),
                    reason: p.reason.clone(),
                })
                .collect(),
            target_build: view.target_build.clone(),
            up_to_date: view.up_to_date.iter().map(keyword).collect(),
            steps: rendered.iter().map(Step::from).collect(),
        }
    });

    let known_issues: Vec<Issue> = content
        .known_issues
        .iter()
        .filter(|i| applies(&i.applies_to, family, brand))
        .map(|i| Issue {
            id: i.id.clone(),
            severity: i.severity,
            symptom: pick(&i.symptom, language),
            cause: pick(&i.cause, language),
            fix: pick(&i.fix, language),
            codes: i.codes.clone(),
            sources: i.sources.iter().map(|c| c.url.clone()).collect(),
        })
        .collect();
    let notes: Vec<NotePoint> = content
        .notes
        .iter()
        .filter(|n| applies(&n.applies_to, family, brand))
        .flat_map(|n| &n.points)
        .map(|p| NotePoint {
            text: pick(&p.text, language),
            source: p.source.clone(),
        })
        .collect();
    let toolboxes: Vec<ToolboxDocs> = content
        .toolboxes
        .iter()
        .filter(|t| family.is_none_or(|f| t.families.iter().any(|x| x == f)))
        .map(|t| ToolboxDocs {
            name: t.name.clone(),
            documentation: t.docs.clone(),
        })
        .collect();

    let problem = input.problem.map(|(step_key, code)| {
        let step = step_key
            .as_ref()
            .and_then(|k| rendered.iter().find(|s| &s.key == k));
        let recovery = step
            .map(|s| {
                rendered
                    .iter()
                    .filter(|r| r.procedure == s.procedure && r.part != s.part)
                    .map(Step::from)
                    .collect()
            })
            .unwrap_or_default();
        Problem {
            step: step.map(Step::from),
            recovery,
            code: code.map(|c| vagflash_ai::vin::redact(c.trim())),
        }
    });

    let mut links = BTreeSet::new();
    for s in &rendered {
        links.extend(s.sources.iter().cloned());
    }
    for i in &known_issues {
        links.extend(i.sources.iter().cloned());
    }
    links.extend(notes.iter().map(|n| n.source.clone()));
    for t in &toolboxes {
        links.extend(t.documentation.iter().cloned());
    }

    let doc = Document {
        language: match language {
            GuideLanguage::En => "en",
            GuideLanguage::Uk => "uk",
        },
        unit,
        recipe,
        known_issues,
        notes,
        toolboxes,
        problem,
    };
    let json = serde_json::to_string_pretty(&doc)
        .map_err(|e| crate::error::CommandError::new("unknown").with("reason", e))?;
    Ok(Built {
        json,
        links: links.into_iter().collect(),
        step_keys: rendered.iter().map(|s| s.key.clone()).collect(),
    })
}

/// Known issues whose `codes` hold exactly this code, ignoring case and
/// punctuation. No fuzzy matching: a near miss goes to the API instead.
pub fn exact_issues<'a>(
    content: &'a Content,
    code: &str,
) -> Vec<&'a vagflash_catalog::types::KnownIssue> {
    let wanted = vagflash_ai::explain::normalize_code(code);
    if wanted.is_empty() {
        return Vec::new();
    }
    content
        .known_issues
        .iter()
        .filter(|i| {
            i.codes
                .iter()
                .any(|c| vagflash_ai::explain::normalize_code(c) == wanted)
        })
        .collect()
}
