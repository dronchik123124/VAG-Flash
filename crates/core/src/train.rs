//! Software train strings such as `MHI2_ER_VWG11_P3301`.
//!
//! Prefix, supplier, region and build letter meanings follow the MIB wiki train
//! page: <https://github.com/LateAlways/mibwiki-mirror/blob/main/docs/General%20information/Train%20version/index.md>

use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    Mib1Entry,
    Mib1Standard,
    Mib1High,
    Mib2Entry,
    Mib2Standard,
    Mib2High,
    Mib25High,
    Mib2StandardPlus,
    Mib2HighPlus,
    Mib2HighScale,
    Mib3Entry,
    Mib3Standard,
    Mib3High,
    Mib3Premium,
    Mib3Basic,
    AudiMmi3gBasic,
    AudiMmi3gHigh,
    AudiMmi3gPlus,
    Unknown,
}

impl Family {
    pub const ALL: [Family; 19] = [
        Self::Mib1Entry,
        Self::Mib1Standard,
        Self::Mib1High,
        Self::Mib2Entry,
        Self::Mib2Standard,
        Self::Mib2High,
        Self::Mib25High,
        Self::Mib2StandardPlus,
        Self::Mib2HighPlus,
        Self::Mib2HighScale,
        Self::Mib3Entry,
        Self::Mib3Standard,
        Self::Mib3High,
        Self::Mib3Premium,
        Self::Mib3Basic,
        Self::AudiMmi3gBasic,
        Self::AudiMmi3gHigh,
        Self::AudiMmi3gPlus,
        Self::Unknown,
    ];

    /// Stable id shared with the catalog's `families.yaml`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Mib1Entry => "mib1_entry",
            Self::Mib1Standard => "mib1_standard",
            Self::Mib1High => "mib1_high",
            Self::Mib2Entry => "mib2_entry",
            Self::Mib2Standard => "mib2_standard",
            Self::Mib2High => "mib2_high",
            Self::Mib25High => "mib25_high",
            Self::Mib2StandardPlus => "mib2_standard_plus",
            Self::Mib2HighPlus => "mib2_high_plus",
            Self::Mib2HighScale => "mib2_high_scale",
            Self::Mib3Entry => "mib3_entry",
            Self::Mib3Standard => "mib3_standard",
            Self::Mib3High => "mib3_high",
            Self::Mib3Premium => "mib3_premium",
            Self::Mib3Basic => "mib3_basic",
            Self::AudiMmi3gBasic => "audi_mmi3g_basic",
            Self::AudiMmi3gHigh => "audi_mmi3g_high",
            Self::AudiMmi3gPlus => "audi_mmi3g_plus",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Supplier {
    Panasonic,
    Harman,
    /// Harman and Aisin, as the wiki lists MHI2 and MHI2Q.
    HarmanAisin,
    Lg,
    TechnisatPreh,
    Delphi,
    Aptiv,
    Alpine,
    PrehJoynext,
    Unknown,
}

/// Train prefix. Unknown prefixes are accepted only when the rest of the
/// string has a known region and a valid build, so new units still parse.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Prefix {
    Ment,
    Mstd,
    Mhig,
    Men2,
    Mst2,
    Cns2,
    Mhi2,
    Mhi2q,
    Ms2p,
    Mh2p,
    Mhs2,
    Men3,
    Moi3,
    Cns3,
    Mhi3,
    Mpr3,
    Mba3,
    Bnav,
    /// MMI 3G Basic as the unit's own log names it; the version screen
    /// shows `BNav`.
    Bbt,
    Hnav,
    HnPlus,
    HnPlusR,
    Other(String),
}

impl Prefix {
    const KNOWN: [Prefix; 22] = [
        Self::Ment,
        Self::Mstd,
        Self::Mhig,
        Self::Men2,
        Self::Mst2,
        Self::Cns2,
        Self::Mhi2,
        Self::Mhi2q,
        Self::Ms2p,
        Self::Mh2p,
        Self::Mhs2,
        Self::Men3,
        Self::Moi3,
        Self::Cns3,
        Self::Mhi3,
        Self::Mpr3,
        Self::Mba3,
        Self::Bnav,
        Self::Bbt,
        Self::Hnav,
        Self::HnPlus,
        Self::HnPlusR,
    ];

    pub fn as_str(&self) -> &str {
        match self {
            Self::Ment => "MENT",
            Self::Mstd => "MSTD",
            Self::Mhig => "MHIG",
            Self::Men2 => "MEN2",
            Self::Mst2 => "MST2",
            Self::Cns2 => "CNS2",
            Self::Mhi2 => "MHI2",
            Self::Mhi2q => "MHI2Q",
            Self::Ms2p => "MS2p",
            Self::Mh2p => "MH2p",
            Self::Mhs2 => "MHS2",
            Self::Men3 => "MEN3",
            Self::Moi3 => "MOI3",
            Self::Cns3 => "CNS3",
            Self::Mhi3 => "MHI3",
            Self::Mpr3 => "MPR3",
            Self::Mba3 => "MBA3",
            Self::Bnav => "BNAV",
            Self::Bbt => "BBT",
            Self::Hnav => "HNAV",
            Self::HnPlus => "HN+",
            Self::HnPlusR => "HN+R",
            Self::Other(s) => s,
        }
    }

    /// A known prefix, ignoring case.
    pub fn known(s: &str) -> Option<Self> {
        Self::KNOWN
            .into_iter()
            .find(|p| p.as_str().eq_ignore_ascii_case(s))
    }

    pub fn family(&self) -> Family {
        match self {
            Self::Ment => Family::Mib1Entry,
            Self::Mstd => Family::Mib1Standard,
            Self::Mhig => Family::Mib1High,
            Self::Men2 => Family::Mib2Entry,
            Self::Mst2 | Self::Cns2 => Family::Mib2Standard,
            Self::Mhi2 | Self::Mhi2q => Family::Mib2High,
            Self::Ms2p => Family::Mib2StandardPlus,
            Self::Mh2p => Family::Mib2HighPlus,
            Self::Mhs2 => Family::Mib2HighScale,
            Self::Men3 => Family::Mib3Entry,
            Self::Moi3 | Self::Cns3 => Family::Mib3Standard,
            Self::Mhi3 => Family::Mib3High,
            Self::Mpr3 => Family::Mib3Premium,
            Self::Mba3 => Family::Mib3Basic,
            // A 3G Basic (variant 9302) logged BBT_EU_P0029_D1:
            // https://github.com/dspl1236/MMI3G-Toolkit/issues/59
            Self::Bnav | Self::Bbt => Family::AudiMmi3gBasic,
            Self::Hnav => Family::AudiMmi3gHigh,
            Self::HnPlus | Self::HnPlusR => Family::AudiMmi3gPlus,
            Self::Other(_) => Family::Unknown,
        }
    }

    /// Whether a real train of this prefix confirmed the
    /// `PREFIX_REGION_BRAND[_PLATFORM]_BUILD` layout. Others keep their middle raw.
    fn layout_confirmed(&self) -> bool {
        matches!(
            self,
            Self::Mhig
                | Self::Mst2
                | Self::Cns2
                | Self::Mhi2
                | Self::Mhi2q
                | Self::Mhs2
                | Self::Men3
                | Self::Moi3
                | Self::Cns3
                | Self::Mhi3
                | Self::Mpr3
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Region {
    Eu,
    Er,
    Us,
    Nar,
    Cn,
    Jp,
    Kr,
    Tw,
    RoA,
    RoW,
    As,
    Other(String),
}

impl Region {
    const KNOWN: [Region; 11] = [
        Self::Eu,
        Self::Er,
        Self::Us,
        Self::Nar,
        Self::Cn,
        Self::Jp,
        Self::Kr,
        Self::Tw,
        Self::RoA,
        Self::RoW,
        Self::As,
    ];

    pub fn as_str(&self) -> &str {
        match self {
            Self::Eu => "EU",
            Self::Er => "ER",
            Self::Us => "US",
            Self::Nar => "NAR",
            Self::Cn => "CN",
            Self::Jp => "JP",
            Self::Kr => "KR",
            Self::Tw => "TW",
            Self::RoA => "RoA",
            Self::RoW => "RoW",
            Self::As => "AS",
            Self::Other(s) => s,
        }
    }

    fn known(s: &str) -> Option<Self> {
        Self::KNOWN
            .into_iter()
            .find(|r| r.as_str().eq_ignore_ascii_case(s))
    }

    fn parse(s: &str) -> Option<Self> {
        Self::known(s).or_else(|| {
            let shaped = s.eq_ignore_ascii_case("CN2")
                || (2..=4).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphabetic());
            shaped.then(|| Self::Other(s.to_ascii_uppercase()))
        })
    }
}

/// Brand variant such as `VWG11` or `AU57x`. The brand letters it starts with
/// are upper case on every unit; the rest is kept as written because some
/// variants contain lowercase letters. Compared case-insensitively.
#[derive(Debug, Clone, Eq)]
pub struct BrandVariant(String);

impl BrandVariant {
    fn parse(s: &str) -> Option<Self> {
        let shaped = (2..=8).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric());
        let brand = s
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(s.len());
        shaped.then(|| Self(s[..brand].to_ascii_uppercase() + &s[brand..]))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl PartialEq for BrandVariant {
    fn eq(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
    }
}

impl Hash for BrandVariant {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_ascii_lowercase().hash(state);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    Pq,
    Zr,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pq => "PQ",
            Self::Zr => "ZR",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        [Self::Pq, Self::Zr]
            .into_iter()
            .find(|p| p.as_str().eq_ignore_ascii_case(s))
    }
}

/// Build letter: engineering, customer update, production, release, security fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BuildKind {
    E,
    K,
    P,
    R,
    S,
}

impl BuildKind {
    pub fn as_char(self) -> char {
        match self {
            Self::E => 'E',
            Self::K => 'K',
            Self::P => 'P',
            Self::R => 'R',
            Self::S => 'S',
        }
    }

    fn from_char(c: char) -> Option<Self> {
        match c.to_ascii_uppercase() {
            'E' => Some(Self::E),
            'K' => Some(Self::K),
            'P' => Some(Self::P),
            'R' => Some(Self::R),
            'S' => Some(Self::S),
            _ => None,
        }
    }
}

/// Trailing supplier letter on MIB2 Standard builds (`P0480T`, `xxxxD`)
/// and MIB3 builds (`R9690L` LG, `P33000P` Preh, `R75700J`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuildSuffix {
    T,
    D,
    L,
    P,
    J,
}

impl BuildSuffix {
    pub fn as_char(self) -> char {
        match self {
            Self::T => 'T',
            Self::D => 'D',
            Self::L => 'L',
            Self::P => 'P',
            Self::J => 'J',
        }
    }

    fn from_char(c: char) -> Option<Self> {
        match c.to_ascii_uppercase() {
            'T' => Some(Self::T),
            'D' => Some(Self::D),
            'L' => Some(Self::L),
            'P' => Some(Self::P),
            'J' => Some(Self::J),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Build {
    kind: BuildKind,
    // Kept as text: leading zeros are part of the build (`P0480T`).
    digits: String,
    suffix: Option<BuildSuffix>,
}

impl Build {
    pub fn kind(&self) -> BuildKind {
        self.kind
    }

    pub fn digits(&self) -> &str {
        &self.digits
    }

    pub fn number(&self) -> u32 {
        self.digits.parse().unwrap_or(0)
    }

    pub fn suffix(&self) -> Option<BuildSuffix> {
        self.suffix
    }

    pub fn parse(s: &str) -> Option<Self> {
        let mut chars = s.chars();
        let kind = BuildKind::from_char(chars.next()?)?;
        let rest = chars.as_str();
        let (digits, suffix) = match BuildSuffix::from_char(rest.chars().last()?) {
            Some(suffix) => (&rest[..rest.len() - 1], Some(suffix)),
            None => (rest, None),
        };
        let shaped = (1..=6).contains(&digits.len()) && digits.chars().all(|c| c.is_ascii_digit());
        shaped.then(|| Self {
            kind,
            digits: digits.to_owned(),
            suffix,
        })
    }
}

impl fmt::Display for Build {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.kind.as_char(), self.digits)?;
        if let Some(suffix) = self.suffix {
            write!(f, "{}", suffix.as_char())?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Train {
    prefix: Prefix,
    region: Option<Region>,
    brand: Option<BrandVariant>,
    platform: Option<Platform>,
    /// Middle parts of trains whose layout is not confirmed, kept as written.
    raw: Vec<String>,
    build: Option<Build>,
    /// Parts after the build on unconfirmed layouts (`_D1`, `_4` on MMI 3G),
    /// kept as written; not part of [`Train::base`].
    tail: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainPart {
    Whole,
    Prefix,
    Region,
    Brand,
    Platform,
    Build,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("the train is empty")]
    Empty,
    #[error("part {0} of the train is empty")]
    EmptyPart(usize),
    #[error("the train is incomplete: {0:?} is missing")]
    Missing(TrainPart),
    #[error("the train has too many parts")]
    TooManyParts,
    #[error("unknown train prefix `{0}`")]
    UnknownPrefix(String),
    #[error("`{0}` is not a valid region")]
    InvalidRegion(String),
    #[error("`{0}` is not a valid brand variant")]
    InvalidBrand(String),
    #[error("`{0}` is not a valid platform (PQ or ZR)")]
    InvalidPlatform(String),
    #[error("`{0}` is not a valid build")]
    InvalidBuild(String),
}

impl ParseError {
    /// Which part of the train failed, for highlighting in the UI.
    pub fn part(&self) -> TrainPart {
        match self {
            Self::Empty | Self::EmptyPart(_) | Self::TooManyParts => TrainPart::Whole,
            Self::Missing(part) => *part,
            Self::UnknownPrefix(_) => TrainPart::Prefix,
            Self::InvalidRegion(_) => TrainPart::Region,
            Self::InvalidBrand(_) => TrainPart::Brand,
            Self::InvalidPlatform(_) => TrainPart::Platform,
            Self::InvalidBuild(_) => TrainPart::Build,
        }
    }

    /// Stable code for UI messages.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::EmptyPart(_) => "empty_part",
            Self::Missing(_) => "missing_part",
            Self::TooManyParts => "too_many_parts",
            Self::UnknownPrefix(_) => "unknown_prefix",
            Self::InvalidRegion(_) => "invalid_region",
            Self::InvalidBrand(_) => "invalid_brand",
            Self::InvalidPlatform(_) => "invalid_platform",
            Self::InvalidBuild(_) => "invalid_build",
        }
    }
}

impl Train {
    pub fn parse(input: &str) -> Result<Self, ParseError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(ParseError::Empty);
        }
        let parts: Vec<&str> = input.split('_').collect();
        if let Some(i) = parts.iter().position(|p| p.is_empty()) {
            return Err(ParseError::EmptyPart(i + 1));
        }
        let Some(prefix) = Prefix::known(parts[0]) else {
            return Self::parse_unknown_prefix(&parts);
        };
        if parts.len() < 2 {
            return Err(ParseError::Missing(TrainPart::Region));
        }
        if prefix.layout_confirmed() {
            Self::parse_confirmed(prefix, &parts[1..])
        } else {
            Ok(Self::parse_loose(prefix, &parts[1..]))
        }
    }

    fn parse_confirmed(prefix: Prefix, rest: &[&str]) -> Result<Self, ParseError> {
        let region =
            Region::parse(rest[0]).ok_or_else(|| ParseError::InvalidRegion(rest[0].to_owned()))?;
        let Some(brand) = rest.get(1) else {
            return Err(ParseError::Missing(TrainPart::Brand));
        };
        let brand = BrandVariant::parse(brand)
            .ok_or_else(|| ParseError::InvalidBrand((*brand).to_owned()))?;
        let (platform, build) = match &rest[2..] {
            [] => return Err(ParseError::Missing(TrainPart::Build)),
            [build] => (None, *build),
            [platform, build] if prefix == Prefix::Mst2 || prefix == Prefix::Cns2 => {
                let platform = Platform::parse(platform)
                    .ok_or_else(|| ParseError::InvalidPlatform((*platform).to_owned()))?;
                (Some(platform), *build)
            }
            _ => return Err(ParseError::TooManyParts),
        };
        let build =
            Build::parse(build).ok_or_else(|| ParseError::InvalidBuild(build.to_owned()))?;
        Ok(Self {
            prefix,
            region: Some(region),
            brand: Some(brand),
            platform,
            raw: Vec::new(),
            build: Some(build),
            tail: Vec::new(),
        })
    }

    fn parse_loose(prefix: Prefix, rest: &[&str]) -> Self {
        // https://mib-helper.com/show.php?all=firmwares lists VW triples including MEN2_WW_VWPQM.
        if matches!(prefix, Prefix::Ment | Prefix::Mstd | Prefix::Men2)
            && let [_, variant, _] = rest
            && variant.to_ascii_uppercase().starts_with("VW")
            && let Ok(train) = Self::parse_confirmed(prefix.clone(), rest)
        {
            return train;
        }
        let mut rest = rest;
        let region = Region::known(rest[0]);
        if region.is_some() {
            rest = &rest[1..];
        }
        // The build is the last part shaped like one; MMI 3G and MH2p trains
        // can carry more after it (`HNav_EU_K0257_6_D1`).
        let at = rest.iter().rposition(|b| Build::parse(b).is_some());
        let owned = |parts: &[&str]| parts.iter().map(|s| (*s).to_owned()).collect();
        match at {
            Some(at) => {
                let brand = match (&prefix, &rest[..at]) {
                    (Prefix::Mh2p, [variant]) if region.is_some() => BrandVariant::parse(variant),
                    _ => None,
                };
                Self {
                    prefix,
                    region,
                    raw: if brand.is_some() {
                        Vec::new()
                    } else {
                        owned(&rest[..at])
                    },
                    brand,
                    platform: None,
                    build: Build::parse(rest[at]),
                    tail: owned(&rest[at + 1..]),
                }
            }
            None => Self {
                prefix,
                region,
                brand: None,
                platform: None,
                raw: owned(rest),
                build: None,
                tail: Vec::new(),
            },
        }
    }

    fn parse_unknown_prefix(parts: &[&str]) -> Result<Self, ParseError> {
        let prefix = parts[0];
        let shaped = (3..=6).contains(&prefix.len())
            && prefix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '+');
        let unknown = || ParseError::UnknownPrefix(prefix.to_owned());
        if !shaped || parts.len() < 3 {
            return Err(unknown());
        }
        let train = Self::parse_loose(Prefix::Other(prefix.to_ascii_uppercase()), &parts[1..]);
        if train.region.is_none() || train.build.is_none() {
            return Err(unknown());
        }
        Ok(train)
    }

    pub fn prefix(&self) -> &Prefix {
        &self.prefix
    }

    pub fn family(&self) -> Family {
        let family = self.prefix.family();
        // The wiki calls the VWG13 variant of MHI2 "MIB2.5".
        if family == Family::Mib2High
            && self
                .brand
                .as_ref()
                .is_some_and(|b| b.as_str().eq_ignore_ascii_case("VWG13"))
        {
            return Family::Mib25High;
        }
        family
    }

    pub fn supplier(&self) -> Supplier {
        match &self.prefix {
            Prefix::Mstd | Prefix::Men3 => Supplier::Panasonic,
            Prefix::Mhig => Supplier::Harman,
            Prefix::Mhi2 | Prefix::Mhi2q => Supplier::HarmanAisin,
            Prefix::Men2 => Supplier::Lg,
            Prefix::Mst2 => match self.build.as_ref().and_then(Build::suffix) {
                Some(BuildSuffix::T) => Supplier::TechnisatPreh,
                Some(BuildSuffix::D) => Supplier::Delphi,
                _ => Supplier::Unknown,
            },
            Prefix::Cns2 | Prefix::Mhs2 => Supplier::Delphi,
            Prefix::Ms2p | Prefix::Mhi3 | Prefix::Mpr3 | Prefix::Mba3 => Supplier::Aptiv,
            Prefix::Mh2p => Supplier::Alpine,
            Prefix::Cns3 => Supplier::PrehJoynext,
            // The wiki lists MOI3 under both LG and Preh/Joynext; the build
            // letter tells them apart (`R9690L` LG, `P33000P` Preh):
            // https://github.com/lipedesign/mib3-moi3-lg-research/blob/main/docs/firmware.md
            Prefix::Moi3 => match self.build.as_ref().and_then(Build::suffix) {
                Some(BuildSuffix::L) => Supplier::Lg,
                Some(BuildSuffix::P | BuildSuffix::J) => Supplier::PrehJoynext,
                _ => Supplier::Unknown,
            },
            Prefix::Ment
            | Prefix::Bnav
            | Prefix::Bbt
            | Prefix::Hnav
            | Prefix::HnPlus
            | Prefix::HnPlusR
            | Prefix::Other(_) => Supplier::Unknown,
        }
    }

    pub fn region(&self) -> Option<&Region> {
        self.region.as_ref()
    }

    pub fn brand(&self) -> Option<&BrandVariant> {
        self.brand.as_ref()
    }

    pub fn platform(&self) -> Option<Platform> {
        self.platform
    }

    pub fn raw_parts(&self) -> &[String] {
        &self.raw
    }

    pub fn build(&self) -> Option<&Build> {
        self.build.as_ref()
    }

    pub fn tail_parts(&self) -> &[String] {
        &self.tail
    }

    /// The train without its build, as used for catalog lookups (`MHI2_ER_VWG11`).
    pub fn base(&self) -> String {
        let mut parts: Vec<&str> = vec![self.prefix.as_str()];
        if let Some(region) = &self.region {
            parts.push(region.as_str());
        }
        if let Some(brand) = &self.brand {
            parts.push(brand.as_str());
        }
        if let Some(platform) = self.platform {
            parts.push(platform.as_str());
        }
        parts.extend(self.raw.iter().map(String::as_str));
        parts.join("_")
    }
}

impl fmt::Display for Train {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.base())?;
        if let Some(build) = &self.build {
            write!(f, "_{build}")?;
        }
        for part in &self.tail {
            write!(f, "_{part}")?;
        }
        Ok(())
    }
}

impl FromStr for Train {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for Build {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Build {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("`{s}` is not a valid build")))
    }
}

impl Serialize for Train {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Train {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn parse(s: &str) -> Train {
        Train::parse(s).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    #[test]
    fn real_examples_round_trip() {
        let examples = [
            "MHI2_ER_VWG11_P3301",
            "MHI2_ER_SKG11_K3343",
            "MHI2_ER_SEG11_P4709",
            "MHI2_ER_AUG22_K3346",
            "MHI2_ER_AU57x_K3663",
            "MHI2_US_AU57x_K3341",
            "MHI2_US_AU62x_P5181",
            "MHI2_US_AUG22_P3252",
            "MHI2Q_US_AUG22_P5145",
            "MHI2Q_ER_AUG22_P5092",
            "MST2_EU_VW_ZR_P0480T",
            "MST2_EU_SE_ZR_P0516T",
            "MST2_EU_SE_ZR_P0253T",
            "MST2_EU_VW_PQ_P0254T",
            "MHS2_US_AU_P2037",
            "MHIG_EU_VW_K1550",
            "HN+R_EU_AU_K0900",
            // MIB3, from the sources in docs/SOURCES.md ("MIB3").
            "MOI3_EU_VW_R8030L",
            "MOI3_EU_VW_R9690L",
            "MOI3_EU_VWMQB_P27800P",
            "MOI3_EU_VWMQB_P33000P",
            "MOI3_EU_SE_R9890L",
            "MOI3_EU_SE_E9400L",
            "MOI3_EU_SKMQB_P30603P",
            "MOI3_RW_VWMQB_P33000P",
            "MEN3_EU_SK370_P3355L",
            "CNS3_CN_VW37W_R75700J",
            "MHI3_ER_AU_P4398",
            "MHI3_US_AU_P3696",
            "MHI3_AS_AUASUV_P3873",
            "MPR3_ER_AU_P3853",
            "MPR3_ER_AU_P3695",
            // MH2p and MMI 3G, same file, sections "MH2p" and "Audi MMI 3G".
            "MH2p_ER_AU_P2873",
            "MH2p_ER_AUG35_P2873",
            "MH2p_ER_POG35_K2872",
            "MH2p_US_PO416_P2656",
            "MH2p_ER_VWG36_P2869",
            "BBT_EU_P0029_D1",
            "HNAV_US_K0133_3",
            "HNAV_EU_K0257_6_D1",
            "HN+_US_AU3G_K0942_6",
            "HN+R_EU_AU_K0942_4",
            "HN+R_US_AU_K1500_R",
        ];
        for s in examples {
            let train = parse(s);
            assert_eq!(train.to_string(), s);
            assert_eq!(parse(&train.to_string()), train);
        }
    }

    #[test]
    fn decodes_mhi2() {
        let t = parse("MHI2_ER_VWG11_P3301");
        assert_eq!(t.prefix(), &Prefix::Mhi2);
        assert_eq!(t.family(), Family::Mib2High);
        assert_eq!(t.supplier(), Supplier::HarmanAisin);
        assert_eq!(t.region(), Some(&Region::Er));
        assert_eq!(t.brand().map(BrandVariant::as_str), Some("VWG11"));
        let build = t.build().unwrap();
        assert_eq!(build.kind(), BuildKind::P);
        assert_eq!(build.number(), 3301);
        assert_eq!(t.base(), "MHI2_ER_VWG11");
    }

    #[test]
    fn decodes_mib3() {
        let t = parse("MOI3_EU_VW_R9690L");
        assert_eq!(t.family(), Family::Mib3Standard);
        assert_eq!(t.supplier(), Supplier::Lg);
        assert_eq!(t.brand().map(BrandVariant::as_str), Some("VW"));
        let build = t.build().unwrap();
        assert_eq!((build.kind(), build.digits()), (BuildKind::R, "9690"));
        assert_eq!(build.suffix(), Some(BuildSuffix::L));
        assert_eq!(t.base(), "MOI3_EU_VW");
        assert_eq!(
            parse("MOI3_EU_VWMQB_P33000P").supplier(),
            Supplier::PrehJoynext
        );
        assert_eq!(parse("MHI3_ER_AU_P4398").family(), Family::Mib3High);
        assert_eq!(parse("MPR3_ER_AU_P3853").family(), Family::Mib3Premium);
        assert_eq!(parse("MEN3_EU_SK370_P3355L").family(), Family::Mib3Entry);
        assert_eq!(
            parse("MOI3_RW_VWMQB_P33000P").region(),
            Some(&Region::Other("RW".into()))
        );
    }

    #[test]
    fn mmi3g_and_mh2p_keep_parts_after_the_build() {
        let t = parse("HNav_EU_K0257_6_D1");
        assert_eq!(t.family(), Family::AudiMmi3gHigh);
        assert_eq!(t.region(), Some(&Region::Eu));
        assert_eq!(t.build().unwrap().to_string(), "K0257");
        assert_eq!(t.tail_parts(), ["6", "D1"]);
        assert_eq!(t.base(), "HNAV_EU");
        assert_eq!(t.to_string(), "HNAV_EU_K0257_6_D1");

        let t = parse("BBT_EU_P0029_D1");
        assert_eq!(t.family(), Family::AudiMmi3gBasic);
        assert_eq!(t.build().unwrap().number(), 29);
        assert_eq!(parse("BNav_EU_K0260_1_D1").family(), Family::AudiMmi3gBasic);

        let t = parse("HN+_US_AU3G_K0942_6");
        assert_eq!(t.family(), Family::AudiMmi3gPlus);
        assert_eq!(t.raw_parts(), ["AU3G"]);
        assert_eq!(t.tail_parts(), ["6"]);
        assert_eq!(parse("HN+R_US_AU_K1500_R").tail_parts(), ["R"]);

        let t = parse("MH2p_ER_AU_P2873_1");
        assert_eq!(t.family(), Family::Mib2HighPlus);
        assert_eq!(t.base(), "MH2p_ER_AU");
        assert_eq!(t.tail_parts(), ["1"]);
    }

    #[test]
    fn decodes_mst2_platform_and_supplier_suffix() {
        let t = parse("MST2_EU_VW_ZR_P0480T");
        assert_eq!(t.family(), Family::Mib2Standard);
        assert_eq!(t.supplier(), Supplier::TechnisatPreh);
        assert_eq!(t.platform(), Some(Platform::Zr));
        let build = t.build().unwrap();
        assert_eq!(build.digits(), "0480");
        assert_eq!(build.suffix(), Some(BuildSuffix::T));
        assert_eq!(parse("MST2_EU_VW_PQ_P0254T").platform(), Some(Platform::Pq));
        assert_eq!(parse("MST2_EU_VW_ZR_P0480D").supplier(), Supplier::Delphi);
    }

    #[test]
    fn other_examples_decode() {
        let t = parse("MHI2Q_US_AUG22_P5145");
        assert_eq!(t.family(), Family::Mib2High);
        assert_eq!(t.region(), Some(&Region::Us));
        let t = parse("MHS2_US_AU_P2037");
        assert_eq!(t.family(), Family::Mib2HighScale);
        assert_eq!(t.supplier(), Supplier::Delphi);
        let t = parse("MHIG_EU_VW_K1550");
        assert_eq!(t.family(), Family::Mib1High);
        assert_eq!(t.build().unwrap().kind(), BuildKind::K);
        assert_eq!(parse("MHI2_ER_VWG13_P5000").family(), Family::Mib25High);
    }

    #[test]
    fn unconfirmed_layout_keeps_middle_raw() {
        let t = parse("HN+R_EU_AU_K0900");
        assert_eq!(t.family(), Family::AudiMmi3gPlus);
        assert_eq!(t.region(), Some(&Region::Eu));
        assert_eq!(t.brand(), None);
        assert_eq!(t.raw_parts(), ["AU"]);
        assert_eq!(t.build().unwrap().number(), 900);

        let t = parse("MBA3_SOMETHING");
        assert_eq!(t.region(), None);
        assert_eq!(t.build(), None);
        assert_eq!(t.raw_parts(), ["SOMETHING"]);
        assert_eq!(t.to_string(), "MBA3_SOMETHING");
    }

    #[test]
    fn brand_variant_keeps_case_and_compares_case_insensitively() {
        let t = parse("MHI2_ER_AU57x_K3663");
        assert_eq!(t.brand().unwrap().as_str(), "AU57x");
        assert_eq!(parse("mhi2_er_au57X_k3663"), t);
        assert_eq!(
            parse("mhi2_er_au57x_k3663").to_string(),
            "MHI2_ER_AU57x_K3663"
        );
    }

    #[test]
    fn accepts_any_case_and_whitespace() {
        let t = parse("  mhi2q_er_aug22_p5092 \n");
        assert_eq!(t.prefix(), &Prefix::Mhi2q);
        assert_eq!(t.to_string(), "MHI2Q_ER_AUG22_P5092");
        assert_eq!(
            parse("mst2_eu_vw_zr_p0480t").to_string(),
            "MST2_EU_VW_ZR_P0480T"
        );
        assert_eq!(parse("MS2P_EU_X_P1").prefix(), &Prefix::Ms2p);
        assert_eq!(parse("MHI2_row_VWG11_P1").region(), Some(&Region::RoW));
    }

    #[test]
    fn unknown_region_is_kept() {
        let t = parse("MHI2_XB_VWG11_P3301");
        assert_eq!(t.region(), Some(&Region::Other("XB".into())));
    }

    #[test]
    fn unknown_prefix_needs_region_and_build() {
        let t = parse("ABC4_EU_VW_P1234");
        assert_eq!(t.family(), Family::Unknown);
        assert_eq!(
            Train::parse("hello_world").unwrap_err(),
            ParseError::UnknownPrefix("hello".into())
        );
    }

    #[test]
    fn errors_name_the_failing_part() {
        let cases: [(&str, ParseError); 12] = [
            ("", ParseError::Empty),
            ("   ", ParseError::Empty),
            ("MHI2", ParseError::Missing(TrainPart::Region)),
            ("MHI2_ER", ParseError::Missing(TrainPart::Brand)),
            ("MHI2_ER_VWG11", ParseError::Missing(TrainPart::Build)),
            ("MHI2_ER_VWG11_", ParseError::EmptyPart(4)),
            ("MHI2__VWG11_P1", ParseError::EmptyPart(2)),
            ("MHI2_E1_VWG11_P1", ParseError::InvalidRegion("E1".into())),
            ("MHI2_ER_VW-11_P1", ParseError::InvalidBrand("VW-11".into())),
            (
                "MHI2_ER_VWG11_X3301",
                ParseError::InvalidBuild("X3301".into()),
            ),
            (
                "MST2_EU_VW_XX_P0480T",
                ParseError::InvalidPlatform("XX".into()),
            ),
            ("MHI2_ER_VWG11_ZR_P1", ParseError::TooManyParts),
        ];
        for (input, expected) in cases {
            let err = Train::parse(input).unwrap_err();
            assert_eq!(err, expected, "{input}");
            assert!(!err.to_string().is_empty());
        }
        assert_eq!(
            Train::parse("!!!").unwrap_err().part(),
            TrainPart::Prefix,
            "garbage"
        );
        assert_eq!(
            Train::parse("MHI2_ER_VWG11_P").unwrap_err().part(),
            TrainPart::Build
        );
    }

    #[test]
    fn serde_uses_the_canonical_string() {
        let t = parse("MST2_EU_VW_ZR_P0480T");
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(json, "\"MST2_EU_VW_ZR_P0480T\"");
        assert_eq!(serde_json::from_str::<Train>(&json).unwrap(), t);
        assert!(serde_json::from_str::<Train>("\"nope\"").is_err());
    }

    fn known_prefix() -> impl Strategy<Value = String> {
        proptest::sample::select(Prefix::KNOWN.to_vec()).prop_map(|p| p.as_str().to_owned())
    }

    fn region() -> impl Strategy<Value = String> {
        prop_oneof![
            proptest::sample::select(Region::KNOWN.to_vec()).prop_map(|r| r.as_str().to_owned()),
            "[A-Z]{2,4}",
        ]
    }

    fn build() -> impl Strategy<Value = String> {
        "[EKPRSekprs][0-9]{1,6}[TDLPJ]?"
    }

    proptest! {
        #[test]
        fn display_round_trips(
            prefix in known_prefix(),
            region in region(),
            brand in "[A-Za-z0-9]{2,8}",
            platform in proptest::option::of("PQ|ZR|pq|zr"),
            build in build(),
        ) {
            let mut parts = vec![prefix.clone(), region, brand];
            if let Some(p) = platform.filter(|_| prefix == "MST2") {
                parts.push(p);
            }
            parts.push(build);
            let input = parts.join("_");
            let train = Train::parse(&input).unwrap();
            let shown = train.to_string();
            prop_assert_eq!(Train::parse(&shown).unwrap(), train.clone());
            prop_assert_eq!(Train::parse(&shown).unwrap().to_string(), shown.clone());
            // Raw parts of unconfirmed layouts keep their case, so compare case-folded text.
            let lower = Train::parse(&input.to_lowercase()).unwrap();
            prop_assert_eq!(lower.to_string().to_uppercase(), shown.to_uppercase());
        }

        #[test]
        fn arbitrary_input_never_panics_and_round_trips(input in "[A-Za-z0-9+_ ]{0,40}") {
            if let Ok(train) = Train::parse(&input) {
                let shown = train.to_string();
                prop_assert_eq!(Train::parse(&shown).unwrap(), train);
            }
        }
    }
}
