//! Catalog entities. Field names and shapes match `catalog/schema/*.schema.json`;
//! a test loads every schema example into these types and back.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

macro_rules! entity {
    ($item:item) => {
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[cfg_attr(feature = "specta", derive(specta::Type))]
        #[serde(deny_unknown_fields)]
        $item
    };
}

macro_rules! keyword {
    ($item:item) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[cfg_attr(feature = "specta", derive(specta::Type))]
        #[serde(rename_all = "snake_case")]
        $item
    };
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Calendar date written as `YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "specta", specta(transparent))]
pub struct CatalogDate(String);

// Named CatalogDate for TypeScript, where Date would shadow the global.
pub type Date = CatalogDate;

impl CatalogDate {
    pub fn parse(s: &str) -> Option<Self> {
        let bytes = s.as_bytes();
        let shaped = bytes.len() == 10
            && bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes
                .iter()
                .enumerate()
                .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit());
        if !shaped {
            return None;
        }
        let year: u32 = s[..4].parse().ok()?;
        let month: u32 = s[5..7].parse().ok()?;
        let day: u32 = s[8..].parse().ok()?;
        let leap =
            (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        (1..=days).contains(&day).then(|| Self(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CatalogDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for CatalogDate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for CatalogDate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s).ok_or_else(|| {
            serde::de::Error::custom(format!("`{s}` is not a valid YYYY-MM-DD date"))
        })
    }
}

entity! {
    /// User-facing text. Both languages are required.
    pub struct Text {
        pub en: String,
        pub uk: String,
    }
}

entity! {
    /// Where a fact comes from: a page URL, optionally tied to a catalog source.
    pub struct Citation {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub source: Option<String>,
        pub url: String,
    }
}

keyword! {
    pub enum SourceKind {
        Archive,
        Official,
        Toolbox,
        Community,
        Dataset,
    }
}

keyword! {
    pub enum SourceAccess {
        Auto,
        Browser,
        LinkOnly,
    }
}

keyword! {
    /// `unchecked` is for link-only sources whose availability nobody has tested.
    pub enum SourceStatus {
        Up,
        Limited,
        Down,
        Stale,
        Unchecked,
    }
}

entity! {
    pub struct Source {
        pub id: String,
        pub name: String,
        pub url: String,
        pub kind: SourceKind,
        pub access: SourceAccess,
        pub status: SourceStatus,
        pub checked: Date,
        pub robots_allowed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub notes: Option<String>,
    }
}

keyword! {
    pub enum Supplier {
        Panasonic,
        Harman,
        HarmanAisin,
        Lg,
        TechnisatPreh,
        Delphi,
        Aptiv,
        Alpine,
        PrehJoynext,
        Unknown,
    }
}

keyword! {
    pub enum Filesystem {
        Fat32,
        Exfat,
        Ntfs,
    }
}

entity! {
    pub struct MediaRules {
        pub filesystem: Filesystem,
        /// Bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        // Byte counts stay far below 2^53, so a TypeScript number is exact.
        #[cfg_attr(feature = "specta", specta(type = Option<f64>))]
        pub min_size: Option<u64>,
    }
}

entity! {
    pub struct Family {
        pub id: String,
        pub name: Text,
        pub prefixes: Vec<String>,
        pub suppliers: Vec<Supplier>,
        #[serde(default)]
        pub supported: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub media: Option<MediaRules>,
        pub sources: Vec<Citation>,
        pub checked: Date,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub todo: Option<String>,
    }
}

entity! {
    pub struct TrainInfo {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub supplier: Option<Supplier>,
        /// Train pattern such as `MST2_EU_VW_ZR` or `MHI2_ER_*`.
        pub pattern: String,
        pub family: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub region: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub brand: Option<String>,
        /// Builds known for this train, each listed in `builds`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub builds: Vec<String>,
        pub sources: Vec<Citation>,
        pub checked: Date,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub todo: Option<String>,
    }
}

keyword! {
    pub enum TransitionStatus { Documented, Reported, Blocked, Service }
}

entity! {
    pub struct Transition {
        pub to: String,
        pub status: TransitionStatus,
        pub sources: Vec<Citation>,
        pub checked: Date,
        pub reason: String,
    }
}

entity! {
    #[derive(Default)]
    pub struct FirmwareInfo {
        /// SHA-256 of the observed root metainfo2.txt, separate from the archive hash.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub metainfo_sha256: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub variants: Vec<String>,
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        pub variant_manifests: std::collections::BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub notice: Option<Text>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub series: Option<String>,
        /// Rounded mirror listing, never used as an exact length.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub archive_size: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub archive_name:Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub sha256: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        pub conflict: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        pub latest: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub transitions: Vec<Transition>,
    }
}

entity! {
    pub struct Build {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub firmware: Option<FirmwareInfo>,
        /// Train without the build, such as `MST2_EU_VW_ZR`. May be a pattern.
        pub train: String,
        pub kind: BuildKind,
        /// Digits as written, with the MIB2 Standard supplier letter if any (`0480T`).
        pub number: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub mu_version: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub software_part_number: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub released: Option<Date>,
        pub sources: Vec<Citation>,
        pub checked: Date,
        #[serde(default, skip_serializing_if = "is_false")]
        pub verified: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub todo: Option<String>,
    }
}

/// Build letter, written in upper case like in trains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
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
}

impl Build {
    /// The build as written in a train: `P0480T`.
    pub fn code(&self) -> String {
        format!("{}{}", self.kind.as_char(), self.number)
    }
}

keyword! {
    pub enum PackageKind {
        Firmware,
        Toolbox,
        Maps,
        Poi,
        Logos,
    StationDatabase,
        Gracenote,
        Activation,
    }
}

entity! {
    pub struct PackageFile {
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "specta", specta(type = Option<f64>))]
        pub size: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub sha256: Option<String>,
        /// Folder inside the archive whose contents go to the drive root;
        /// `*` is the only top-level folder.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub unpack_root: Option<String>,
        /// Glob for the name a browser saves the file under when it changes
        /// with every download (`MMI3G-Toolkit-*.zip`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub download_name: Option<String>,
    }
}

entity! {
    /// One download location. Order in the list is the order to try.
    pub struct PackageSource {
        pub source: String,
        pub url: String,
    }
}

entity! {
    pub struct MuRange {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub min: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub max: Option<String>,
    }
}

entity! {
    pub struct Compatibility {
        pub trains: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub mu: Vec<MuRange>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub hardware: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hardware_versions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_hardware: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_trains: Vec<String>,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Requirement {
    Package(String),
    MinBuild(String),
}

keyword! {
    pub enum MediumRole {
        Toolbox,
        Firmware,
        Maps,
        Extras,
    }
}

keyword! {
    pub enum MediumMode {
        Format,
        Clean,
    }
}

entity! {
    pub struct Medium {
        pub role: MediumRole,
        pub filesystem: Filesystem,
        /// Bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "specta", specta(type = Option<f64>))]
        pub min_size: Option<u64>,
        /// Bytes. The unit does not read larger drives (SDHC only, for example).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "specta", specta(type = Option<f64>))]
        pub max_size: Option<u64>,
        /// Bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cluster_size: Option<u32>,
        pub mode: MediumMode,
        /// Root entries a clean-mode job may delete from the card. The
        /// catalog owns this list so an archive cannot widen it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub replace: Vec<String>,
    }
}

entity! {
    pub struct ContentMark {
        /// `/` separated, relative to the drive root.
        pub path: String,
        pub contains: String,
    }
}

/// Year and month written as `YYYY-MM`, or the year alone when no source
/// gives the month.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[cfg_attr(feature = "specta", specta(transparent))]
pub struct Month(String);

impl Month {
    pub fn parse(s: &str) -> Option<Self> {
        // Padded to a full date, which has the only check needed.
        let rest = if s.len() == 4 { "-01-01" } else { "-01" };
        CatalogDate::parse(&format!("{s}{rest}")).map(|_| Self(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Serialize for Month {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Month {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s).ok_or_else(|| {
            serde::de::Error::custom(format!("`{s}` is not written as YYYY-MM or YYYY"))
        })
    }
}

entity! {
    /// How old a data package is, so the user can judge it before the download.
    pub struct ReleaseInfo {
        pub published: Month,
        /// The edition as the publisher prints it, such as `2026/2027`. Often
        /// a marketing year ahead of the data.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub label: Option<String>,
        /// When the map files inside the archive were made. The roads in them
        /// cannot be newer than this.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub data: Option<Month>,
        /// Nothing newer was found for these units on the package's `checked` date.
        #[serde(default, skip_serializing_if = "is_false")]
        pub newest: bool,
    }
}

entity! {
    /// One map release of a product line, to date the version a unit shows.
    pub struct MapRelease {
        pub trains: Vec<String>,
        /// As the unit or the archive prints it, such as `2710` or `P470`.
        pub version: String,
        pub published: Month,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub label: Option<String>,
        pub sources: Vec<Citation>,
        pub checked: Date,
    }
}

entity! {
    /// A word the app uses that a car owner may not know.
    pub struct Term {
        pub id: String,
        pub term: Text,
        pub text: Text,
        /// A procedure that shows it in practice.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub guide: Option<String>,
    }
}

keyword! {
    /// What is known about a skin archive.
    pub enum SkinState {
        /// Image files for a named firmware release, with a known way to load them.
        Ready,
        /// The page does not say which release it is for or how it is loaded.
        Unclear,
        /// Files copied out of a unit, not a skin that can be loaded.
        Dump,
        /// Comes with patches to the unit's protection, so the app only names it.
        Patched,
    }
}

entity! {
    /// A replacement look for the unit's menus. Listed for information: the app
    /// never puts one on a drive.
    pub struct Skin {
        pub id: String,
        pub name: Text,
        /// What changes on the screen.
        pub summary: Text,
        pub state: SkinState,
        /// Matched against the whole train string the unit shows.
        pub trains: Vec<String>,
        /// Firmware releases the archive was made from, such as `P0478T`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub builds: Vec<String>,
        /// The page that offers the archive.
        pub page: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub file: Option<String>,
        /// As the page prints it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub size: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub sha256: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub note: Option<Text>,
        pub sources: Vec<Citation>,
        pub checked: Date,
    }
}

entity! {
    pub struct Package {
        pub id: String,
        pub kind: PackageKind,
        pub name: Text,
        pub version: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub release: Option<ReleaseInfo>,
        pub files: Vec<PackageFile>,
        pub sources: Vec<PackageSource>,
        pub compatible: Compatibility,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub requires: Vec<Requirement>,
        pub medium: Medium,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub procedure: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        pub expert_only: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub warnings: Vec<String>,
        /// Paths that must exist on the drive after unpacking. Checks
        /// bundles from web builders, which have no fixed checksum.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub expect: Vec<String>,
        /// Text that must appear in a file of the unpacked package. For
        /// downloads without a fixed checksum this is what tells one release
        /// from another; the presence of a file does not.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub identity: Vec<ContentMark>,
        /// A VAG Flash logo pack, validated for provenance and image size.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub logo_pack: Option<LogoPackSize>,
        #[serde(default, skip_serializing_if = "is_false")]
        pub verified: bool,
        /// Pages that state the version, sizes and checksums.
        pub citations: Vec<Citation>,
        pub checked: Date,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub todo: Option<String>,
    }
}

keyword! {
    /// 160x120 images for MIB2, 320x240 for MH2p.
    pub enum LogoPackSize {
        Mib2,
        Mh2p,
    }
}

entity! {
    pub struct PinnedVersion {
        pub trains: Vec<String>,
        pub version: String,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ToolboxAsset {
    /// Glob for the release asset name, such as `*.zip`.
    ReleaseAsset(String),
    SourceArchive,
}

keyword! {
    pub enum MediaType {
        Sd,
        Usb,
    }
}

entity! {
    pub struct InstallMedium {
        pub media: Vec<MediaType>,
        pub filesystem: Filesystem,
        /// Bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "specta", specta(type = Option<f64>))]
        pub min_size: Option<u64>,
        /// Bytes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "specta", specta(type = Option<f64>))]
        pub max_size: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub note: Option<Text>,
    }
}

entity! {
    pub struct Toolbox {
        pub id: String,
        pub name: String,
        pub repo: String,
        /// SPDX expression, or a short description when the license is not SPDX.
        pub license: String,
        pub families: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub pinned: Vec<PinnedVersion>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub asset: Option<ToolboxAsset>,
        /// Missing for research projects that are not installed from a card.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub install_medium: Option<InstallMedium>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub backup_markers: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub docs: Vec<String>,
        pub sources: Vec<Citation>,
        pub checked: Date,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub todo: Option<String>,
    }
}

keyword! {
    pub enum Brand {
        Volkswagen,
        Skoda,
        Seat,
        Cupra,
        Audi,
    }
}

entity! {
    /// Empty lists mean "any".
    #[derive(Default)]
    pub struct AppliesTo {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub families: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub trains: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub brands: Vec<Brand>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub package_kinds: Vec<PackageKind>,
    }
}

keyword! {
    pub enum StepType {
        Prepare,
        CarAction,
        MenuPath,
        Wait,
        Check,
        Warning,
        Decision,
    }
}

entity! {
    /// Empty lists mean "any"; all given conditions must hold.
    #[derive(Default)]
    pub struct StepCondition {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub packages: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub families: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub trains: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub expert: Option<bool>,
    }
}

entity! {
    pub struct Step {
        pub id: String,
        #[serde(rename = "type")]
        pub kind: StepType,
        pub text: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub detail: Option<Text>,
        /// Menu item names exactly as the unit shows them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub menu: Vec<String>,
        /// Minutes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub duration: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub image: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub when: Option<StepCondition>,
        pub sources: Vec<String>,
    }
}

/// A closing part of a procedure: its own steps, or the steps of a shared
/// procedure such as general recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Section {
    Procedure(String),
    Steps(Vec<Step>),
}

entity! {
    pub struct Procedure {
        pub id: String,
        pub title: Text,
        #[serde(default)]
        pub applies_to: AppliesTo,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub goal: Option<ProcedureGoal>,
        #[serde(default, skip_serializing_if = "is_false")]
        pub expert_only: bool,
        /// Procedures whose main steps come first.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub before: Vec<String>,
        pub steps: Vec<Step>,
        /// Required for procedures that install a package.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub if_it_fails: Option<Section>,
        /// Required for procedures that install a package.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub after_update: Option<Section>,
        /// Roles whose files may share a drive with the package this
        /// procedure installs.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub shares_drive_with: Vec<MediumRole>,
        pub sources: Vec<Citation>,
        pub checked: Date,
        #[serde(default, skip_serializing_if = "is_false")]
        pub verified: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub todo: Option<String>,
    }
}

keyword! {
    /// Goals that are procedures rather than packages.
    pub enum ProcedureGoal {
        RegionConversion,
    }
}

entity! {
    pub struct NotePoint {
        pub text: Text,
        pub source: String,
    }
}

entity! {
    pub struct Note {
        pub id: String,
        #[serde(default)]
        pub applies_to: AppliesTo,
        pub points: Vec<NotePoint>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub reviewed_by: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub reviewed_on: Option<Date>,
        pub checked: Date,
    }
}

keyword! {
    pub enum Severity {
        Info,
        Warning,
        Danger,
    }
}

entity! {
    pub struct KnownIssue {
        pub id: String,
        #[serde(default)]
        pub applies_to: AppliesTo,
        pub symptom: Text,
        pub cause: Text,
        pub fix: Text,
        pub severity: Severity,
        /// Error codes or messages as the unit shows them, for exact lookup.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub codes: Vec<String>,
        pub sources: Vec<Citation>,
        pub checked: Date,
        #[serde(default, skip_serializing_if = "is_false")]
        pub verified: bool,
    }
}

/// Entity kinds, one JSON Schema file each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Entity {
    Source,
    Family,
    Train,
    Build,
    Package,
    Toolbox,
    Procedure,
    Note,
    KnownIssue,
    MapRelease,
    Term,
    Skin,
}

impl Entity {
    pub const ALL: [Entity; 12] = [
        Self::Source,
        Self::Family,
        Self::Train,
        Self::Build,
        Self::Package,
        Self::Toolbox,
        Self::Procedure,
        Self::Note,
        Self::KnownIssue,
        Self::MapRelease,
        Self::Term,
        Self::Skin,
    ];

    pub fn file_name(self) -> &'static str {
        match self {
            Self::Source => "source.schema.json",
            Self::Family => "family.schema.json",
            Self::Train => "train.schema.json",
            Self::Build => "build.schema.json",
            Self::Package => "package.schema.json",
            Self::Toolbox => "toolbox.schema.json",
            Self::Procedure => "procedure.schema.json",
            Self::Note => "note.schema.json",
            Self::KnownIssue => "known_issue.schema.json",
            Self::MapRelease => "map_release.schema.json",
            Self::Term => "term.schema.json",
            Self::Skin => "skin.schema.json",
        }
    }
}
