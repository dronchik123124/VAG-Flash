//! Downloaded files, stored once by content:
//! `<root>/files/<sha256[0..2]>/<sha256>/<original name>`, with `index.json`
//! mapping package and file ids to them. Partial downloads live in
//! `<root>/downloads/` until they are complete and verified.
//!
//! A file is moved into place before the index names it, and the index is
//! replaced atomically, so an interrupted write leaves at worst a file the
//! index does not know about. Those are reported as orphaned bytes and
//! adopted again when the same content is inserted.

use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::is_sha256_hex;

pub const INDEX_FILE: &str = "index.json";
const INDEX_TMP: &str = "index.json.tmp";
const CORRUPT_INDEX: &str = "index.json.corrupt";
const FILES_DIR: &str = "files";
const DOWNLOADS_DIR: &str = "downloads";
const SCHEMA_VERSION: u32 = 1;
/// Extra free space required on top of the download itself.
pub const SPACE_MARGIN_PERCENT: u64 = 10;

#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{0} is not a valid file or package name")]
    InvalidName(String),
    #[error("{0} is not a lowercase SHA-256")]
    InvalidHash(String),
    #[error("index.json has schema version {0}, newer than this app")]
    NewerIndex(u32),
    #[error("needs {required} bytes free, {available} available")]
    NoSpace { required: u64, available: u64 },
}

impl CacheError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "cache_io",
            Self::InvalidName(_) => "cache_invalid_name",
            Self::InvalidHash(_) => "cache_invalid_hash",
            Self::NewerIndex(_) => "cache_newer_index",
            Self::NoSpace { .. } => "cache_no_space",
        }
    }
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> CacheError + '_ {
    move |source| CacheError::Io {
        path: path.to_owned(),
        source,
    }
}

/// How a cached file was last shown to be the right one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verification {
    /// Nothing to check it against: no catalog hash and no `metainfo2.txt`.
    #[default]
    Unverified,
    /// Matches the SHA-256 in the catalog.
    Catalog,
    /// The package's own `metainfo2.txt` checksums all match.
    Metainfo,
    /// The last check found a mismatch or a damaged file.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub package: String,
    pub file: String,
    pub sha256: String,
    pub size: u64,
    /// Unix seconds.
    pub added: u64,
    pub last_used: u64,
    // Defaulted so indexes written before these fields still load.
    #[serde(default)]
    pub verification: Verification,
    /// Unix seconds of the last check that set `verification`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_at: Option<u64>,
}

impl Entry {
    fn rel_path(&self) -> PathBuf {
        blob_rel(&self.sha256, &self.file)
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Index {
    schema_version: u32,
    entries: Vec<Entry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepairReport {
    /// Entries whose file was missing or had the wrong size.
    pub dropped: Vec<Entry>,
    /// The index could not be read and was moved to `index.json.corrupt`.
    pub corrupt_index: bool,
    created: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheUsage {
    pub entries: usize,
    /// Bytes of indexed files, each stored file counted once.
    pub bytes: u64,
    /// Files under `files/` that no entry points to.
    pub orphaned_bytes: u64,
    /// Partial downloads.
    pub partial_bytes: u64,
}

impl CacheUsage {
    pub fn total(&self) -> u64 {
        self.bytes + self.orphaned_bytes + self.partial_bytes
    }
}

#[derive(Debug)]
pub struct Cache {
    root: PathBuf,
    entries: Vec<Entry>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn blob_rel(sha256: &str, file: &str) -> PathBuf {
    Path::new(FILES_DIR)
        .join(&sha256[..2])
        .join(sha256)
        .join(file)
}

/// One plain path component: no separators, no `.` or `..`.
fn check_name(name: &str) -> Result<(), CacheError> {
    let mut components = Path::new(name).components();
    let ok = !name.is_empty()
        && !name.contains(['/', '\\', '\0'])
        && matches!(components.next(), Some(Component::Normal(_)))
        && components.next().is_none();
    if ok {
        Ok(())
    } else {
        Err(CacheError::InvalidName(name.to_owned()))
    }
}

/// Fails unless `available` covers `required` plus the safety margin.
pub fn check_space(required: u64, available: u64) -> Result<(), CacheError> {
    let required = required.saturating_add(required.div_ceil(100) * SPACE_MARGIN_PERCENT);
    if available < required {
        return Err(CacheError::NoSpace {
            required,
            available,
        });
    }
    Ok(())
}

fn dir_size(path: &Path) -> u64 {
    let Ok(read) = fs::read_dir(path) else {
        return 0;
    };
    read.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

fn file_len(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()
        .filter(fs::Metadata::is_file)
        .map(|m| m.len())
}

impl Cache {
    /// Opens or creates a cache and drops index entries whose file is gone.
    pub fn open(root: impl Into<PathBuf>) -> Result<(Self, RepairReport), CacheError> {
        let root = root.into();
        for dir in [FILES_DIR, DOWNLOADS_DIR] {
            let path = root.join(dir);
            fs::create_dir_all(&path).map_err(io_err(&path))?;
        }
        // Left behind by a write that never reached the rename.
        let _ = fs::remove_file(root.join(INDEX_TMP));

        let mut report = RepairReport::default();
        let index_path = root.join(INDEX_FILE);
        let entries = match fs::read(&index_path) {
            Ok(bytes) => match serde_json::from_slice::<Index>(&bytes) {
                Ok(index) if index.schema_version > SCHEMA_VERSION => {
                    return Err(CacheError::NewerIndex(index.schema_version));
                }
                Ok(index) => index.entries,
                Err(_) => {
                    let aside = root.join(CORRUPT_INDEX);
                    fs::rename(&index_path, &aside).map_err(io_err(&aside))?;
                    report.corrupt_index = true;
                    Vec::new()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Written right away so the folder is recognisable as a cache.
                report.created = true;
                Vec::new()
            }
            Err(e) => return Err(io_err(&index_path)(e)),
        };

        let mut cache = Self {
            root,
            entries: Vec::new(),
        };
        for entry in entries {
            let valid = check_name(&entry.package).is_ok()
                && check_name(&entry.file).is_ok()
                && is_sha256_hex(&entry.sha256)
                && file_len(&cache.root.join(entry.rel_path())) == Some(entry.size);
            if valid {
                cache.entries.push(entry);
            } else {
                report.dropped.push(entry);
            }
        }
        let created = std::mem::take(&mut report.created);
        if created || !report.dropped.is_empty() || report.corrupt_index {
            cache.save()?;
        }
        Ok((cache, report))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, package: &str, file: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.package == package && e.file == file)
    }

    pub fn path_of(&self, entry: &Entry) -> PathBuf {
        self.root.join(entry.rel_path())
    }

    /// Where a download for this package file should be written before insert.
    pub fn download_path(&self, package: &str, file: &str) -> Result<PathBuf, CacheError> {
        check_name(package)?;
        check_name(file)?;
        Ok(self.root.join(DOWNLOADS_DIR).join(package).join(file))
    }

    /// Fails unless the cache volume has room for `required` more bytes.
    pub fn ensure_space(&self, required: u64) -> Result<(), CacheError> {
        let available = fs4::available_space(&self.root).map_err(io_err(&self.root))?;
        check_space(required, available)
    }

    pub fn available_space(&self) -> Result<u64, CacheError> {
        fs4::available_space(&self.root).map_err(io_err(&self.root))
    }

    /// Moves a verified file into the cache and indexes it. `sha256` must be
    /// the hash of `src`; the caller has just computed or checked it.
    pub fn insert(
        &mut self,
        package: &str,
        file: &str,
        src: &Path,
        sha256: &str,
    ) -> Result<Entry, CacheError> {
        check_name(package)?;
        check_name(file)?;
        if !is_sha256_hex(sha256) {
            return Err(CacheError::InvalidHash(sha256.to_owned()));
        }
        let size = file_len(src)
            .ok_or_else(|| io_err(src)(std::io::Error::from(std::io::ErrorKind::NotFound)))?;
        let target = self.root.join(blob_rel(sha256, file));
        // A same-size blob can have been damaged since its last import.
        // Replace it with the freshly checked bytes, including on retries.
        if src != target {
            let dir = target.parent().unwrap_or(&self.root);
            fs::create_dir_all(dir).map_err(io_err(dir))?;
            move_file(src, &target)?;
        }
        let time = now();
        let entry = Entry {
            package: package.to_owned(),
            file: file.to_owned(),
            sha256: sha256.to_owned(),
            size,
            added: time,
            last_used: time,
            verification: Verification::Unverified,
            verified_at: None,
        };
        let old = self.get(package, file).cloned();
        self.entries
            .retain(|e| !(e.package == package && e.file == file));
        self.entries.push(entry.clone());
        self.save()?;
        if let Some(old) = old
            && old.rel_path() != entry.rel_path()
        {
            self.delete_unreferenced(&old)?;
        }
        Ok(entry)
    }

    /// Makes a stored file available under a second name without copying it.
    /// Returns `false` when the volume has no hard links.
    pub fn link(&mut self, package: &str, from: &str, to: &str) -> Result<bool, CacheError> {
        check_name(to)?;
        let Some(source) = self.get(package, from).cloned() else {
            return Ok(false);
        };
        let entry = Entry {
            file: to.to_owned(),
            last_used: now(),
            ..source.clone()
        };
        let target = self.root.join(entry.rel_path());
        if file_len(&target).is_none()
            && fs::hard_link(self.root.join(source.rel_path()), &target).is_err()
        {
            return Ok(false);
        }
        self.entries
            .retain(|e| !(e.package == package && e.file == to));
        self.entries.push(entry);
        self.save()?;
        Ok(true)
    }

    /// Whether `root` holds an index this app wrote, not just a file of
    /// that name.
    pub fn is_cache(root: &Path) -> bool {
        root.join(FILES_DIR).is_dir()
            && fs::read(root.join(INDEX_FILE))
                .is_ok_and(|bytes| serde_json::from_slice::<Index>(&bytes).is_ok())
    }

    /// Bytes of this download that are already on disk.
    pub fn downloaded(&self, dest: &Path) -> u64 {
        file_len(&crate::download::part_path(dest)).unwrap_or(0)
    }

    pub fn touch(&mut self, package: &str, file: &str) -> Result<(), CacheError> {
        let time = now();
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|e| e.package == package && e.file == file)
        {
            entry.last_used = time;
            self.save()?;
        }
        Ok(())
    }

    /// Records a check result for one file of a package, or for all of them
    /// when `file` is `None`. Returns how many entries were updated.
    pub fn mark(
        &mut self,
        package: &str,
        file: Option<&str>,
        verification: Verification,
    ) -> Result<usize, CacheError> {
        let time = now();
        let mut changed = 0;
        for entry in self
            .entries
            .iter_mut()
            .filter(|e| e.package == package && file.is_none_or(|f| e.file == f))
        {
            entry.verification = verification;
            entry.verified_at = Some(time);
            changed += 1;
        }
        if changed > 0 {
            self.save()?;
        }
        Ok(changed)
    }

    pub fn remove(&mut self, package: &str, file: &str) -> Result<bool, CacheError> {
        let Some(entry) = self.get(package, file).cloned() else {
            return Ok(false);
        };
        self.entries
            .retain(|e| !(e.package == package && e.file == file));
        self.save()?;
        self.delete_unreferenced(&entry)?;
        Ok(true)
    }

    pub fn remove_package(&mut self, package: &str) -> Result<usize, CacheError> {
        let (gone, kept): (Vec<_>, Vec<_>) =
            self.entries.drain(..).partition(|e| e.package == package);
        self.entries = kept;
        self.save()?;
        for entry in &gone {
            self.delete_unreferenced(entry)?;
        }
        if let Ok(path) = self.download_path(package, "x")
            && let Some(dir) = path.parent()
        {
            remove_dir_all_if_exists(dir)?;
        }
        Ok(gone.len())
    }

    /// Deletes every cached file, orphan and partial download.
    pub fn clear(&mut self) -> Result<(), CacheError> {
        self.entries.clear();
        self.save()?;
        for dir in [FILES_DIR, DOWNLOADS_DIR] {
            let path = self.root.join(dir);
            remove_dir_all_if_exists(&path)?;
            fs::create_dir_all(&path).map_err(io_err(&path))?;
        }
        let _ = fs::remove_file(self.root.join(CORRUPT_INDEX));
        Ok(())
    }

    /// Deletes files under `files/` that no entry points to.
    pub fn remove_orphans(&self) -> Result<u64, CacheError> {
        let mut freed = 0;
        for path in self.orphans() {
            freed += file_len(&path).unwrap_or(0);
            fs::remove_file(&path).map_err(io_err(&path))?;
            self.prune_dirs(&path);
        }
        Ok(freed)
    }

    pub fn usage(&self) -> CacheUsage {
        let mut seen = std::collections::BTreeSet::new();
        let bytes = self
            .entries
            .iter()
            .filter(|e| seen.insert(e.rel_path()))
            .map(|e| e.size)
            .sum();
        CacheUsage {
            entries: self.entries.len(),
            bytes,
            orphaned_bytes: self.orphans().iter().filter_map(|p| file_len(p)).sum(),
            partial_bytes: dir_size(&self.root.join(DOWNLOADS_DIR)),
        }
    }

    fn orphans(&self) -> Vec<PathBuf> {
        let known: std::collections::BTreeSet<PathBuf> =
            self.entries.iter().map(|e| self.path_of(e)).collect();
        let mut found = Vec::new();
        collect_files(&self.root.join(FILES_DIR), &mut found);
        found.retain(|p| !known.contains(p));
        found
    }

    fn delete_unreferenced(&self, entry: &Entry) -> Result<(), CacheError> {
        let rel = entry.rel_path();
        if self.entries.iter().any(|e| e.rel_path() == rel) {
            return Ok(());
        }
        let path = self.root.join(rel);
        match fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io_err(&path)(e)),
            _ => {}
        }
        self.prune_dirs(&path);
        Ok(())
    }

    /// Removes now-empty `<sha>` and `<sha[0..2]>` directories above `path`.
    fn prune_dirs(&self, path: &Path) {
        let files = self.root.join(FILES_DIR);
        let mut dir = path.parent();
        while let Some(d) = dir {
            if d == files || !d.starts_with(&files) || fs::remove_dir(d).is_err() {
                break;
            }
            dir = d.parent();
        }
    }

    fn save(&self) -> Result<(), CacheError> {
        let index = Index {
            schema_version: SCHEMA_VERSION,
            entries: self.entries.clone(),
        };
        let json = serde_json::to_vec_pretty(&index).map_err(|e| CacheError::Io {
            path: self.root.join(INDEX_FILE),
            source: e.into(),
        })?;
        write_atomic(&self.root, &json)
    }
}

fn write_atomic(root: &Path, bytes: &[u8]) -> Result<(), CacheError> {
    let tmp = root.join(INDEX_TMP);
    let mut file = fs::File::create(&tmp).map_err(io_err(&tmp))?;
    file.write_all(bytes).map_err(io_err(&tmp))?;
    file.sync_all().map_err(io_err(&tmp))?;
    drop(file);
    let index = root.join(INDEX_FILE);
    fs::rename(&tmp, &index).map_err(io_err(&index))?;
    // Makes the rename itself durable on Unix; Windows cannot open directories this way.
    #[cfg(unix)]
    if let Ok(dir) = fs::File::open(root) {
        let _ = dir.sync_all();
    }
    Ok(())
}

/// Rename when possible; copy and delete when `src` is on another volume,
/// as with files picked up from the Downloads folder.
fn move_file(src: &Path, dst: &Path) -> Result<(), CacheError> {
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    let tmp = dst.with_extension("partial-copy");
    fs::copy(src, &tmp).map_err(io_err(&tmp))?;
    fs::File::open(&tmp)
        .and_then(|f| f.sync_all())
        .map_err(io_err(&tmp))?;
    fs::rename(&tmp, dst).map_err(io_err(dst))?;
    fs::remove_file(src).map_err(io_err(src))
}

fn remove_dir_all_if_exists(path: &Path) -> Result<(), CacheError> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io_err(path)(e)),
        _ => Ok(()),
    }
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        match entry.file_type() {
            Ok(t) if t.is_dir() => collect_files(&entry.path(), out),
            Ok(t) if t.is_file() => out.push(entry.path()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    use super::*;

    fn sha(bytes: &[u8]) -> String {
        crate::hex(&Sha256::digest(bytes))
    }

    /// Writes `bytes` into a scratch file outside the cache, like a finished download.
    fn source(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    fn setup() -> (tempfile::TempDir, tempfile::TempDir) {
        (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap())
    }

    #[test]
    fn insert_stores_by_hash_and_survives_reopen() {
        let (root, scratch) = setup();
        let (mut cache, report) = Cache::open(root.path()).unwrap();
        assert_eq!(report, RepairReport::default());
        let data = b"firmware bytes";
        let src = source(scratch.path(), "fw.zip", data);
        let entry = cache.insert("pkg", "fw.zip", &src, &sha(data)).unwrap();
        assert!(!src.exists());
        let hash = sha(data);
        let expected = root
            .path()
            .join("files")
            .join(&hash[..2])
            .join(&hash)
            .join("fw.zip");
        assert_eq!(cache.path_of(&entry), expected);
        assert_eq!(fs::read(&expected).unwrap(), data);

        let (cache, report) = Cache::open(root.path()).unwrap();
        assert_eq!(report, RepairReport::default());
        assert_eq!(cache.get("pkg", "fw.zip"), Some(&entry));
        assert_eq!(cache.usage().bytes, data.len() as u64);
    }

    #[test]
    fn interrupted_before_index_write_leaves_an_orphan_that_is_adopted() {
        let (root, scratch) = setup();
        let (cache, _) = Cache::open(root.path()).unwrap();
        let data = b"maps";
        let hash = sha(data);
        // Simulates a crash after the move but before the index was saved.
        let target = root.path().join(blob_rel(&hash, "maps.7z"));
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, data).unwrap();
        drop(cache);

        let (mut cache, report) = Cache::open(root.path()).unwrap();
        assert_eq!(report, RepairReport::default());
        assert!(cache.entries().is_empty());
        assert_eq!(cache.usage().orphaned_bytes, data.len() as u64);

        let src = source(scratch.path(), "maps.7z", data);
        cache.insert("maps", "maps.7z", &src, &hash).unwrap();
        assert!(!src.exists());
        let usage = cache.usage();
        assert_eq!((usage.bytes, usage.orphaned_bytes), (4, 0));
    }

    #[test]
    fn repeat_import_repairs_same_size_damage() {
        let (root, scratch) = setup();
        let (mut cache, _) = Cache::open(root.path()).unwrap();
        let insert = |cache: &mut Cache| {
            let src = source(scratch.path(), "a.bin", b"good");
            cache.insert("p", "a.bin", &src, &sha(b"good")).unwrap()
        };
        let entry = insert(&mut cache);
        fs::write(cache.path_of(&entry), b"oops").unwrap();
        insert(&mut cache);
        assert_eq!(fs::read(cache.path_of(&entry)).unwrap(), b"good");
        assert_eq!(cache.entries().len(), 1);
    }

    #[test]
    fn half_written_index_tmp_is_ignored() {
        let (root, scratch) = setup();
        let (mut cache, _) = Cache::open(root.path()).unwrap();
        let src = source(scratch.path(), "a.bin", b"a");
        let entry = cache.insert("p", "a.bin", &src, &sha(b"a")).unwrap();
        drop(cache);
        // A crash while writing the next index leaves a truncated temp file.
        fs::write(root.path().join(INDEX_TMP), b"{\"schema_vers").unwrap();

        let (cache, report) = Cache::open(root.path()).unwrap();
        assert_eq!(report, RepairReport::default());
        assert_eq!(cache.entries(), [entry]);
        assert!(!root.path().join(INDEX_TMP).exists());
    }

    #[test]
    fn entries_with_missing_or_truncated_files_are_dropped() {
        let (root, scratch) = setup();
        let (mut cache, _) = Cache::open(root.path()).unwrap();
        let a = cache
            .insert(
                "p",
                "a.bin",
                &source(scratch.path(), "a", b"aaaa"),
                &sha(b"aaaa"),
            )
            .unwrap();
        let b = cache
            .insert(
                "p",
                "b.bin",
                &source(scratch.path(), "b", b"bbbb"),
                &sha(b"bbbb"),
            )
            .unwrap();
        let c = cache
            .insert(
                "p",
                "c.bin",
                &source(scratch.path(), "c", b"cccc"),
                &sha(b"cccc"),
            )
            .unwrap();
        fs::remove_file(cache.path_of(&a)).unwrap();
        fs::write(cache.path_of(&b), b"bb").unwrap();
        drop(cache);

        let (cache, report) = Cache::open(root.path()).unwrap();
        assert_eq!(report.dropped, [a, b]);
        assert_eq!(cache.entries(), std::slice::from_ref(&c));
        // The repaired index was saved.
        let (cache, report) = Cache::open(root.path()).unwrap();
        assert_eq!(report, RepairReport::default());
        assert_eq!(cache.entries(), [c]);
    }

    #[test]
    fn corrupt_index_is_set_aside_and_files_are_kept() {
        let (root, scratch) = setup();
        let (mut cache, _) = Cache::open(root.path()).unwrap();
        cache
            .insert(
                "p",
                "a.bin",
                &source(scratch.path(), "a", b"aaaa"),
                &sha(b"aaaa"),
            )
            .unwrap();
        drop(cache);
        fs::write(root.path().join(INDEX_FILE), b"not json").unwrap();

        let (cache, report) = Cache::open(root.path()).unwrap();
        assert!(report.corrupt_index);
        assert!(cache.entries().is_empty());
        assert!(root.path().join(CORRUPT_INDEX).exists());
        assert_eq!(cache.usage().orphaned_bytes, 4);
    }

    #[test]
    fn newer_index_is_refused() {
        let (root, _) = setup();
        fs::write(
            root.path().join(INDEX_FILE),
            br#"{"schema_version": 99, "entries": []}"#,
        )
        .unwrap();
        assert!(matches!(
            Cache::open(root.path()),
            Err(CacheError::NewerIndex(99))
        ));
    }

    #[test]
    fn shared_content_is_deleted_with_its_last_entry() {
        let (root, scratch) = setup();
        let (mut cache, _) = Cache::open(root.path()).unwrap();
        let data = b"shared";
        let hash = sha(data);
        let one = cache
            .insert("one", "x.bin", &source(scratch.path(), "1", data), &hash)
            .unwrap();
        cache
            .insert("two", "x.bin", &source(scratch.path(), "2", data), &hash)
            .unwrap();
        assert_eq!(cache.usage().bytes, data.len() as u64);
        let path = cache.path_of(&one);

        assert!(cache.remove("one", "x.bin").unwrap());
        assert!(path.exists());
        assert_eq!(cache.remove_package("two").unwrap(), 1);
        assert!(!path.exists());
        assert!(!root.path().join("files").join(&hash[..2]).exists());
        assert!(!cache.remove("two", "x.bin").unwrap());
    }

    #[test]
    fn replacing_an_entry_deletes_the_old_file() {
        let (root, scratch) = setup();
        let (mut cache, _) = Cache::open(root.path()).unwrap();
        let old = cache
            .insert(
                "p",
                "f.bin",
                &source(scratch.path(), "1", b"v1"),
                &sha(b"v1"),
            )
            .unwrap();
        cache
            .insert(
                "p",
                "f.bin",
                &source(scratch.path(), "2", b"v2"),
                &sha(b"v2"),
            )
            .unwrap();
        assert!(!cache.path_of(&old).exists());
        assert_eq!(cache.entries().len(), 1);
    }

    #[test]
    fn clear_and_orphans() {
        let (root, scratch) = setup();
        let (mut cache, _) = Cache::open(root.path()).unwrap();
        cache
            .insert(
                "p",
                "a.bin",
                &source(scratch.path(), "a", b"aaaa"),
                &sha(b"aaaa"),
            )
            .unwrap();
        let orphan = root.path().join(blob_rel(&sha(b"zz"), "z.bin"));
        fs::create_dir_all(orphan.parent().unwrap()).unwrap();
        fs::write(&orphan, b"zz").unwrap();
        let partial = cache.download_path("p", "big.7z").unwrap();
        fs::create_dir_all(partial.parent().unwrap()).unwrap();
        fs::write(partial.with_extension("7z.part"), b"123").unwrap();

        let usage = cache.usage();
        assert_eq!(
            (usage.bytes, usage.orphaned_bytes, usage.partial_bytes),
            (4, 2, 3)
        );
        assert_eq!(usage.total(), 9);
        assert_eq!(cache.remove_orphans().unwrap(), 2);
        assert!(!orphan.exists());
        assert_eq!(cache.usage().orphaned_bytes, 0);

        cache.clear().unwrap();
        assert_eq!(cache.usage(), CacheUsage::default());
        let (cache, _) = Cache::open(root.path()).unwrap();
        assert!(cache.entries().is_empty());
    }

    #[test]
    fn names_and_hashes_are_validated() {
        let (root, scratch) = setup();
        let (mut cache, _) = Cache::open(root.path()).unwrap();
        let src = source(scratch.path(), "a", b"a");
        for bad in ["", ".", "..", "a/b", "a\\b", "/abs"] {
            assert!(
                matches!(
                    cache.insert("p", bad, &src, &sha(b"a")),
                    Err(CacheError::InvalidName(_))
                ),
                "{bad:?}"
            );
            assert!(cache.download_path(bad, "f").is_err(), "{bad:?}");
        }
        assert!(matches!(
            cache.insert("p", "a", &src, "ABC"),
            Err(CacheError::InvalidHash(_))
        ));
        assert!(src.exists());
    }

    #[test]
    fn touch_updates_last_used() {
        let (root, scratch) = setup();
        let (mut cache, _) = Cache::open(root.path()).unwrap();
        cache
            .insert("p", "a", &source(scratch.path(), "a", b"a"), &sha(b"a"))
            .unwrap();
        cache.entries[0].last_used = 0;
        cache.touch("p", "a").unwrap();
        assert!(cache.get("p", "a").unwrap().last_used > 0);
    }

    #[test]
    fn mark_records_the_check_and_survives_reopen() {
        let (root, scratch) = setup();
        let (mut cache, _) = Cache::open(root.path()).unwrap();
        for name in ["a.zip.001", "a.zip.002"] {
            let data = name.as_bytes();
            cache
                .insert("fw", name, &source(scratch.path(), name, data), &sha(data))
                .unwrap();
        }
        cache
            .insert("other", "b", &source(scratch.path(), "b", b"b"), &sha(b"b"))
            .unwrap();
        assert_eq!(
            cache.get("fw", "a.zip.001").unwrap().verification,
            Verification::Unverified
        );
        assert_eq!(
            cache
                .mark("fw", Some("a.zip.002"), Verification::Catalog)
                .unwrap(),
            1
        );
        assert_eq!(cache.mark("fw", None, Verification::Metainfo).unwrap(), 2);
        assert_eq!(cache.mark("gone", None, Verification::Failed).unwrap(), 0);

        let (cache, _) = Cache::open(root.path()).unwrap();
        for name in ["a.zip.001", "a.zip.002"] {
            let entry = cache.get("fw", name).unwrap();
            assert_eq!(entry.verification, Verification::Metainfo);
            assert!(entry.verified_at.is_some());
        }
        assert_eq!(
            cache.get("other", "b").unwrap().verification,
            Verification::Unverified
        );
    }

    #[test]
    fn index_without_verification_fields_still_loads() {
        let (root, scratch) = setup();
        let (mut cache, _) = Cache::open(root.path()).unwrap();
        let entry = cache
            .insert("p", "a", &source(scratch.path(), "a", b"a"), &sha(b"a"))
            .unwrap();
        drop(cache);
        let old = serde_json::json!({
            "schema_version": 1,
            "entries": [{
                "package": "p", "file": "a", "sha256": entry.sha256,
                "size": 1, "added": 5, "last_used": 6
            }]
        });
        fs::write(root.path().join(INDEX_FILE), old.to_string()).unwrap();
        let (cache, report) = Cache::open(root.path()).unwrap();
        assert!(report.dropped.is_empty());
        let entry = cache.get("p", "a").unwrap();
        assert_eq!(entry.verification, Verification::Unverified);
        assert_eq!(entry.verified_at, None);
    }

    #[test]
    fn space_check_adds_ten_percent() {
        assert!(check_space(1000, 1100).is_ok());
        assert!(matches!(
            check_space(1000, 1099),
            Err(CacheError::NoSpace {
                required: 1100,
                available: 1099
            })
        ));
        assert!(check_space(0, 0).is_ok());
        // Rounds the margin up so small files still get one.
        assert!(check_space(1, 1).is_err());
        assert!(check_space(u64::MAX, u64::MAX).is_ok());
    }

    #[test]
    fn ensure_space_reads_the_volume() {
        let (root, _) = setup();
        let (cache, _) = Cache::open(root.path()).unwrap();
        assert!(cache.ensure_space(1).is_ok());
        assert!(matches!(
            cache.ensure_space(u64::MAX / 2),
            Err(CacheError::NoSpace { .. })
        ));
    }
}
