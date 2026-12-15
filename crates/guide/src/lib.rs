//! Procedures from the catalog rendered as steps for one recipe (PLAN §5.7).
//!
//! The main steps of every procedure come first, in recipe order. "If it
//! fails" and "After the update" follow once each, so a shared section that
//! several procedures point to is shown one time.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use vagflash_catalog::Content;
use vagflash_catalog::types::{Procedure, Section, Step, StepCondition, StepType, Text};
use vagflash_core::compat::{MediumRole, PackageKind, Recipe, RecipePackage};
use vagflash_core::media_plan::MediaPlan;
use vagflash_core::template::{self, TemplateError, Variable};
use vagflash_core::{Train, pattern};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    En,
    Uk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Steps,
    IfItFails,
    AfterUpdate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RenderedStep {
    /// The procedure the step comes from; for a shared section, the shared one.
    pub procedure: String,
    pub procedure_title: String,
    pub part: Part,
    pub id: String,
    pub kind: StepType,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Menu item names exactly as the unit shows them, never translated.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub menu: Vec<String>,
    /// Minutes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    pub sources: Vec<String>,
}

/// Everything step conditions and variables are evaluated against.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub catalog: &'a Content,
    pub train: &'a Train,
    pub recipe: &'a Recipe,
    pub media: &'a MediaPlan,
    pub expert: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenderError {
    #[error("unknown procedure `{0}`")]
    UnknownProcedure(String),
    #[error("procedure {procedure}{}: no {language:?} text", step.as_ref().map(|s| format!(" step {s}")).unwrap_or_default())]
    MissingTranslation {
        procedure: String,
        /// `None` for the procedure title.
        step: Option<String>,
        language: Language,
    },
    #[error("procedure {procedure} step {step}: {error}")]
    Template {
        procedure: String,
        step: String,
        error: TemplateError,
    },
}

impl RenderError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownProcedure(_) => "guide_unknown_procedure",
            Self::MissingTranslation { .. } => "guide_missing_translation",
            Self::Template { .. } => "guide_template",
        }
    }
}

pub fn render(
    procedure_ids: &[String],
    context: &Context<'_>,
    language: Language,
) -> Result<Vec<RenderedStep>, RenderError> {
    Renderer { context, language }.render(procedure_ids)
}

fn pick(text: &Text, language: Language) -> Option<&str> {
    let value = match language {
        Language::En => &text.en,
        Language::Uk => &text.uk,
    };
    (!value.trim().is_empty()).then_some(value.as_str())
}

#[derive(Default)]
struct Output<'a> {
    main: Vec<RenderedStep>,
    if_it_fails: Vec<RenderedStep>,
    after_update: Vec<RenderedStep>,
    seen_procedures: BTreeSet<&'a str>,
    seen_sections: BTreeSet<(Part, &'a str)>,
}

struct Renderer<'c, 'a> {
    context: &'c Context<'a>,
    language: Language,
}

impl<'a> Renderer<'_, 'a> {
    fn render(&self, ids: &[String]) -> Result<Vec<RenderedStep>, RenderError> {
        let mut out = Output::default();
        for id in ids {
            self.visit(id, &mut out, &mut Vec::new())?;
        }
        let mut main = out.main;
        main.extend(out.if_it_fails);
        main.extend(out.after_update);
        Ok(main)
    }

    /// Renders `id` after the procedures it lists in `before`. `path` holds
    /// the procedures being expanded, so a cycle stops instead of recursing.
    fn visit(
        &self,
        id: &'a str,
        out: &mut Output<'a>,
        path: &mut Vec<&'a str>,
    ) -> Result<(), RenderError> {
        if out.seen_procedures.contains(id) || path.contains(&id) {
            return Ok(());
        }
        let procedure = self.find(id)?;
        path.push(id);
        for before in &procedure.before {
            self.visit(before, out, path)?;
        }
        path.pop();
        if !out.seen_procedures.insert(id) {
            return Ok(());
        }
        out.main
            .extend(self.steps(procedure, &procedure.steps, Part::Steps)?);
        for (part, section) in [
            (Part::IfItFails, &procedure.if_it_fails),
            (Part::AfterUpdate, &procedure.after_update),
        ] {
            let steps = match section {
                Some(Section::Steps(steps)) => self.steps(procedure, steps, part)?,
                Some(Section::Procedure(shared)) if out.seen_sections.insert((part, shared)) => {
                    let shared = self.find(shared)?;
                    self.steps(shared, &shared.steps, part)?
                }
                Some(Section::Procedure(_)) | None => continue,
            };
            match part {
                Part::IfItFails => out.if_it_fails.extend(steps),
                _ => out.after_update.extend(steps),
            }
        }
        Ok(())
    }

    fn find(&self, id: &str) -> Result<&'a Procedure, RenderError> {
        self.context
            .catalog
            .procedures
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| RenderError::UnknownProcedure(id.to_owned()))
    }

    fn steps(
        &self,
        procedure: &Procedure,
        steps: &[Step],
        part: Part,
    ) -> Result<Vec<RenderedStep>, RenderError> {
        let title = pick(&procedure.title, self.language).ok_or_else(|| {
            RenderError::MissingTranslation {
                procedure: procedure.id.clone(),
                step: None,
                language: self.language,
            }
        })?;
        steps
            .iter()
            .filter(|step| self.applies(step.when.as_ref()))
            .map(|step| {
                Ok(RenderedStep {
                    procedure: procedure.id.clone(),
                    procedure_title: title.to_owned(),
                    part,
                    id: step.id.clone(),
                    kind: step.kind,
                    text: self.fill(procedure, step, &step.text)?,
                    detail: step
                        .detail
                        .as_ref()
                        .map(|d| self.fill(procedure, step, d))
                        .transpose()?,
                    menu: step.menu.clone(),
                    duration: step.duration,
                    image: step.image.clone(),
                    sources: step.sources.clone(),
                })
            })
            .collect()
    }

    fn fill(&self, procedure: &Procedure, step: &Step, text: &Text) -> Result<String, RenderError> {
        let raw = pick(text, self.language).ok_or_else(|| RenderError::MissingTranslation {
            procedure: procedure.id.clone(),
            step: Some(step.id.clone()),
            language: self.language,
        })?;
        template::fill(raw, |v| self.value(v, &procedure.id)).map_err(|error| {
            RenderError::Template {
                procedure: procedure.id.clone(),
                step: step.id.clone(),
                error,
            }
        })
    }

    fn applies(&self, when: Option<&StepCondition>) -> bool {
        let Some(when) = when else {
            return true;
        };
        let context = self.context;
        let family = context.train.family().id();
        let (base, full) = (context.train.base(), context.train.to_string());
        (when.packages.is_empty()
            || when
                .packages
                .iter()
                .any(|id| context.recipe.packages.iter().any(|p| &p.id == id)))
            && (when.families.is_empty() || when.families.iter().any(|f| f == family))
            && (when.trains.is_empty()
                || when
                    .trains
                    .iter()
                    .any(|t| pattern::matches(t, &base) || pattern::matches(t, &full)))
            && when.expert.is_none_or(|expert| expert == context.expert)
    }

    fn package(&self, kind: PackageKind) -> Option<&'a RecipePackage> {
        self.context.recipe.packages.iter().find(|p| p.kind == kind)
    }

    fn label(&self, role: MediumRole) -> Option<String> {
        self.context
            .media
            .drives
            .iter()
            .find(|d| d.roles.contains(&role))
            .and_then(|d| d.label.clone())
    }

    fn value(&self, variable: Variable, procedure: &str) -> Option<String> {
        match variable {
            Variable::Train => Some(self.context.train.to_string()),
            Variable::TargetBuild => self
                .context
                .recipe
                .target_build
                .as_ref()
                .map(ToString::to_string),
            Variable::ToolboxName => {
                let id = &self.package(PackageKind::Toolbox)?.id;
                let package = self.context.catalog.packages.iter().find(|p| &p.id == id)?;
                pick(&package.name, self.language).map(str::to_owned)
            }
            Variable::ToolboxVersion => Some(self.package(PackageKind::Toolbox)?.version.clone()),
            Variable::MapVersion => Some(self.package(PackageKind::Maps)?.version.clone()),
            Variable::ToolboxLabel => self.label(MediumRole::Toolbox),
            Variable::FirmwareLabel => self.label(MediumRole::Firmware),
            Variable::MapsLabel => self.label(MediumRole::Maps),
            Variable::ExtrasLabel => self
                .context
                .recipe
                .packages
                .iter()
                .find(|p| p.procedure.as_deref() == Some(procedure))
                .and_then(|pkg| {
                    self.context.media.drives.iter().find(|d| {
                        d.roles.contains(&MediumRole::Extras) && d.packages.contains(&pkg.id)
                    })
                })
                .and_then(|d| d.label.clone())
                .or_else(|| self.label(MediumRole::Extras)),
        }
    }
}
