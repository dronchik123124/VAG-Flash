use std::collections::BTreeMap;

use super::error::PoiError;
use super::icons::Glyph;

/// UI language of the unit, written the way the package files do: `uk_UA`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Language(String);

impl Language {
    pub const EN_GB: &'static str = "en_GB";

    pub fn en_gb() -> Self {
        Self(Self::EN_GB.to_owned())
    }

    pub fn new(code: &str) -> Result<Self, PoiError> {
        let b = code.as_bytes();
        let ok = b.len() == 5
            && b[0].is_ascii_lowercase()
            && b[1].is_ascii_lowercase()
            && b[2] == b'_'
            && b[3].is_ascii_uppercase()
            && b[4].is_ascii_uppercase();
        if ok {
            Ok(Self(code.to_owned()))
        } else {
            Err(PoiError::BadLanguage(code.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `uk_UA` becomes `uk-UA`, the form used in `strings_*.xml` file names.
    pub fn file_tag(&self) -> String {
        self.0.replace('_', "-")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

impl Date {
    pub fn new(year: u16, month: u8, day: u8) -> Option<Self> {
        let ok =
            (2000..=2999).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day);
        ok.then_some(Self { year, month, day })
    }

    /// `29.10.2026`, as shown on the unit.
    pub fn display(&self) -> String {
        format!("{:02}.{:02}.{:04}", self.day, self.month, self.year)
    }

    /// `20261029`, the `Version` value in `metainfo2.txt`.
    pub fn compact(&self) -> String {
        format!("{:04}{:02}{:02}", self.year, self.month, self.day)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Icon {
    pub glyph: Glyph,
    pub color: Rgb,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Point {
    pub lat: f64,
    pub lon: f64,
    pub name: String,
    pub zip: Option<String>,
    pub city: Option<String>,
    pub street: Option<String>,
    pub house_number: Option<String>,
    pub phone: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Category {
    /// Lowercase ASCII letters, digits, `-` and `_`; names the icon files.
    pub key: String,
    /// Must contain `en_GB`, which the unit falls back to.
    pub names: BTreeMap<Language, String>,
    pub icon: Icon,
    /// The unit announces approaching points of a warnable category.
    pub warnable: bool,
    /// How far out the unit draws the points. The reference package uses 5 to 200.
    pub zoom_max: u16,
    pub points: Vec<Point>,
}

#[derive(Debug, Clone)]
pub struct PoiSet {
    pub date: Date,
    pub categories: Vec<Category>,
}

/// One unit family's package layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Family {
    /// MIB2 High: `PersonalPOI/Package/0/default` with `poidata.db`.
    High,
    /// MIB2 Standard Technisat (MST2): `personalpoi/ppoidb/1/default` with `poidata.db3`.
    /// The database holds one name per category, in `language`; every category needs a
    /// name in it, and the names must differ.
    Tsd { language: Language },
}

pub const MAX_CATEGORIES: usize = 200;

impl PoiSet {
    pub fn point_count(&self) -> usize {
        self.categories.iter().map(|c| c.points.len()).sum()
    }

    /// Formats that keep one name per category need it in `language`, and unique.
    pub fn validate_single_language(&self, language: &Language) -> Result<(), PoiError> {
        let mut seen = std::collections::BTreeSet::new();
        for c in &self.categories {
            let bad = |reason| PoiError::BadCategory {
                key: c.key.clone(),
                reason,
            };
            match c.names.get(language).map(|n| n.trim()) {
                None | Some("") => return Err(bad("missing a name in the format's language")),
                Some(name) if !seen.insert(name) => {
                    return Err(bad("name is used by another category"));
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), PoiError> {
        if self.categories.is_empty() {
            return Err(PoiError::NoCategories);
        }
        if self.categories.len() > MAX_CATEGORIES {
            return Err(PoiError::TooManyCategories(self.categories.len()));
        }
        let mut seen = std::collections::BTreeSet::new();
        for c in &self.categories {
            let bad = |reason| PoiError::BadCategory {
                key: c.key.clone(),
                reason,
            };
            let key_ok = !c.key.is_empty()
                && c.key.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_'
                });
            if !key_ok {
                return Err(bad(
                    "key must be lowercase ASCII letters, digits, '-' or '_'",
                ));
            }
            if !seen.insert(c.key.as_str()) {
                return Err(bad("duplicate key"));
            }
            let en = c.names.get(&Language::en_gb());
            if en.is_none_or(|n| n.trim().is_empty()) {
                return Err(bad("missing English name"));
            }
            if c.names.values().any(|n| n.trim().is_empty()) {
                return Err(bad("empty name"));
            }
            if c.zoom_max == 0 {
                return Err(bad("zoom_max must be positive"));
            }
            for (index, p) in c.points.iter().enumerate() {
                let bad_point = |reason| PoiError::BadPoint {
                    key: c.key.clone(),
                    index,
                    reason,
                };
                if !(p.lat.is_finite() && (-90.0..=90.0).contains(&p.lat)) {
                    return Err(bad_point("latitude out of range"));
                }
                if !(p.lon.is_finite() && (-180.0..=180.0).contains(&p.lon)) {
                    return Err(bad_point("longitude out of range"));
                }
                if p.name.trim().is_empty() {
                    return Err(bad_point("empty name"));
                }
            }
        }
        Ok(())
    }
}
