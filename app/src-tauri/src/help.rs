//! Search over the guides, known problems and the glossary. Works offline and
//! without an API key; the assistant uses the same search.

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};
use vagflash_catalog::Content;
use vagflash_catalog::types::{AppliesTo, KnownIssue, Procedure, Section, Step, Term, Text};
use vagflash_core::{Train, pattern};

use crate::garage::{Car, Garage};

/// Known issues whose `codes` hold exactly this code, ignoring case and
/// punctuation.
pub fn exact_issues<'a>(content: &'a Content, code: &str) -> Vec<&'a KnownIssue> {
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

fn applies(to: &AppliesTo, car: Option<&Car>) -> bool {
    let Some(car) = car else { return true };
    Train::parse(&car.train).map_or(true, |train| fits_unit(to, &train, car.brand))
}

fn fits_unit(to: &AppliesTo, train: &Train, brand: Option<vagflash_catalog::types::Brand>) -> bool {
    let (base, full) = (train.base(), train.to_string());
    (to.families.is_empty() || to.families.iter().any(|f| f == train.family().id()))
        && (to.trains.is_empty()
            || to
                .trains
                .iter()
                .any(|t| pattern::matches(t, &base) || pattern::matches(t, &full)))
        && (to.brands.is_empty() || brand.is_none_or(|b| to.brands.contains(&b)))
}

/// Both languages inflect words, Ukrainian heavily, so a query word is cut to
/// its beginning: `карту`, `карти` and `картки` all look for `карт`.
fn stems(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.chars().collect::<Vec<_>>())
        .filter(|w| w.len() >= 3 || w.iter().any(char::is_ascii_digit))
        .map(|w| {
            let keep = if w.len() > 5 {
                w.len() - 2
            } else {
                w.len().min(4)
            };
            w[..keep].iter().collect()
        })
        .collect()
}

fn score(stems: &[String], title: &str, body: &str) -> usize {
    let (title, body) = (title.to_lowercase(), body.to_lowercase());
    stems
        .iter()
        .map(|s| 3 * usize::from(title.contains(s)) + usize::from(body.contains(s)))
        .sum()
}

fn both(text: &Text) -> String {
    format!("{} {}", text.en, text.uk)
}

pub(crate) fn section_steps<'a>(content: &'a Content, section: Option<&'a Section>) -> &'a [Step] {
    match section {
        Some(Section::Steps(steps)) => steps,
        Some(Section::Procedure(id)) => content
            .procedures
            .iter()
            .find(|p| &p.id == id)
            .map_or(&[], |p| &p.steps),
        None => &[],
    }
}

fn top<T>(mut found: Vec<(usize, T)>, count: usize) -> Vec<T> {
    found.retain(|(score, _)| *score > 0);
    found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    found.into_iter().take(count).map(|(_, v)| v).collect()
}

#[derive(Debug)]
pub struct Found<'a> {
    pub guides: Vec<&'a Procedure>,
    pub problems: Vec<&'a KnownIssue>,
    pub terms: Vec<&'a Term>,
}

pub fn search<'a>(content: &'a Content, query: &str, car: Option<&Car>, expert: bool) -> Found<'a> {
    let words = stems(query);
    let guides = content
        .procedures
        .iter()
        .filter(|p| (expert || !p.expert_only) && applies(&p.applies_to, car))
        .map(|p| {
            let body: String = p
                .steps
                .iter()
                .chain(section_steps(content, p.if_it_fails.as_ref()))
                .map(|s| {
                    let detail = s.detail.as_ref().map(both).unwrap_or_default();
                    format!("{} {detail} {} ", both(&s.text), s.menu.join(" "))
                })
                .collect();
            let title = format!("{} {}", both(&p.title), p.id);
            (score(&words, &title, &body), p)
        })
        .collect();
    let exact = exact_issues(content, query);
    let problems = content
        .known_issues
        .iter()
        .filter(|i| applies(&i.applies_to, car))
        .map(|i| {
            let found = if exact.iter().any(|e| e.id == i.id) {
                usize::MAX
            } else {
                score(
                    &words,
                    &format!("{} {}", both(&i.symptom), i.codes.join(" ")),
                    &format!("{} {}", both(&i.cause), both(&i.fix)),
                )
            };
            (found, i)
        })
        .collect();
    let terms = content
        .glossary
        .iter()
        .map(|t| (score(&words, &both(&t.term), &both(&t.text)), t))
        .collect();
    Found {
        guides: top(guides, 6),
        problems: top(problems, 4),
        terms: top(terms, 4),
    }
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct HelpResults {
    /// Ids, best match first; the page already has the guides.
    pub guides: Vec<String>,
    pub problems: Vec<KnownIssue>,
    pub terms: Vec<Term>,
}

#[tauri::command]
#[specta::specta]
pub fn help_search<R: Runtime>(
    app: AppHandle<R>,
    query: String,
    car_id: Option<String>,
) -> HelpResults {
    let car = car_id.and_then(|id| app.try_state::<Garage>()?.get(&id).ok());
    let expert = crate::settings::expert(&app);
    let Some(catalog) = crate::catalog::state(&app) else {
        return HelpResults {
            guides: vec![],
            problems: vec![],
            terms: vec![],
        };
    };
    let found = search(&catalog.content, &query, car.as_ref(), expert);
    HelpResults {
        guides: found.guides.iter().map(|p| p.id.clone()).collect(),
        problems: found.problems.into_iter().cloned().collect(),
        terms: found.terms.into_iter().cloned().collect(),
    }
}

/// Every word of the glossary, for the list on the Guides page.
#[tauri::command]
#[specta::specta]
pub fn catalog_glossary<R: Runtime>(app: AppHandle<R>) -> Vec<Term> {
    crate::catalog::state(&app)
        .map(|c| c.content.glossary.clone())
        .unwrap_or_default()
}
