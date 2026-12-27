//! The compiled catalog: one JSON document the app loads.

use std::cmp::Ordering;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::types::*;

/// Bumped when the bundle layout changes in a way old apps cannot read.
pub const FORMAT: u32 = 3;

/// `YYYY-MM-DD.N`: the UTC build date and a counter for several builds a day.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CatalogVersion {
    date: Date,
    counter: u32,
}

impl CatalogVersion {
    pub fn new(date: Date, counter: u32) -> Option<Self> {
        (counter >= 1).then_some(Self { date, counter })
    }

    pub fn first(date: Date) -> Self {
        Self { date, counter: 1 }
    }

    #[must_use]
    pub fn next(&self) -> Self {
        Self {
            date: self.date.clone(),
            counter: self.counter + 1,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let (date, counter) = s.split_once('.')?;
        if counter.is_empty() || !counter.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        Self::new(Date::parse(date)?, counter.parse().ok()?)
    }

    pub fn date(&self) -> &Date {
        &self.date
    }

    pub fn counter(&self) -> u32 {
        self.counter
    }
}

impl Ord for CatalogVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        self.date
            .cmp(&other.date)
            .then(self.counter.cmp(&other.counter))
    }
}

impl PartialOrd for CatalogVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for CatalogVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.date, self.counter)
    }
}

impl Serialize for CatalogVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for CatalogVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s).ok_or_else(|| {
            serde::de::Error::custom(format!("`{s}` is not a catalog version (YYYY-MM-DD.N)"))
        })
    }
}

/// Everything except the version. Lists are sorted so the same data always
/// serializes to the same bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    pub sources: Vec<Source>,
    pub families: Vec<Family>,
    pub trains: Vec<TrainInfo>,
    pub builds: Vec<Build>,
    pub packages: Vec<Package>,
    pub toolboxes: Vec<Toolbox>,
    pub procedures: Vec<Procedure>,
    pub notes: Vec<Note>,
    pub known_issues: Vec<KnownIssue>,
    pub map_releases: Vec<MapRelease>,
    pub glossary: Vec<Term>,
    pub skins: Vec<Skin>,
}

impl Content {
    pub fn sort(&mut self) {
        self.sources.sort_by(|a, b| a.id.cmp(&b.id));
        self.families.sort_by(|a, b| a.id.cmp(&b.id));
        self.trains.sort_by(|a, b| a.pattern.cmp(&b.pattern));
        self.builds.sort_by(|a, b| {
            a.train
                .cmp(&b.train)
                .then_with(|| a.number.cmp(&b.number))
                .then_with(|| a.kind.as_char().cmp(&b.kind.as_char()))
        });
        self.packages.sort_by(|a, b| a.id.cmp(&b.id));
        self.toolboxes.sort_by(|a, b| a.id.cmp(&b.id));
        self.procedures.sort_by(|a, b| a.id.cmp(&b.id));
        self.notes.sort_by(|a, b| a.id.cmp(&b.id));
        self.known_issues.sort_by(|a, b| a.id.cmp(&b.id));
        self.map_releases.sort_by(|a, b| {
            a.trains
                .cmp(&b.trains)
                .then_with(|| a.published.cmp(&b.published))
                .then_with(|| a.version.cmp(&b.version))
        });
        self.glossary.sort_by(|a, b| a.id.cmp(&b.id));
        self.skins.sort_by(|a, b| a.id.cmp(&b.id));
    }
}

// No deny_unknown_fields here (serde does not support it with flatten); a
// breaking layout change bumps FORMAT instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub format: u32,
    pub version: CatalogVersion,
    #[serde(flatten)]
    pub content: Content,
}

#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    #[error("the catalog is not valid JSON for this app: {0}")]
    Json(#[from] serde_json::Error),
    #[error("catalog format {0} is not supported (this app reads format {FORMAT})")]
    Format(u32),
}

impl Catalog {
    pub fn new(version: CatalogVersion, mut content: Content) -> Self {
        content.sort();
        Self {
            format: FORMAT,
            version,
            content,
        }
    }

    pub fn from_json(bytes: &[u8]) -> Result<Self, BundleError> {
        #[derive(Deserialize)]
        struct Header {
            format: u32,
        }
        // Read on its own first: another format fails to parse as this one,
        // and "missing field" would hide that the app is simply too old.
        let header: Header = serde_json::from_slice(bytes)?;
        if header.format != FORMAT {
            return Err(BundleError::Format(header.format));
        }
        Ok(serde_json::from_slice(bytes)?)
    }

    /// Pretty JSON with a trailing newline. Deterministic for the same catalog.
    pub fn to_json(&self) -> Result<Vec<u8>, BundleError> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(s: &str) -> CatalogVersion {
        CatalogVersion::parse(s).unwrap()
    }

    #[test]
    fn versions_parse_and_order() {
        assert_eq!(version("2026-11-30.2").to_string(), "2026-11-30.2");
        assert!(version("2026-11-30.2") > version("2026-11-30.1"));
        assert!(version("2026-12-01.1") > version("2026-11-30.9"));
        assert!(version("2026-11-30.10") > version("2026-11-30.9"));
        for bad in [
            "2026-11-30",
            "2026-11-30.0",
            "2026-11-30.x",
            "2026-13-01.1",
            "",
        ] {
            assert!(CatalogVersion::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn json_round_trip_is_stable() {
        let catalog = Catalog::new(version("2026-11-30.1"), Content::default());
        let bytes = catalog.to_json().unwrap();
        let back = Catalog::from_json(&bytes).unwrap();
        assert_eq!(back, catalog);
        assert_eq!(back.to_json().unwrap(), bytes);
    }

    #[test]
    fn rejects_other_formats() {
        let json = br#"{"format":99,"version":"2026-11-30.1","sources":[],"families":[],"trains":[],"builds":[],"packages":[],"toolboxes":[],"procedures":[],"notes":[],"known_issues":[],"map_releases":[],"glossary":[],"skins":[]}"#;
        assert!(matches!(
            Catalog::from_json(json),
            Err(BundleError::Format(99))
        ));
    }
}
