//! Unpacking downloaded packages into a staging directory.
//!
//! Every entry is checked before the first byte is written: names that are
//! absolute, contain `..`, or name a device on Windows, links of any kind,
//! encrypted entries and names that collide on a case-insensitive file
//! system all refuse the whole archive. Free space is checked against the
//! uncompressed sizes. A failed or cancelled extraction removes what it wrote.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Extra free space required on top of the uncompressed size, as for the cache.
pub const SPACE_MARGIN_PERCENT: u64 = 10;
const BUF_SIZE: usize = 1 << 20;

#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{0} is not a 7z, zip or tar archive")]
    Unsupported(PathBuf),
    #[error("the archive is damaged: {0}")]
    Corrupt(String),
    #[error("entry {0:?} would be written outside the staging folder")]
    UnsafePath(String),
    #[error("entry {0:?} is a link")]
    Link(String),
    #[error("entry {0:?} is not a regular file or folder")]
    SpecialEntry(String),
    #[error("entry {0:?} is encrypted")]
    Encrypted(String),
    #[error("entry {0:?} appears twice")]
    Duplicate(String),
    #[error("entry {path:?} holds {actual} bytes, its header says {expected}")]
    SizeMismatch {
        path: String,
        expected: u64,
        actual: u64,
    },
    #[error("part {0} of the archive is missing")]
    MissingPart(PathBuf),
    #[error("needs {required} bytes free, {available} available")]
    NoSpace { required: u64, available: u64 },
    #[error("staging folder {0} is not empty")]
    StagingNotEmpty(PathBuf),
    #[error("cancelled")]
    Cancelled,
}

impl ArchiveError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "archive_io",
            Self::Unsupported(_) => "archive_unsupported",
            Self::Corrupt(_) => "archive_corrupt",
            Self::UnsafePath(_) => "archive_unsafe_path",
            Self::Link(_) => "archive_link",
            Self::SpecialEntry(_) => "archive_special_entry",
            Self::Encrypted(_) => "archive_encrypted",
            Self::Duplicate(_) => "archive_duplicate",
            Self::SizeMismatch { .. } => "archive_size_mismatch",
            Self::MissingPart(_) => "archive_missing_part",
            Self::NoSpace { .. } => "archive_no_space",
            Self::StagingNotEmpty(_) => "archive_staging_not_empty",
            Self::Cancelled => "cancelled",
        }
    }
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> ArchiveError + '_ {
    move |source| ArchiveError::Io {
        path: path.to_owned(),
        source,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    SevenZ,
    Zip,
    Tar,
}

/// An archive on disk, possibly split into `.001`, `.002`, ... parts that
/// together form one byte stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveSource {
    pub kind: ArchiveKind,
    pub parts: Vec<PathBuf>,
}

fn kind_of(name: &str) -> Option<ArchiveKind> {
    let name = name.to_ascii_lowercase();
    if name.ends_with(".7z") {
        Some(ArchiveKind::SevenZ)
    } else if name.ends_with(".zip") {
        Some(ArchiveKind::Zip)
    } else if name.ends_with(".tar") {
        Some(ArchiveKind::Tar)
    } else {
        None
    }
}

impl ArchiveKind {
    /// Browser imports can use a catalog cache key independent of the actual format.
    pub fn sniff_zip_or_7z(path: &Path) -> Result<Self, ArchiveError> {
        let mut header = [0; 6];
        File::open(path)
            .and_then(|mut file| file.read_exact(&mut header))
            .map_err(io_err(path))?;
        match header {
            [0x50, 0x4b, 3, 4, ..] => Ok(Self::Zip),
            [0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c] => Ok(Self::SevenZ),
            _ => Err(ArchiveError::Unsupported(path.to_owned())),
        }
    }
}

impl ArchiveSource {
    /// Recognises `.7z`, `.zip` and `.tar` by name, and split archives from
    /// their first part (`name.zip.001`); the following parts must sit next to it.
    pub fn detect(path: &Path) -> Result<Self, ArchiveError> {
        let unsupported = || ArchiveError::Unsupported(path.to_owned());
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(unsupported)?;
        if let Some(kind) = kind_of(&name) {
            return Ok(Self {
                kind,
                parts: vec![path.to_owned()],
            });
        }
        let (stem, number) = name.rsplit_once('.').ok_or_else(unsupported)?;
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return Err(unsupported());
        }
        let kind = kind_of(stem).ok_or_else(unsupported)?;
        let width = number.len();
        let dir = path.parent().unwrap_or(Path::new(""));
        let part = |n: usize| dir.join(format!("{stem}.{n:0width$}"));
        let first = part(1);
        if !first.is_file() {
            return Err(ArchiveError::MissingPart(first));
        }
        let parts = (1..).map(part).take_while(|p| p.is_file()).collect();
        Ok(Self { kind, parts })
    }

    /// The archive formed by a set of named files that may live in different
    /// folders, as in the download cache: one `.7z`/`.zip`/`.tar`, or the
    /// complete run of parts `name.zip.001` to `name.zip.NNN`. `None` when
    /// the files are anything else.
    pub fn from_files(files: &[(&str, &Path)]) -> Option<Self> {
        if let [(name, path)] = files
            && let Some(kind) = kind_of(name)
        {
            return Some(Self {
                kind,
                parts: vec![path.to_path_buf()],
            });
        }
        let mut numbered = Vec::new();
        let mut stem_of_all: Option<(&str, usize)> = None;
        for (name, path) in files {
            let (stem, number) = name.rsplit_once('.')?;
            if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            match stem_of_all {
                None => stem_of_all = Some((stem, number.len())),
                Some(first) if first == (stem, number.len()) => {}
                Some(_) => return None,
            }
            numbered.push((number.parse::<usize>().ok()?, path.to_path_buf()));
        }
        let (stem, _) = stem_of_all?;
        let kind = kind_of(stem)?;
        numbered.sort_by_key(|(n, _)| *n);
        let complete = numbered.iter().enumerate().all(|(i, (n, _))| *n == i + 1);
        complete.then(|| Self {
            kind,
            parts: numbered.into_iter().map(|(_, p)| p).collect(),
        })
    }

    fn open(&self) -> Result<Concat, ArchiveError> {
        Concat::open(&self.parts)
    }
}

/// Split parts read as one seekable stream, which zip and 7z need because
/// their index sits at the end.
struct Concat {
    parts: Vec<(File, u64, PathBuf)>,
    starts: Vec<u64>,
    len: u64,
    pos: u64,
}

impl Concat {
    fn open(paths: &[PathBuf]) -> Result<Self, ArchiveError> {
        let mut parts = Vec::new();
        let mut starts = Vec::new();
        let mut len = 0;
        for path in paths {
            let file = File::open(path).map_err(io_err(path))?;
            let size = file.metadata().map_err(io_err(path))?.len();
            starts.push(len);
            len += size;
            parts.push((file, size, path.clone()));
        }
        Ok(Self {
            parts,
            starts,
            len,
            pos: 0,
        })
    }
}

impl Read for Concat {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.pos < self.len {
            let i = self.starts.partition_point(|s| *s <= self.pos) - 1;
            let (file, size, _) = &mut self.parts[i];
            let offset = self.pos - self.starts[i];
            if offset >= *size {
                // Empty part.
                self.pos = self.starts[i] + *size;
                if i + 1 == self.starts.len() {
                    break;
                }
                continue;
            }
            file.seek(SeekFrom::Start(offset))?;
            let want = usize::try_from((*size - offset).min(buf.len() as u64)).unwrap_or(buf.len());
            let n = file.read(&mut buf[..want])?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.pos += n as u64;
            return Ok(n);
        }
        Ok(0)
    }
}

impl Seek for Concat {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = target.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.pos)
    }
}

/// One entry as it will land in the staging folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Relative, already checked.
    pub path: PathBuf,
    pub size: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    pub files: usize,
    pub bytes: u64,
}

const WINDOWS_DEVICES: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Turns an archive name into a relative path, or refuses it. `..` is
/// refused outright rather than resolved, so `a/../b` is refused as well.
pub fn safe_path(name: &str) -> Result<PathBuf, ArchiveError> {
    let unsafe_path = || ArchiveError::UnsafePath(name.to_owned());
    let normalized = name.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains('\0') {
        return Err(unsafe_path());
    }
    let mut path = PathBuf::new();
    for part in normalized.split('/').filter(|p| !p.is_empty() && *p != ".") {
        let stem = part.split('.').next().unwrap_or(part).to_ascii_lowercase();
        if part == ".."
            || part.contains(':')
            || part.chars().any(char::is_control)
            || WINDOWS_DEVICES.contains(&stem.as_str())
        {
            return Err(unsafe_path());
        }
        path.push(part);
    }
    if path.as_os_str().is_empty() {
        return Err(unsafe_path());
    }
    Ok(path)
}

fn corrupt(e: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::Corrupt(e.to_string())
}

fn zip_members(src: &ArchiveSource) -> Result<Vec<Member>, ArchiveError> {
    let mut zip = zip::ZipArchive::new(src.open()?).map_err(corrupt)?;
    let mut members = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(corrupt)?;
        let name = entry.name().map_err(corrupt)?.into_owned();
        let path = safe_path(&name)?;
        if entry.is_symlink() {
            return Err(ArchiveError::Link(name));
        }
        if entry.encrypted() {
            return Err(ArchiveError::Encrypted(name));
        }
        members.push(Member {
            path,
            size: if entry.is_dir() { 0 } else { entry.size() },
            is_dir: entry.is_dir(),
        });
    }
    Ok(members)
}

// 7z keeps Unix modes in the high 16 bits when this attribute bit is set.
const FILE_ATTRIBUTE_UNIX_EXTENSION: u32 = 0x8000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const S_IFMT: u32 = 0o170_000;
const S_IFLNK: u32 = 0o120_000;
const S_IFREG: u32 = 0o100_000;
const S_IFDIR: u32 = 0o040_000;

fn check_7z_entry(entry: &sevenz_rust2::ArchiveEntry) -> Result<PathBuf, ArchiveError> {
    let path = safe_path(&entry.name)?;
    if entry.has_windows_attributes {
        let attrs = entry.windows_attributes;
        if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(ArchiveError::Link(entry.name.clone()));
        }
        if attrs & FILE_ATTRIBUTE_UNIX_EXTENSION != 0 {
            match (attrs >> 16) & S_IFMT {
                S_IFLNK => return Err(ArchiveError::Link(entry.name.clone())),
                0 | S_IFREG | S_IFDIR => {}
                _ => return Err(ArchiveError::SpecialEntry(entry.name.clone())),
            }
        }
    }
    Ok(path)
}

fn sevenz_error(e: sevenz_rust2::Error) -> ArchiveError {
    match e {
        sevenz_rust2::Error::PasswordRequired => ArchiveError::Encrypted(String::new()),
        sevenz_rust2::Error::Io(source, _) => ArchiveError::Io {
            path: PathBuf::new(),
            source,
        },
        other => corrupt(other),
    }
}

fn sevenz_members(src: &ArchiveSource) -> Result<Vec<Member>, ArchiveError> {
    let mut reader = src.open()?;
    let archive = sevenz_rust2::Archive::read(&mut reader, &sevenz_rust2::Password::empty())
        .map_err(sevenz_error)?;
    archive
        .files
        .iter()
        .filter(|e| !e.is_anti_item)
        .map(|e| {
            Ok(Member {
                path: check_7z_entry(e)?,
                size: if e.is_directory { 0 } else { e.size },
                is_dir: e.is_directory,
            })
        })
        .collect()
}

fn check_tar_entry<R: Read>(entry: &tar::Entry<'_, R>) -> Result<Member, ArchiveError> {
    let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
    let path = safe_path(&name)?;
    let kind = entry.header().entry_type();
    if kind.is_symlink() || kind.is_hard_link() {
        return Err(ArchiveError::Link(name));
    }
    let is_dir = kind.is_dir();
    if !(is_dir || kind.is_file() || kind.is_contiguous()) {
        return Err(ArchiveError::SpecialEntry(name));
    }
    Ok(Member {
        path,
        size: if is_dir { 0 } else { entry.size() },
        is_dir,
    })
}

fn tar_members(src: &ArchiveSource) -> Result<Vec<Member>, ArchiveError> {
    let mut archive = tar::Archive::new(src.open()?);
    let mut members = Vec::new();
    for entry in archive.entries_with_seek().map_err(corrupt)? {
        members.push(check_tar_entry(&entry.map_err(corrupt)?)?);
    }
    Ok(members)
}

/// Lists and checks every entry without writing anything.
pub fn list(src: &ArchiveSource) -> Result<Vec<Member>, ArchiveError> {
    let members = match src.kind {
        ArchiveKind::Zip => zip_members(src)?,
        ArchiveKind::SevenZ => sevenz_members(src)?,
        ArchiveKind::Tar => tar_members(src)?,
    };
    // macOS and Windows file systems ignore case, so `A` and `a` would overwrite each other.
    let mut seen = BTreeSet::new();
    for m in &members {
        let key = m.path.to_string_lossy().to_lowercase();
        if !seen.insert((key, m.is_dir)) {
            return Err(ArchiveError::Duplicate(
                m.path.to_string_lossy().into_owned(),
            ));
        }
    }
    Ok(members)
}

/// The sizes come from the archive's own headers, so a crafted archive can
/// declare more than a u64 holds; a plain sum would wrap in release builds
/// and let it past [`check_space`].
fn total_size(members: &[Member]) -> u64 {
    members
        .iter()
        .fold(0u64, |total, m| total.saturating_add(m.size))
}

pub fn check_space(required: u64, available: u64) -> Result<(), ArchiveError> {
    let required = required.saturating_add(required.div_ceil(100) * SPACE_MARGIN_PERCENT);
    if available < required {
        return Err(ArchiveError::NoSpace {
            required,
            available,
        });
    }
    Ok(())
}

fn nearest_existing(path: &Path) -> &Path {
    path.ancestors()
        .find(|p| p.exists())
        .unwrap_or(Path::new("."))
}

fn prepare_staging(staging: &Path) -> Result<(), ArchiveError> {
    match fs::read_dir(staging) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(ArchiveError::StagingNotEmpty(staging.to_owned()));
            }
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(staging).map_err(io_err(staging))
        }
        Err(e) => Err(io_err(staging)(e)),
    }
}

struct Writer<'a> {
    staging: &'a Path,
    progress: &'a mut dyn FnMut(Progress),
    cancel: &'a AtomicBool,
    done: u64,
    total: u64,
    files: usize,
    buf: Vec<u8>,
}

impl Writer<'_> {
    fn dir(&self, rel: &Path) -> Result<(), ArchiveError> {
        let path = self.staging.join(rel);
        fs::create_dir_all(&path).map_err(io_err(&path))
    }

    /// Copies exactly `size` bytes; more or fewer is an error, so an entry
    /// cannot outgrow the space that was checked.
    fn file(&mut self, rel: &Path, size: u64, reader: &mut dyn Read) -> Result<(), ArchiveError> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(ArchiveError::Cancelled);
        }
        let path = self.staging.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        // create_new: never follows or replaces anything already there.
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(io_err(&path))?;
        let mut written = 0u64;
        let mut limited = reader.take(size + 1);
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(ArchiveError::Cancelled);
            }
            let n = match limited.read(&mut self.buf) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(corrupt(format!("{}: {e}", rel.display()))),
            };
            if n == 0 {
                break;
            }
            written += n as u64;
            if written > size {
                break;
            }
            out.write_all(&self.buf[..n]).map_err(io_err(&path))?;
            self.done += n as u64;
            (self.progress)(Progress {
                done: self.done,
                total: self.total,
            });
        }
        if written != size {
            return Err(ArchiveError::SizeMismatch {
                path: rel.to_string_lossy().into_owned(),
                expected: size,
                actual: written,
            });
        }
        out.sync_all().map_err(io_err(&path))?;
        self.files += 1;
        Ok(())
    }
}

/// Unpacks `src` into `staging`, which must be missing or empty. On any
/// error, including cancellation, `staging` is removed again.
pub fn extract(
    src: &ArchiveSource,
    staging: &Path,
    progress: &mut dyn FnMut(Progress),
    cancel: &AtomicBool,
) -> Result<Extracted, ArchiveError> {
    let members = list(src)?;
    let total = total_size(&members);
    let base = nearest_existing(staging);
    let available = fs4::available_space(base).map_err(io_err(base))?;
    check_space(total, available)?;
    prepare_staging(staging)?;
    let mut writer = Writer {
        staging,
        progress,
        cancel,
        done: 0,
        total,
        files: 0,
        buf: vec![0; BUF_SIZE],
    };
    (writer.progress)(Progress { done: 0, total });
    let result = match src.kind {
        ArchiveKind::Zip => extract_zip(src, &members, &mut writer),
        ArchiveKind::SevenZ => extract_7z(src, &mut writer),
        ArchiveKind::Tar => extract_tar(src, &mut writer),
    };
    match result {
        Ok(()) => Ok(Extracted {
            files: writer.files,
            bytes: writer.done,
        }),
        Err(e) => {
            let _ = fs::remove_dir_all(staging);
            Err(e)
        }
    }
}

fn extract_zip(
    src: &ArchiveSource,
    members: &[Member],
    writer: &mut Writer<'_>,
) -> Result<(), ArchiveError> {
    let mut zip = zip::ZipArchive::new(src.open()?).map_err(corrupt)?;
    for (i, member) in members.iter().enumerate() {
        if member.is_dir {
            writer.dir(&member.path)?;
            continue;
        }
        let mut entry = zip.by_index(i).map_err(corrupt)?;
        writer.file(&member.path, member.size, &mut entry)?;
    }
    Ok(())
}

fn extract_7z(src: &ArchiveSource, writer: &mut Writer<'_>) -> Result<(), ArchiveError> {
    let mut reader = sevenz_rust2::ArchiveReader::new(src.open()?, sevenz_rust2::Password::empty())
        .map_err(sevenz_error)?;
    let mut failure = None;
    // Directories and empty files come through the callback too, after the data blocks.
    let result = reader.for_each_entries_with_decision(|entry, data| {
        if entry.is_anti_item {
            return Ok(sevenz_rust2::EntryDecision::Continue);
        }
        let step = check_7z_entry(entry).and_then(|path| {
            if entry.is_directory {
                writer.dir(&path)
            } else {
                writer.file(&path, entry.size, data)
            }
        });
        match step {
            Ok(()) => Ok(sevenz_rust2::EntryDecision::Continue),
            Err(e) => {
                failure = Some(e);
                Ok(sevenz_rust2::EntryDecision::Stop)
            }
        }
    });
    if let Some(e) = failure {
        return Err(e);
    }
    result.map_err(sevenz_error)
}

fn extract_tar(src: &ArchiveSource, writer: &mut Writer<'_>) -> Result<(), ArchiveError> {
    let mut archive = tar::Archive::new(src.open()?);
    for entry in archive.entries().map_err(corrupt)? {
        let mut entry = entry.map_err(corrupt)?;
        let member = check_tar_entry(&entry)?;
        if member.is_dir {
            writer.dir(&member.path)?;
        } else {
            writer.file(&member.path, member.size, &mut entry)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_paths() {
        assert_eq!(safe_path("a/b.txt").unwrap(), PathBuf::from("a/b.txt"));
        assert_eq!(safe_path("a\\b.txt").unwrap(), PathBuf::from("a/b.txt"));
        assert_eq!(safe_path("./a//b/").unwrap(), PathBuf::from("a/b"));
        for bad in [
            "",
            "/etc/passwd",
            "\\server\\share",
            "../x",
            "a/../../x",
            "a/../b",
            "C:\\Windows\\x",
            "c:x",
            "a/file.txt:stream",
            "a/CON",
            "nul.txt",
            "a\0b",
            "a/\nb",
            ".",
        ] {
            assert!(
                matches!(safe_path(bad), Err(ArchiveError::UnsafePath(_))),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn archive_from_cached_files() {
        let a = Path::new("/c/aa/fw.zip.002");
        let b = Path::new("/c/bb/fw.zip.001");
        let c = Path::new("/c/cc/fw.zip.003");
        let split =
            ArchiveSource::from_files(&[("fw.zip.002", a), ("fw.zip.001", b), ("fw.zip.003", c)])
                .unwrap();
        assert_eq!(split.kind, ArchiveKind::Zip);
        assert_eq!(split.parts, [b, a, c]);

        let single = ArchiveSource::from_files(&[("Maps.7Z", a)]).unwrap();
        assert_eq!(single.kind, ArchiveKind::SevenZ);
        assert_eq!(single.parts, [a]);

        for files in [
            vec![],
            vec![("readme.txt", a)],
            vec![("fw.zip", a), ("readme.txt", b)],
            // A gap: part 2 is not cached.
            vec![("fw.zip.001", a), ("fw.zip.003", b)],
            vec![("fw.zip.002", a)],
            vec![("fw.zip.001", a), ("other.zip.002", b)],
            vec![("fw.zip.001", a), ("fw.zip.2", b)],
            vec![("fw.rar.001", a)],
        ] {
            assert!(ArchiveSource::from_files(&files).is_none(), "{files:?}");
        }
    }

    #[test]
    fn space_margin() {
        assert!(check_space(1000, 1100).is_ok());
        assert!(matches!(
            check_space(1000, 1099),
            Err(ArchiveError::NoSpace {
                required: 1100,
                available: 1099
            })
        ));
        assert!(check_space(0, 0).is_ok());
    }

    #[test]
    fn declared_sizes_that_overflow_are_not_room_enough() {
        let member = |size| Member {
            path: PathBuf::from("part.bin"),
            size,
            is_dir: false,
        };
        let members = [member(1 << 63), member(1 << 63)];
        assert_eq!(total_size(&members), u64::MAX);
        assert!(check_space(total_size(&members), 1 << 40).is_err());
    }

    #[test]
    fn concat_reads_and_seeks_across_parts() {
        let dir = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..=255).collect();
        let mut paths = Vec::new();
        for (i, chunk) in [&data[..100], &data[100..100], &data[100..]]
            .iter()
            .enumerate()
        {
            let p = dir.path().join(format!("x.zip.{:03}", i + 1));
            fs::write(&p, chunk).unwrap();
            paths.push(p);
        }
        let mut c = Concat::open(&paths).unwrap();
        let mut all = Vec::new();
        c.read_to_end(&mut all).unwrap();
        assert_eq!(all, data);
        c.seek(SeekFrom::End(-6)).unwrap();
        let mut tail = [0u8; 6];
        c.read_exact(&mut tail).unwrap();
        assert_eq!(tail, [250, 251, 252, 253, 254, 255]);
        c.seek(SeekFrom::Start(98)).unwrap();
        let mut mid = [0u8; 4];
        c.read_exact(&mut mid).unwrap();
        assert_eq!(mid, [98, 99, 100, 101]);
    }

    #[test]
    fn detects_kinds_and_parts() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["fw.7z.001", "fw.7z.002", "fw.7z.003", "fw.7z.005"] {
            fs::write(dir.path().join(name), b"x").unwrap();
        }
        let src = ArchiveSource::detect(&dir.path().join("fw.7z.002")).unwrap();
        assert_eq!(src.kind, ArchiveKind::SevenZ);
        assert_eq!(src.parts.len(), 3);
        assert_eq!(
            ArchiveSource::detect(Path::new("a/B.ZIP")).unwrap().kind,
            ArchiveKind::Zip
        );
        assert_eq!(
            ArchiveSource::detect(Path::new("a.tar")).unwrap().kind,
            ArchiveKind::Tar
        );
        assert!(matches!(
            ArchiveSource::detect(&dir.path().join("other.zip.001")),
            Err(ArchiveError::MissingPart(_))
        ));
        for bad in ["a.rar", "a.zip.x01", "a.001", "noext"] {
            assert!(
                matches!(
                    ArchiveSource::detect(Path::new(bad)),
                    Err(ArchiveError::Unsupported(_))
                ),
                "{bad}"
            );
        }
    }
}
