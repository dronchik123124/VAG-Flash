use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::error::LogoPackError;
use crate::poi::Date;

const MAX_BYTES: usize = 2 * 1024 * 1024;
const SCHEMA_VERSION: u32 = 1;

/// Why the image may be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// The rights holder allowed it; `terms` says who, when and how.
    Permission,
    /// An open licence; `terms` names it and `attribution` gives the credit.
    License,
    /// No rights apply; `terms` says why.
    PublicDomain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageEntry {
    /// File name inside `logos/`.
    pub file: String,
    pub station: String,
    pub source_url: String,
    pub basis: Basis,
    pub terms: String,
    /// When the source and the terms were checked, `YYYY-MM-DD`.
    pub date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attribution: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub schema_version: u32,
    pub images: Vec<ImageEntry>,
}

impl Provenance {
    pub fn parse(text: &str) -> Result<Self, LogoPackError> {
        if text.len() > MAX_BYTES {
            return Err(LogoPackError::Parse("file is larger than 2 MiB".into()));
        }
        serde_yaml_ng::from_str(text).map_err(|e| LogoPackError::Parse(e.to_string()))
    }

    /// Every problem in the entries, and every mismatch with the PNG files that are
    /// actually there. Empty means the pack may be used.
    pub fn problems(&self, files: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        if self.schema_version != SCHEMA_VERSION {
            out.push(format!(
                "schema_version is {}, expected {SCHEMA_VERSION}",
                self.schema_version
            ));
        }
        if self.images.is_empty() {
            out.push("the pack has no images".into());
        }
        let mut seen = HashSet::new();
        for entry in &self.images {
            let at = &entry.file;
            if !is_png_name(at) {
                out.push(format!(
                    "{at:?}: file must be a plain name of letters, digits, '.', '_' or '-' ending in .png"
                ));
            } else if !seen.insert(at.to_ascii_lowercase()) {
                out.push(format!("{at}: listed twice"));
            } else if !files.iter().any(|f| f == at) {
                out.push(format!("{at}: listed but there is no such image"));
            }
            for (name, value) in [
                ("station", &entry.station),
                ("source_url", &entry.source_url),
                ("terms", &entry.terms),
            ] {
                if value.trim().is_empty() {
                    out.push(format!("{at}: {name} is empty"));
                }
            }
            if !(entry.source_url.starts_with("https://")
                || entry.source_url.starts_with("http://"))
            {
                out.push(format!("{at}: source_url must be an http(s) address"));
            }
            if parse_date(&entry.date).is_none() {
                out.push(format!("{at}: date {:?} is not YYYY-MM-DD", entry.date));
            }
            let credit_given = entry
                .attribution
                .as_deref()
                .is_some_and(|a| !a.trim().is_empty());
            if entry.basis == Basis::License && !credit_given && !is_cc0(&entry.terms) {
                out.push(format!("{at}: a licence needs an attribution line"));
            }
        }
        for file in files {
            if !self.images.iter().any(|e| &e.file == file) {
                out.push(format!("{file}: no provenance entry"));
            }
        }
        out
    }
}

fn is_cc0(terms: &str) -> bool {
    terms.trim_start().to_ascii_uppercase().starts_with("CC0")
}

fn parse_date(text: &str) -> Option<Date> {
    let mut parts = text.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    let date = Date::new(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)?;
    let leap = date.year % 4 == 0 && (date.year % 100 != 0 || date.year % 400 == 0);
    let days = match date.month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (date.day <= days).then_some(date)
}

/// Names a card, a FAT driver and a zip written on another system all agree on.
pub(super) fn is_png_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".png") else {
        return false;
    };
    !stem.is_empty()
        && !stem.starts_with('.')
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}
