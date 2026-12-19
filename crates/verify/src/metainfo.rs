//! Read-only access to the `metainfo2.txt` of MIB2 firmware packages.
//!
//! The format model follows the public description in
//! <https://github.com/harman-f/MHI2-MHI2Q-MH2P-Firmware-Toolkit/blob/main/docs/REPACK_AND_METAINFO.md>:
//! INI-like sections whose last path part names the payload role (`File`,
//! `Application`, `Bootloader`, `Dir`), quoted values, numbered `CheckSumN`
//! keys holding SHA-1 per `CheckSumSize` block (524288 when absent, 0 for a
//! single whole-file hash), and `Dir` payloads described by a `hashes.txt`
//! inside the directory. There is deliberately no way to write one back.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha1::{Digest, Sha1};
use vagflash_core::{Train, pattern};

pub const FILE_NAME: &str = "metainfo2.txt";
pub const HASHES_FILE: &str = "hashes.txt";
pub const DEFAULT_CHECKSUM_SIZE: u64 = 524_288;

#[derive(Debug, thiserror::Error)]
pub enum MetainfoError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

impl MetainfoError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "metainfo_io",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub value: String,
    /// 1-based.
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub line: usize,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    File,
    Application,
    Bootloader,
    Dir,
}

impl Section {
    /// First value of `key`, ignoring case. Keys may repeat.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.get_all(key).next()
    }

    pub fn get_all<'a>(&'a self, key: &str) -> impl Iterator<Item = &'a str> + use<'a> {
        let key = key.to_owned();
        self.entries
            .iter()
            .filter(move |e| e.key.eq_ignore_ascii_case(&key))
            .map(|e| e.value.as_str())
    }

    fn parts(&self) -> Vec<&str> {
        self.name
            .split(['\\', '/'])
            .filter(|p| !p.is_empty())
            .collect()
    }

    pub fn role(&self) -> Option<Role> {
        let last = *self.parts().last()?;
        [
            ("file", Role::File),
            ("application", Role::Application),
            ("bootloader", Role::Bootloader),
            ("dir", Role::Dir),
        ]
        .into_iter()
        .find(|(name, _)| last.eq_ignore_ascii_case(name))
        .map(|(_, role)| role)
    }

    /// The section path without its role, which payload paths are relative to.
    fn base(&self) -> Vec<&str> {
        let mut parts = self.parts();
        if self.role().is_some() {
            parts.pop();
        }
        parts
    }

    /// `CheckSum`, `CheckSum1`, `CheckSum2`, ... in block order.
    fn checksums(&self) -> Vec<String> {
        numbered(&self.entries, "checksum")
    }
}

/// Values of `prefix`, `prefix1`, `prefix2`, ... sorted by number; the bare
/// key counts as 0. A repeated number keeps its first value.
fn numbered(entries: &[Entry], prefix: &str) -> Vec<String> {
    let prefix = prefix.to_ascii_lowercase();
    let mut found: Vec<(u32, &str)> = Vec::new();
    for e in entries {
        let key = e.key.to_ascii_lowercase();
        let Some(rest) = key.strip_prefix(&prefix) else {
            continue;
        };
        let n = if rest.is_empty() {
            0
        } else if rest.bytes().all(|b| b.is_ascii_digit()) {
            match rest.parse() {
                Ok(n) => n,
                Err(_) => continue,
            }
        } else {
            continue;
        };
        if !found.iter().any(|(m, _)| *m == n) {
            found.push((n, &e.value));
        }
    }
    found.sort_by_key(|(n, _)| *n);
    found.into_iter().map(|(_, v)| v.to_owned()).collect()
}

/// A line that is neither blank, a comment, a section header nor `key = value`.
/// Reported so a reviewer can look at it; nothing here ever runs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OddLine {
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metainfo {
    sections: Vec<Section>,
    odd_lines: Vec<OddLine>,
}

fn parse_entry(line: &str) -> Option<(String, String)> {
    let (key, rest) = line.split_once('=')?;
    let key = key.trim();
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return None;
    }
    let rest = rest.trim();
    let value = match rest.strip_prefix('"') {
        Some(quoted) => {
            let (value, tail) = quoted.split_once('"')?;
            let tail = tail.trim();
            if !(tail.is_empty() || tail.starts_with(['#', ';'])) {
                return None;
            }
            value
        }
        None => rest,
    };
    Some((key.to_owned(), value.to_owned()))
}

impl Metainfo {
    pub fn parse(text: &str) -> Self {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut info = Self::default();
        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim();
            let number = i + 1;
            if line.is_empty() || line.starts_with(['#', ';']) {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                info.sections.push(Section {
                    name: name.trim().to_owned(),
                    line: number,
                    entries: Vec::new(),
                });
                continue;
            }
            match (parse_entry(line), info.sections.last_mut()) {
                (Some((key, value)), Some(section)) => section.entries.push(Entry {
                    key,
                    value,
                    line: number,
                }),
                _ => info.odd_lines.push(OddLine {
                    line: number,
                    text: raw.to_owned(),
                }),
            }
        }
        info
    }

    pub fn read(path: &Path) -> Result<Self, MetainfoError> {
        let bytes = std::fs::read(path).map_err(|source| MetainfoError::Io {
            path: path.to_owned(),
            source,
        })?;
        Ok(Self::parse(&String::from_utf8_lossy(&bytes)))
    }

    /// The checksum excludes its whole line, including its original line ending.
    /// Harman (seen on K2161) also excludes a final `[Signature]` section of
    /// numbered hex parts. This verifies the manifest checksum only. It does not
    /// authenticate the signature.
    pub fn valid_metafile_checksum(&self, bytes: &[u8]) -> bool {
        let mut fields = self
            .sections
            .iter()
            .flat_map(|s| &s.entries)
            .filter(|e| e.key.eq_ignore_ascii_case("MetafileChecksum"));
        let Some(field) = fields.next() else {
            return true;
        };
        if fields.next().is_some() {
            return false;
        }
        let mut hash = Sha1::new();
        let mut lines = bytes.split_inclusive(|b| *b == b'\n').enumerate();
        while let Some((i, line)) = lines.next() {
            if i + 1 == field.line {
                continue;
            }
            if line.trim_ascii() == b"[Signature]" {
                if i < field.line || !signature_trailer(lines.by_ref().map(|(_, l)| l)) {
                    return false;
                }
                break;
            }
            hash.update(line);
        }
        field
            .value
            .eq_ignore_ascii_case(&crate::hex(&hash.finalize()))
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn odd_lines(&self) -> &[OddLine] {
        &self.odd_lines
    }

    /// Package-wide fields live in `[common]`; other non-payload sections are
    /// searched after it so a field placed elsewhere is still found.
    fn header_sections(&self) -> impl Iterator<Item = &Section> {
        let common = self
            .sections
            .iter()
            .filter(|s| s.name.eq_ignore_ascii_case("common"));
        let rest = self
            .sections
            .iter()
            .filter(|s| !s.name.eq_ignore_ascii_case("common") && s.role().is_none());
        common.chain(rest)
    }

    fn field(&self, key: &str) -> Option<&str> {
        self.header_sections()
            .find_map(|s| s.get(key))
            .filter(|v| !v.is_empty())
    }

    fn numbered_field(&self, prefix: &str) -> Vec<String> {
        self.header_sections()
            .map(|s| numbered(&s.entries, prefix))
            .find(|v| !v.is_empty())
            .unwrap_or_default()
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect()
    }

    pub fn release(&self) -> Option<&str> {
        self.field("release")
    }

    /// `skipFileCopyCrc = "true"` tells the unit not to check payload hashes.
    /// M.I.B. V3.6.0 sets it and ships a `Launcher/final/hashes.txt` that no
    /// longer matches its own section, so a mismatch there is not damage.
    pub fn skips_file_check(&self) -> bool {
        self.field("skipFileCopyCrc")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
    }

    pub fn mu_version(&self) -> Option<&str> {
        self.field("MUVersion")
    }

    pub fn vendor(&self) -> Option<&str> {
        self.field("vendor")
    }

    /// `variant`, `variant2`, ...
    pub fn variants(&self) -> Vec<String> {
        self.numbered_field("variant")
    }

    /// `region`, `region2`, ...
    pub fn regions(&self) -> Vec<String> {
        self.numbered_field("region")
    }

    /// Every pattern from `SupportedTrains` (and numbered repeats), split on
    /// commas, semicolons and whitespace.
    pub fn supported_trains(&self) -> Vec<String> {
        self.numbered_field("SupportedTrains")
            .iter()
            .flat_map(|v| v.split([',', ';', ' ', '\t']))
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect()
    }

    pub fn payloads(&self) -> Vec<Payload> {
        self.sections
            .iter()
            .filter_map(|section| {
                let role = section.role()?;
                let target = section.get("Source").or_else(|| section.get("FileName"));
                let checksums = section.checksums();
                let file_size = section.get("FileSize");
                // Role-named sections without any payload data describe nothing to check.
                if role != Role::Dir
                    && target.is_none()
                    && checksums.is_empty()
                    && file_size.is_none()
                {
                    return None;
                }
                let path = match role {
                    Role::Dir => resolve(&section.base(), "."),
                    _ => match target {
                        Some(t) => resolve(&section.base(), t),
                        None => Err(PayloadError::NoFileName),
                    },
                };
                Some(Payload {
                    section: section.name.clone(),
                    role,
                    path,
                    file_size: file_size.map(|v| parse_u64(v, "FileSize")).transpose(),
                    checksum_size: checksum_size(section.get("CheckSumSize")),
                    checksums,
                })
            })
            .collect()
    }

    /// Whether the package states it installs on `unit`. The train is checked
    /// against `SupportedTrains`; variant and region only when the caller
    /// knows the unit's values.
    pub fn accepts(&self, unit: &Unit<'_>) -> Compatibility {
        let train_text = unit.train.to_string();
        let base = unit.train.base();
        let patterns = self.supported_trains();
        // A pattern may name the train with or without its build.
        let train = if patterns.is_empty() {
            Check::NotListed
        } else if patterns
            .iter()
            .any(|p| pattern::matches(p, &train_text) || pattern::matches(p, &base))
        {
            Check::Match
        } else {
            Check::Mismatch
        };
        let field = |listed: Vec<String>, value: Option<&str>| match (listed.is_empty(), value) {
            (true, _) => Check::NotListed,
            (false, None) => Check::UnitUnknown,
            (false, Some(v)) if listed.iter().any(|p| pattern::matches(p, v.trim())) => {
                Check::Match
            }
            (false, Some(_)) => Check::Mismatch,
        };
        let variant = field(self.variants(), unit.variant);
        let region = field(self.regions(), unit.region);
        let verdict = if [train, variant, region].contains(&Check::Mismatch) {
            Verdict::Rejected
        } else if train == Check::Match {
            Verdict::Accepted
        } else {
            Verdict::Unknown
        };
        Compatibility {
            verdict,
            train,
            variant,
            region,
        }
    }

    /// Compares a file or folder name with `release`, because archive names
    /// are sometimes wrong (see docs/SOURCES.md, M.I.B. issue #1027).
    pub fn check_name(&self, name: &str) -> NameCheck {
        let Some(release) = self.release() else {
            return NameCheck::NoRelease;
        };
        if name
            .to_ascii_lowercase()
            .contains(&release.to_ascii_lowercase())
        {
            return NameCheck::Matches;
        }
        match train_in(name) {
            Some(named) => NameCheck::Differs { named },
            None => NameCheck::NotNamed,
        }
    }

    /// Checks every payload under `root`, the folder holding `metainfo2.txt`.
    pub fn verify(&self, root: &Path) -> VerifyReport {
        self.verify_with(root, &mut |_| {})
    }

    /// As [`Metainfo::verify`], calling `progress` with the bytes hashed so far.
    pub fn verify_with(&self, root: &Path, progress: &mut dyn FnMut(u64)) -> VerifyReport {
        let never = AtomicBool::new(false);
        self.run(root, progress, &never)
    }

    /// As [`Metainfo::verify_with`]; `None` once `cancel` is set.
    pub fn verify_cancellable(
        &self,
        root: &Path,
        progress: &mut dyn FnMut(u64),
        cancel: &AtomicBool,
    ) -> Option<VerifyReport> {
        let report = self.run(root, progress, cancel);
        (!cancel.load(Ordering::Relaxed)).then_some(report)
    }

    fn run(&self, root: &Path, progress: &mut dyn FnMut(u64), cancel: &AtomicBool) -> VerifyReport {
        let mut verifier = Verifier {
            root,
            canonical_root: root.canonicalize().ok(),
            hashed: 0,
            progress,
            cancel,
            files: Vec::new(),
        };
        for payload in self.payloads() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            verifier.payload(&payload);
        }
        VerifyReport {
            files: verifier.files,
        }
    }

    /// Sum of the stated payload sizes, for progress totals.
    pub fn total_size(&self) -> u64 {
        self.payloads()
            .iter()
            .filter_map(|p| p.file_size.as_ref().ok().copied().flatten())
            .sum()
    }
}

/// The longest run of `_`-joined words in `name` that parses as a full train.
fn train_in(name: &str) -> Option<String> {
    let mut best: Option<String> = None;
    for word in name.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '+')) {
        let parts: Vec<&str> = word.split('_').collect();
        for start in 0..parts.len() {
            for end in (start + 1..=parts.len()).rev() {
                let candidate = parts[start..end].join("_");
                if best.as_ref().is_some_and(|b| b.len() >= candidate.len()) {
                    break;
                }
                if Train::parse(&candidate).is_ok_and(|t| t.build().is_some()) {
                    best = Some(candidate);
                    break;
                }
            }
        }
    }
    best
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameCheck {
    Matches,
    /// The name carries another train than `release`.
    Differs {
        named: String,
    },
    /// The name carries no train.
    NotNamed,
    NoRelease,
}

#[derive(Debug, Clone, Copy)]
pub struct Unit<'a> {
    pub train: &'a Train,
    pub variant: Option<&'a str>,
    pub region: Option<&'a str>,
}

/// `signature1` to `signatureN` in order, each a quoted or bare hex value,
/// then nothing but blank lines. K2161 has eight 32-digit parts; other
/// Harman builds were not available to check, so the count is not fixed.
fn signature_trailer<'a>(lines: impl Iterator<Item = &'a [u8]>) -> bool {
    let mut parts = 0;
    let mut ended = false;
    for raw in lines {
        let Ok(line) = std::str::from_utf8(raw) else {
            return false;
        };
        let line = line.trim();
        if line.is_empty() {
            ended = true;
            continue;
        }
        if ended {
            return false;
        }
        let Some((key, value)) = line.split_once('=') else {
            return false;
        };
        if !key
            .trim()
            .eq_ignore_ascii_case(&format!("signature{}", parts + 1))
        {
            return false;
        }
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or(value);
        if value.len() < 16 || value.len() % 2 != 0 || !value.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return false;
        }
        parts += 1;
    }
    parts > 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Accepted,
    Rejected,
    /// The package lists no trains, so it cannot say.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Match,
    Mismatch,
    /// The package does not list this field.
    NotListed,
    /// The package lists values but the unit's value is not known.
    UnitUnknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Compatibility {
    pub verdict: Verdict,
    pub train: Check,
    pub variant: Check,
    pub region: Check,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PayloadError {
    #[error("no Source or FileName")]
    NoFileName,
    #[error("path {0} is absolute")]
    Absolute(String),
    #[error("path {0} leaves the package")]
    Escapes(String),
    #[error("{key} {value:?} is not a number")]
    NotANumber { key: &'static str, value: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    pub section: String,
    pub role: Role,
    /// Relative to the package root.
    pub path: Result<PathBuf, PayloadError>,
    pub file_size: Result<Option<u64>, PayloadError>,
    pub checksum_size: Result<u64, PayloadError>,
    pub checksums: Vec<String>,
}

fn parse_u64(value: &str, key: &'static str) -> Result<u64, PayloadError> {
    value.trim().parse().map_err(|_| PayloadError::NotANumber {
        key,
        value: value.to_owned(),
    })
}

fn checksum_size(value: Option<&str>) -> Result<u64, PayloadError> {
    match value.map(str::trim) {
        None | Some("") => Ok(DEFAULT_CHECKSUM_SIZE),
        Some(v) => parse_u64(v, "CheckSumSize"),
    }
}

/// Joins `target` onto `base` with `\` or `/` separators and refuses
/// anything that ends up outside the package.
fn resolve(base: &[&str], target: &str) -> Result<PathBuf, PayloadError> {
    let target_norm = target.replace('\\', "/");
    if target_norm.starts_with('/') || Path::new(target).has_root() || target_norm.contains(':') {
        return Err(PayloadError::Absolute(target.to_owned()));
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in base
        .iter()
        .copied()
        .chain(target_norm.split('/'))
        .filter(|p| !p.is_empty() && *p != ".")
    {
        if part == ".." {
            if parts.pop().is_none() {
                return Err(PayloadError::Escapes(target.to_owned()));
            }
        } else if part.contains(':') {
            return Err(PayloadError::Absolute(target.to_owned()));
        } else {
            parts.push(part);
        }
    }
    Ok(parts.iter().collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileStatus {
    Ok,
    SizeMismatch {
        expected: u64,
        actual: u64,
    },
    /// `block` is 0-based; also used when the number of blocks differs.
    ChecksumMismatch {
        block: usize,
    },
    Missing,
    /// The entry itself cannot be checked: bad path or number.
    Invalid(PayloadError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCheck {
    /// Relative to the package root, `/`-separated.
    pub path: String,
    pub section: String,
    pub status: FileStatus,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VerifyReport {
    pub files: Vec<FileCheck>,
}

impl VerifyReport {
    pub fn is_ok(&self) -> bool {
        !self.files.is_empty() && self.files.iter().all(|f| f.status == FileStatus::Ok)
    }

    pub fn failures(&self) -> impl Iterator<Item = &FileCheck> {
        self.files.iter().filter(|f| f.status != FileStatus::Ok)
    }
}

fn display(path: &Path) -> String {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

struct Verifier<'a> {
    root: &'a Path,
    canonical_root: Option<PathBuf>,
    hashed: u64,
    progress: &'a mut dyn FnMut(u64),
    cancel: &'a AtomicBool,
    files: Vec<FileCheck>,
}

enum Opened {
    File(File, u64),
    Missing,
    Escapes,
}

impl Verifier<'_> {
    fn push(&mut self, path: String, section: &str, status: FileStatus) {
        self.files.push(FileCheck {
            path,
            section: section.to_owned(),
            status,
        });
    }

    fn open(&self, rel: &Path) -> Opened {
        let full = self.root.join(rel);
        // A symlink inside the package could point anywhere on the computer.
        match full.canonicalize() {
            Ok(real)
                if self
                    .canonical_root
                    .as_ref()
                    .is_some_and(|r| real.starts_with(r)) => {}
            Ok(_) => return Opened::Escapes,
            Err(_) => return Opened::Missing,
        }
        match File::open(&full).and_then(|f| f.metadata().map(|m| (f, m))) {
            Ok((f, m)) if m.is_file() => Opened::File(f, m.len()),
            _ => Opened::Missing,
        }
    }

    fn payload(&mut self, p: &Payload) {
        let path = match &p.path {
            Ok(path) => path.clone(),
            Err(e) => {
                self.push(String::new(), &p.section, FileStatus::Invalid(e.clone()));
                return;
            }
        };
        let (file_size, block) = match (&p.file_size, &p.checksum_size) {
            (Ok(size), Ok(block)) => (*size, *block),
            (Err(e), _) | (_, Err(e)) => {
                self.push(display(&path), &p.section, FileStatus::Invalid(e.clone()));
                return;
            }
        };
        if p.role == Role::Dir {
            self.dir(&path, &p.section, block, &p.checksums);
        } else {
            let status = self.check_file(&path, file_size, block, &p.checksums);
            self.push(display(&path), &p.section, status);
        }
    }

    fn check_file(
        &mut self,
        rel: &Path,
        expected_size: Option<u64>,
        block: u64,
        expected: &[String],
    ) -> FileStatus {
        let (file, len) = match self.open(rel) {
            Opened::File(f, len) => (f, len),
            Opened::Missing => return FileStatus::Missing,
            Opened::Escapes => {
                return FileStatus::Invalid(PayloadError::Escapes(display(rel)));
            }
        };
        if let Some(size) = expected_size
            && size != len
        {
            return FileStatus::SizeMismatch {
                expected: size,
                actual: len,
            };
        }
        match self.block_hashes(file, block) {
            Ok(actual) => compare(&actual, expected),
            Err(_) => FileStatus::Missing,
        }
    }

    fn dir(&mut self, rel: &Path, section: &str, block: u64, expected: &[String]) {
        let hashes_rel = rel.join(HASHES_FILE);
        let hashes_display = display(&hashes_rel);
        let bytes = match self.open(&hashes_rel) {
            Opened::File(mut f, _) => {
                let mut bytes = Vec::new();
                match f.read_to_end(&mut bytes) {
                    Ok(_) => bytes,
                    Err(_) => {
                        self.push(hashes_display, section, FileStatus::Missing);
                        return;
                    }
                }
            }
            Opened::Missing => {
                self.push(hashes_display, section, FileStatus::Missing);
                return;
            }
            Opened::Escapes => {
                self.push(
                    hashes_display.clone(),
                    section,
                    FileStatus::Invalid(PayloadError::Escapes(hashes_display)),
                );
                return;
            }
        };
        let status = match self.block_hashes(bytes.as_slice(), block) {
            Ok(actual) => compare(&actual, expected),
            Err(_) => FileStatus::Missing,
        };
        let listed_ok = status == FileStatus::Ok;
        self.push(hashes_display, section, status);
        // A hashes.txt that does not match its section cannot be trusted to
        // describe the files, so they are not checked against it.
        if !listed_ok {
            return;
        }
        for entry in parse_hashes(&String::from_utf8_lossy(&bytes)) {
            let file_rel = match resolve(&[], &entry.name) {
                Ok(p) => rel.join(p),
                Err(e) => {
                    self.push(
                        format!("{}/{}", display(rel), entry.name),
                        section,
                        FileStatus::Invalid(e),
                    );
                    continue;
                }
            };
            let status = match (entry.size, entry.block) {
                (Ok(size), Ok(block)) => self.check_file(&file_rel, size, block, &entry.checksums),
                (Err(e), _) | (_, Err(e)) => FileStatus::Invalid(e),
            };
            self.push(display(&file_rel), section, status);
        }
    }

    fn block_hashes(&mut self, mut reader: impl Read, block: u64) -> io::Result<Vec<String>> {
        let mut digests = Vec::new();
        let mut buf = vec![0u8; 1 << 20];
        if block == 0 {
            let mut hasher = Sha1::new();
            loop {
                self.check_cancel()?;
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                self.advance(n);
            }
            digests.push(crate::hex(&hasher.finalize()));
            return Ok(digests);
        }
        let mut hasher = Sha1::new();
        let mut in_block = 0u64;
        loop {
            self.check_cancel()?;
            let want = usize::try_from((block - in_block).min(buf.len() as u64)).unwrap_or(1);
            let n = reader.read(&mut buf[..want])?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            in_block += n as u64;
            self.advance(n);
            if in_block == block {
                digests.push(crate::hex(&hasher.finalize_reset()));
                in_block = 0;
            }
        }
        // An empty file has no blocks and so no checksums.
        if in_block > 0 {
            digests.push(crate::hex(&hasher.finalize()));
        }
        Ok(digests)
    }

    fn check_cancel(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(io::ErrorKind::Interrupted.into())
        } else {
            Ok(())
        }
    }

    fn advance(&mut self, n: usize) {
        self.hashed += n as u64;
        (self.progress)(self.hashed);
    }
}

fn compare(actual: &[String], expected: &[String]) -> FileStatus {
    let first_bad = actual
        .iter()
        .zip(expected)
        .position(|(a, e)| !a.eq_ignore_ascii_case(e.trim()));
    match first_bad {
        Some(block) => FileStatus::ChecksumMismatch { block },
        None if actual.len() != expected.len() => FileStatus::ChecksumMismatch {
            block: actual.len().min(expected.len()),
        },
        None => FileStatus::Ok,
    }
}

struct HashesEntry {
    name: String,
    size: Result<Option<u64>, PayloadError>,
    block: Result<u64, PayloadError>,
    checksums: Vec<String>,
}

/// `hashes.txt` has no section headers: each `FileName` starts a new entry.
fn parse_hashes(text: &str) -> Vec<HashesEntry> {
    let mut groups: Vec<Vec<Entry>> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        let Some((key, value)) = parse_entry(line) else {
            continue;
        };
        if key.eq_ignore_ascii_case("FileName") {
            groups.push(Vec::new());
        }
        if let Some(group) = groups.last_mut() {
            group.push(Entry {
                key,
                value,
                line: i + 1,
            });
        }
    }
    groups
        .into_iter()
        .map(|entries| {
            let section = Section {
                name: String::new(),
                line: 0,
                entries,
            };
            HashesEntry {
                name: section.get("FileName").unwrap_or_default().to_owned(),
                size: section
                    .get("FileSize")
                    .map(|v| parse_u64(v, "FileSize"))
                    .transpose(),
                block: checksum_size(section.get("CheckSumSize")),
                checksums: section.checksums(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\u{feff}[common]\r\n\
        vendor = \"VENDOR\"\r\n\
        variant = \"VAR-A\"\r\n\
        variant2 = \"VAR-B\"\r\n\
        region = \"Europe\"\r\n\
        release = \"MHI2_ER_VWG11_P4364\" # trailing comment\r\n\
        MUVersion = \"4364\"\r\n\
        SupportedTrains = \"MHI2_ER_VWG11_*, MHI2_ER_SKG11_*\"\r\n\
        ; a comment\r\n\
        \r\n\
        [Unit\\0\\default\\Application]\r\n\
        FileName = \"app.bin\"\r\n\
        FileSize = \"10\"\r\n\
        CheckSumSize = \"4\"\r\n\
        CheckSum2 = \"c\"\r\n\
        CheckSum = \"a\"\r\n\
        CheckSum1 = \"b\"\r\n\
        echo not ini\r\n\
        [Unit\\0\\default\\Dir]\r\n\
        FileSize = \"1\"\r\n";

    fn train(s: &str) -> Train {
        Train::parse(s).unwrap()
    }

    #[test]
    fn header_fields() {
        let info = Metainfo::parse(SAMPLE);
        assert_eq!(info.vendor(), Some("VENDOR"));
        assert_eq!(info.release(), Some("MHI2_ER_VWG11_P4364"));
        assert_eq!(info.mu_version(), Some("4364"));
        assert_eq!(info.variants(), ["VAR-A", "VAR-B"]);
        assert_eq!(info.regions(), ["Europe"]);
        assert_eq!(
            info.supported_trains(),
            ["MHI2_ER_VWG11_*", "MHI2_ER_SKG11_*"]
        );
        assert_eq!(
            info.odd_lines(),
            [OddLine {
                line: 18,
                text: "echo not ini".into()
            }]
        );
    }

    #[test]
    fn payload_sections() {
        let info = Metainfo::parse(SAMPLE);
        let payloads = info.payloads();
        assert_eq!(payloads.len(), 2);
        let app = &payloads[0];
        assert_eq!(app.role, Role::Application);
        assert_eq!(app.path, Ok(PathBuf::from("Unit/0/default/app.bin")));
        assert_eq!(app.file_size, Ok(Some(10)));
        assert_eq!(app.checksum_size, Ok(4));
        assert_eq!(app.checksums, ["a", "b", "c"]);
        let dir = &payloads[1];
        assert_eq!(dir.role, Role::Dir);
        assert_eq!(dir.path, Ok(PathBuf::from("Unit/0/default")));
        assert_eq!(dir.checksum_size, Ok(DEFAULT_CHECKSUM_SIZE));
    }

    #[test]
    fn repeated_keys_and_sections_are_kept() {
        let info = Metainfo::parse("[a]\nk = \"1\"\nk = \"2\"\n[a]\nk = \"3\"\n");
        assert_eq!(info.sections().len(), 2);
        let all: Vec<_> = info.sections()[0].get_all("K").collect();
        assert_eq!(all, ["1", "2"]);
        assert_eq!(info.sections()[1].get("k"), Some("3"));
    }

    #[test]
    fn values_quoted_and_bare() {
        assert_eq!(
            parse_entry("a = \"x = y\""),
            Some(("a".into(), "x = y".into()))
        );
        assert_eq!(parse_entry("a=\"\""), Some(("a".into(), String::new())));
        assert_eq!(parse_entry("a = bare"), Some(("a".into(), "bare".into())));
        assert_eq!(parse_entry("a = \"x\" junk"), None);
        assert_eq!(parse_entry("a b = \"x\""), None);
        assert_eq!(parse_entry("no equals"), None);
    }

    #[test]
    fn key_before_any_section_is_odd() {
        let info = Metainfo::parse("release = \"x\"\n[common]\n");
        assert_eq!(info.odd_lines().len(), 1);
        assert_eq!(info.release(), None);
    }

    #[test]
    fn source_paths_resolve_against_the_section() {
        let base = ["Demo", "version", "0", "default"];
        assert_eq!(
            resolve(&base, "../../MARKER"),
            Ok(PathBuf::from("Demo/version/MARKER"))
        );
        assert_eq!(
            resolve(&base, "sub\\f.bin"),
            Ok(PathBuf::from("Demo/version/0/default/sub/f.bin"))
        );
        assert!(matches!(
            resolve(&["A"], "../../x"),
            Err(PayloadError::Escapes(_))
        ));
        assert!(matches!(
            resolve(&["A"], "/etc/passwd"),
            Err(PayloadError::Absolute(_))
        ));
        assert!(matches!(
            resolve(&["A"], "C:\\x"),
            Err(PayloadError::Absolute(_))
        ));
    }

    #[test]
    fn accepts_by_supported_trains() {
        let info = Metainfo::parse(SAMPLE);
        let t = train("MHI2_ER_SKG11_P4364");
        let c = info.accepts(&Unit {
            train: &t,
            variant: None,
            region: None,
        });
        assert_eq!(c.verdict, Verdict::Accepted);
        assert_eq!(c.train, Check::Match);
        assert_eq!(c.variant, Check::UnitUnknown);

        let t = train("MHI2_US_VWG11_P4364");
        let c = info.accepts(&Unit {
            train: &t,
            variant: None,
            region: None,
        });
        assert_eq!(c.verdict, Verdict::Rejected);
        assert_eq!(c.train, Check::Mismatch);
    }

    #[test]
    fn variant_and_region_reject_when_known() {
        let info = Metainfo::parse(SAMPLE);
        let t = train("MHI2_ER_VWG11_P4364");
        let unit = |variant, region| Unit {
            train: &t,
            variant,
            region,
        };
        let ok = info.accepts(&unit(Some("var-b"), Some("Europe")));
        assert_eq!(ok.verdict, Verdict::Accepted);
        assert_eq!((ok.variant, ok.region), (Check::Match, Check::Match));
        let bad = info.accepts(&unit(Some("VAR-C"), Some("Europe")));
        assert_eq!(bad.verdict, Verdict::Rejected);
        assert_eq!(bad.variant, Check::Mismatch);
        let bad = info.accepts(&unit(None, Some("RoW")));
        assert_eq!(bad.region, Check::Mismatch);
        assert_eq!(bad.verdict, Verdict::Rejected);
    }

    #[test]
    fn wildcards_in_variant_and_trains_without_build() {
        let info =
            Metainfo::parse("[common]\nvariant = \"VAR-*\"\nSupportedTrains = \"MHI2_ER_VWG11\"\n");
        let t = train("MHI2_ER_VWG11_P4364");
        let c = info.accepts(&Unit {
            train: &t,
            variant: Some("VAR-XYZ"),
            region: Some("anything"),
        });
        assert_eq!(c.verdict, Verdict::Accepted);
        assert_eq!(c.variant, Check::Match);
        assert_eq!(c.region, Check::NotListed);
    }

    #[test]
    fn no_supported_trains_is_unknown() {
        let info = Metainfo::parse("[common]\nrelease = \"MHI2_ER_VWG11_P4364\"\n");
        let t = train("MHI2_ER_VWG11_P4364");
        let c = info.accepts(&Unit {
            train: &t,
            variant: None,
            region: None,
        });
        assert_eq!(c.verdict, Verdict::Unknown);
        assert_eq!(c.train, Check::NotListed);
    }

    #[test]
    fn names_are_checked_against_release() {
        let info = Metainfo::parse(SAMPLE);
        assert_eq!(
            info.check_name("MHI2_ER_VWG11_P4364.7z"),
            NameCheck::Matches
        );
        assert_eq!(
            info.check_name("fw-MHI2_ER_VWG11_P4526 (full).zip"),
            NameCheck::Differs {
                named: "MHI2_ER_VWG11_P4526".into()
            }
        );
        assert_eq!(info.check_name("firmware.zip"), NameCheck::NotNamed);
        assert_eq!(
            Metainfo::parse("[common]\n").check_name("MHI2_ER_VWG11_P4364"),
            NameCheck::NoRelease
        );
    }

    #[test]
    fn optional_metafile_checksum_preserves_line_endings_and_rejects_duplicates() {
        for newline in ["\n", "\r\n"] {
            let body = format!("[common]{newline}release=test{newline}");
            let hash = crate::hex(&Sha1::digest(body.as_bytes()));
            let field = format!("MetafileChecksum = \"{hash}\"{newline}");
            let valid = format!("{body}{field}");
            let ok = |s: &str| Metainfo::parse(s).valid_metafile_checksum(s.as_bytes());
            assert!(ok(&body) && ok(&valid));
            assert!(!ok(&valid.replace("test", "other")));
            assert!(!ok(&format!("{valid}{field}")));
        }
    }

    #[test]
    fn harman_checksum_excludes_only_the_complete_signature_trailer() {
        let body = "[common]\r\nrelease=test\r\n";
        let hash = crate::hex(&Sha1::digest(body.as_bytes()));
        let mut text = format!("{body}MetafileChecksum={hash}\r\n[Signature]\r\n");
        let valid = |s: &str| Metainfo::parse(s).valid_metafile_checksum(s.as_bytes());
        assert!(!valid(&text));
        for i in 1..=8 {
            text.push_str(&format!("signature{i} = \"{}\"\r\n", "ab".repeat(16)));
            assert!(valid(&text));
        }
        assert!(!valid(&text.replace("test", "changed")));
        assert!(!valid(&text.replace("signature2", "signature1")));
        assert!(!valid(&text.replace("abab", "zzzz")));
        assert!(!valid(&format!("{text}[File]\r\nFileName=extra")));
        assert!(valid(&format!("{text}\r\n\r\n")));
        assert!(valid(&text.replace(" = \"", "=\"")));
        assert!(!valid(&format!(
            "{text}\r\nsignature9 = \"{}\"\r\n",
            "ab".repeat(16)
        )));
        assert!(!valid(
            &text.replace(&format!("\"{}\"\r\n", "ab".repeat(16)), "\"\"\r\n")
        ));
        let ten = (9..=10).fold(text.clone(), |t, i| {
            t + &format!("signature{i} = \"{}\"\r\n", "cd".repeat(16))
        });
        assert!(valid(&ten));
        let before = format!(
            "[Signature]\r\nsignature1 = \"{}\"\r\n{body}MetafileChecksum={hash}\r\n",
            "ab".repeat(16)
        );
        assert!(!valid(&before));
    }

    #[test]
    fn checksum_comparison() {
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            compare(&s(&["ab", "cd"]), &s(&["AB", "cd"])),
            FileStatus::Ok
        );
        assert_eq!(
            compare(&s(&["ab", "cd"]), &s(&["ab", "ce"])),
            FileStatus::ChecksumMismatch { block: 1 }
        );
        assert_eq!(
            compare(&s(&["ab"]), &s(&["ab", "cd"])),
            FileStatus::ChecksumMismatch { block: 1 }
        );
    }
}
