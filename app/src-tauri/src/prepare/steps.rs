//! The in-car steps of a job, rendered by the guide engine.

use serde::{Deserialize, Serialize};
use vagflash_catalog::Content;
use vagflash_catalog::types::StepType;
use vagflash_core::Train;
use vagflash_guide::{Context, Language, Part, render};

use super::record::JobRecord;
use crate::error::{CommandError, CommandResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum GuideLanguage {
    En,
    Uk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum StepPart {
    Steps,
    IfItFails,
    AfterUpdate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct StepView {
    /// Stable within a job: `procedure/part/step`, what `steps_done` holds.
    pub key: String,
    pub procedure: String,
    pub procedure_title: String,
    pub part: StepPart,
    pub id: String,
    pub kind: StepType,
    pub text: String,
    pub detail: Option<String>,
    pub menu: Vec<String>,
    pub duration: Option<u32>,
    pub sources: Vec<String>,
}

pub fn step_key(procedure: &str, part: StepPart, id: &str) -> String {
    let part = match part {
        StepPart::Steps => "steps",
        StepPart::IfItFails => "if_it_fails",
        StepPart::AfterUpdate => "after_update",
    };
    format!("{procedure}/{part}/{id}")
}

pub fn steps(
    record: &JobRecord,
    content: &Content,
    language: GuideLanguage,
) -> CommandResult<Vec<StepView>> {
    let train = Train::parse(&record.train_before)
        .map_err(|e| CommandError::new("garage_invalid_train").with("reason", e.code()))?;
    let context = Context {
        catalog: content,
        train: &train,
        recipe: &record.plan.recipe,
        media: &record.plan.media,
        expert: record.expert,
    };
    let language = match language {
        GuideLanguage::En => Language::En,
        GuideLanguage::Uk => Language::Uk,
    };
    let rendered = render(&record.plan.procedures, &context, language).map_err(|e| {
        tracing::warn!("cannot render steps: {e}");
        CommandError::new(e.code())
    })?;
    Ok(rendered
        .into_iter()
        .map(|s| {
            let part = match s.part {
                Part::Steps => StepPart::Steps,
                Part::IfItFails => StepPart::IfItFails,
                Part::AfterUpdate => StepPart::AfterUpdate,
            };
            StepView {
                key: step_key(&s.procedure, part, &s.id),
                procedure: s.procedure,
                procedure_title: s.procedure_title,
                part,
                id: s.id,
                kind: s.kind,
                text: s.text,
                detail: s.detail,
                menu: s.menu,
                duration: s.duration,
                sources: s.sources,
            }
        })
        .collect())
}
