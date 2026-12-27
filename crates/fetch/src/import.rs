//! Browser-assisted import: the user downloads a file in their own browser
//! from a host we must not automate (rate limits, captchas, logins) and we
//! pick it up from the Downloads folder.
//!
//! A file is a candidate when it appeared after we started watching, is not
//! a browser's temporary file and matches the expected size (or, without a
//! size, the expected name). Once its size and modification time have not
//! changed for a while it is hashed; a catalog hash must match, and without
//! one the user confirms the file.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use notify::{RecursiveMode, Watcher};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, watch};

use crate::hex;

/// How long a file must stay unchanged before it counts as finished.
pub const DEFAULT_SETTLE: Duration = Duration::from_secs(2);
/// Rescan interval when the file system sends no events, and to notice settling.
pub const DEFAULT_POLL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expected {
    /// The catalog's file name.
    pub name: String,
    pub size: Option<u64>,
    /// Lowercase hex.
    pub sha256: Option<String>,
    /// Glob for names that change with every download, such as a date in
    /// a web builder's output (`MMI3G-Toolkit-*.zip`).
    pub pattern: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportOptions {
    pub dir: PathBuf,
    /// Capture before opening the browser, including when the download is instant.
    pub baseline: Option<Vec<Seen>>,
    pub expected: Expected,
    pub settle: Duration,
    pub poll: Duration,
}

impl ImportOptions {
    pub fn new(dir: impl Into<PathBuf>, expected: Expected) -> Self {
        Self {
            dir: dir.into(),
            baseline: None,
            expected,
            settle: DEFAULT_SETTLE,
            poll: DEFAULT_POLL,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Cancel,
    /// A file the user picked; checked like a detected one.
    ChooseFile(PathBuf),
    /// Answer to [`ImportEvent::NeedsConfirmation`].
    Confirm(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    WrongSize {
        expected: u64,
        actual: u64,
    },
    WrongHash,
    Empty,
    /// The user declined an unverified file.
    Declined,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportEvent {
    Waiting,
    /// A browser's temporary file is growing.
    Downloading {
        name: String,
        size: u64,
    },
    Checking {
        name: String,
        done: u64,
        total: u64,
    },
    /// The file was not the expected one; watching continues.
    Rejected {
        name: String,
        reason: Rejection,
    },
    /// No catalog hash: send [`Command::Confirm`].
    NeedsConfirmation {
        name: String,
        size: u64,
        sha256: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
    /// The catalog hash matched; false when the user confirmed the file.
    pub verified: bool,
    /// Picked by the user rather than found in the Downloads folder, so it
    /// should be copied, not moved.
    pub chosen: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("cancelled")]
    Cancelled,
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

impl ImportError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Cancelled => "cancelled",
            Self::Io { .. } => "import_io",
        }
    }
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> ImportError + '_ {
    move |source| ImportError::Io {
        path: path.to_owned(),
        source,
    }
}

/// One regular file in the watched folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Seen {
    pub name: String,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

// Chrome and Edge: .crdownload; Firefox: .part; Opera: .opdownload;
// Safari: a .download bundle; older Edge and others: .partial and .tmp.
const TEMP_SUFFIXES: [&str; 6] = [
    ".crdownload",
    ".part",
    ".partial",
    ".download",
    ".opdownload",
    ".tmp",
];

/// Browser work files, plus hidden files such as Chrome's
/// `.com.google.Chrome.XXXXXX` on macOS.
pub fn is_temporary(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.starts_with('.') || TEMP_SUFFIXES.iter().any(|s| lower.ends_with(s))
}

/// The final name a temporary file will get, when it shows one.
fn temp_target(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    TEMP_SUFFIXES
        .iter()
        .find(|s| lower.ends_with(*s))
        .map(|s| name[..name.len() - s.len()].to_ascii_lowercase())
        .filter(|t| !t.is_empty())
}

/// Whether `actual` is `expected` as a browser may save it: same name, or
/// with the copy number browsers add when the name is taken
/// (`name (1).zip`, `name(1).zip`, `name-1.zip`).
pub fn name_matches(expected: &str, actual: &str) -> bool {
    let expected = expected.to_ascii_lowercase();
    let actual = actual.to_ascii_lowercase();
    if expected == actual {
        return true;
    }
    let split = |s: &str| -> (String, String) {
        match s.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => (stem.to_owned(), format!(".{ext}")),
            _ => (s.to_owned(), String::new()),
        }
    };
    let (e_stem, e_ext) = split(&expected);
    let (a_stem, a_ext) = split(&actual);
    if e_ext != a_ext {
        return false;
    }
    let Some(suffix) = a_stem.strip_prefix(&e_stem) else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let bracketed = suffix
        .trim_start_matches(' ')
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .is_some_and(digits);
    bracketed || suffix.strip_prefix('-').is_some_and(digits)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Observation {
    /// The largest temporary file that appeared since watching started.
    pub downloading: Option<Seen>,
    /// Candidates that stopped changing; each is reported once.
    pub ready: Vec<Seen>,
}

const WRONG_SIZE_PATIENCE: u32 = 5;
/// Reads of a finished file that may fail before the import gives up.
const MAX_READ_FAILURES: u32 = 5;

/// Decides from successive folder listings which file is the download.
/// Holds no I/O, so it is tested with made-up listings and times.
#[derive(Debug)]
pub struct Detector {
    expected: Expected,
    settle: Duration,
    baseline: HashSet<Seen>,
    tracking: HashMap<String, (Seen, Instant)>,
    reported: HashSet<Seen>,
}

impl Detector {
    /// `existing` is the folder as it was when watching started; those
    /// files are ignored unless they change.
    pub fn new(expected: Expected, settle: Duration, existing: &[Seen]) -> Self {
        Self {
            expected,
            settle,
            baseline: existing.iter().cloned().collect(),
            tracking: HashMap::new(),
            reported: HashSet::new(),
        }
    }

    /// How long a file must stay unchanged before it is taken, or `None`
    /// when it is not the one being waited for.
    fn settles_after(&self, seen: &Seen) -> Option<Duration> {
        if self.expected.size == Some(seen.size) {
            return Some(self.settle);
        }
        let named = name_matches(&self.expected.name, &seen.name)
            || self
                .expected
                .pattern
                .as_deref()
                .is_some_and(|p| vagflash_core::pattern::matches(p, &seen.name));
        // The right name with the wrong size: the source has another version
        // now, or the download broke off. Waiting on in silence helps nobody,
        // but a download manager may only be pausing.
        named.then_some(if self.expected.size.is_some() {
            self.settle * WRONG_SIZE_PATIENCE
        } else {
            self.settle
        })
    }

    fn wanted(&self, seen: &Seen) -> bool {
        self.settles_after(seen).is_some()
    }

    /// Looks at a file again that could not be read this time.
    fn retry(&mut self, seen: &Seen) {
        self.reported.remove(seen);
        self.tracking.remove(&seen.name);
    }

    pub fn observe(&mut self, listing: &[Seen], now: Instant) -> Observation {
        let fresh: Vec<&Seen> = listing
            .iter()
            .filter(|s| !self.baseline.contains(*s))
            .collect();
        let temps: Vec<&Seen> = fresh
            .iter()
            .copied()
            .filter(|s| is_temporary(&s.name))
            .collect();
        // Firefox keeps an empty file under the final name next to the .part
        // it writes into; it is not finished while that .part exists.
        let busy: HashSet<String> = listing
            .iter()
            .filter_map(|s| temp_target(&s.name))
            .collect();
        let mut ready = Vec::new();
        let mut present = HashSet::new();
        for seen in fresh {
            if is_temporary(&seen.name)
                || seen.size == 0
                || busy.contains(&seen.name.to_ascii_lowercase())
                || self.reported.contains(seen)
            {
                continue;
            }
            let Some(settle) = self.settles_after(seen) else {
                continue;
            };
            present.insert(seen.name.clone());
            match self.tracking.get(&seen.name) {
                Some((last, since)) if last == seen => {
                    if now.duration_since(*since) >= settle {
                        self.reported.insert(seen.clone());
                        ready.push(seen.clone());
                    }
                }
                _ => {
                    self.tracking.insert(seen.name.clone(), (seen.clone(), now));
                }
            }
        }
        self.tracking.retain(|name, _| present.contains(name));
        Observation {
            downloading: temps.into_iter().max_by_key(|s| s.size).cloned(),
            ready,
        }
    }
}

/// Regular files directly in `dir`, plus Safari's `.download` bundles.
/// Symlinks are skipped.
pub fn list_dir(dir: &Path) -> io::Result<Vec<Seen>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        let Ok(meta) = entry.metadata() else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if meta.is_file() {
            out.push(Seen {
                name,
                size: meta.len(),
                modified: meta.modified().ok(),
            });
        } else if meta.is_dir() && name.to_ascii_lowercase().ends_with(".download") {
            out.push(safari_bundle(&entry.path(), name));
        }
    }
    Ok(out)
}

// Safari writes into a .download directory that holds the partial file, so
// the bundle's size is the transfer progress.
fn safari_bundle(path: &Path, name: String) -> Seen {
    let mut size = 0;
    let mut modified = None;
    for meta in std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(std::fs::Metadata::is_file)
    {
        size += meta.len();
        modified = modified.max(meta.modified().ok());
    }
    Seen {
        name,
        size,
        modified,
    }
}

/// A browser transfer can finish while the application is closed. Persist
/// only fingerprints of matching candidates, never a Downloads listing.
pub struct Checkpoint(PathBuf);

impl Checkpoint {
    pub fn open(root: &Path, identity: &str, opts: &mut ImportOptions) -> io::Result<(Self, bool)> {
        let key = hex(&Sha256::digest(format!(
            "{identity}:{:?}:{:?}",
            opts.dir, opts.expected
        )));
        std::fs::create_dir_all(root)?;
        let path = root.join(format!("watch-{key}.json"));
        let detector = Detector::new(opts.expected.clone(), opts.settle, &[]);
        let mut listing = list_dir(&opts.dir)?;
        let fingerprint = |s: &Seen| hex(&Sha256::digest(format!("{key}:{s:?}")));
        let old = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<HashSet<String>>(&bytes).ok());
        let resumed = old.is_some();
        if let Some(old) = old {
            listing.retain(|s| !detector.wanted(s) || old.contains(&fingerprint(s)));
        } else {
            let baseline: Vec<_> = listing
                .iter()
                .filter(|s| detector.wanted(s))
                .map(fingerprint)
                .collect();
            std::fs::write(&path, serde_json::to_vec(&baseline)?)?;
        }
        opts.baseline = Some(listing);
        Ok((Self(path), resumed))
    }

    pub fn finish(self) {
        let _ = std::fs::remove_file(self.0);
    }
}

/// SHA-256 of a file; `None` when cancelled.
fn hash_file(
    path: &Path,
    cancel: &AtomicBool,
    progress: &watch::Sender<u64>,
) -> io::Result<Option<String>> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        done += n as u64;
        progress.send_replace(done);
    }
    Ok(Some(hex(&hasher.finalize())))
}

enum Outcome {
    Accepted(Found),
    Rejected,
    /// The user picked another file while being asked about this one.
    Switch(PathBuf),
}

struct Session<'a> {
    opts: &'a ImportOptions,
    commands: &'a mut mpsc::Receiver<Command>,
    on_event: &'a mut (dyn FnMut(ImportEvent) + Send),
}

impl Session<'_> {
    fn emit(&mut self, event: ImportEvent) {
        (self.on_event)(event);
    }

    async fn check(&mut self, path: PathBuf, chosen: bool) -> Result<Outcome, ImportError> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let size = tokio::fs::metadata(&path)
            .await
            .map_err(io_err(&path))?
            .len();
        let reject = |reason| ImportEvent::Rejected {
            name: name.clone(),
            reason,
        };
        if size == 0 {
            self.emit(reject(Rejection::Empty));
            return Ok(Outcome::Rejected);
        }
        if let Some(expected) = self.opts.expected.size
            && expected != size
        {
            self.emit(reject(Rejection::WrongSize {
                expected,
                actual: size,
            }));
            return Ok(Outcome::Rejected);
        }
        let Some(sha256) = self.hash(&path, &name, size).await? else {
            return Err(ImportError::Cancelled);
        };
        match &self.opts.expected.sha256 {
            Some(want) if want.eq_ignore_ascii_case(&sha256) => Ok(Outcome::Accepted(Found {
                path,
                size,
                sha256,
                verified: true,
                chosen,
            })),
            Some(_) => {
                self.emit(reject(Rejection::WrongHash));
                Ok(Outcome::Rejected)
            }
            None => {
                self.emit(ImportEvent::NeedsConfirmation {
                    name: name.clone(),
                    size,
                    sha256: sha256.clone(),
                });
                match self.commands.recv().await {
                    Some(Command::Confirm(true)) => Ok(Outcome::Accepted(Found {
                        path,
                        size,
                        sha256,
                        verified: false,
                        chosen,
                    })),
                    Some(Command::Confirm(false)) => {
                        self.emit(reject(Rejection::Declined));
                        Ok(Outcome::Rejected)
                    }
                    Some(Command::ChooseFile(other)) => Ok(Outcome::Switch(other)),
                    Some(Command::Cancel) | None => Err(ImportError::Cancelled),
                }
            }
        }
    }

    async fn hash(
        &mut self,
        path: &Path,
        name: &str,
        total: u64,
    ) -> Result<Option<String>, ImportError> {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, mut rx) = watch::channel(0u64);
        let mut task = tokio::task::spawn_blocking({
            let path = path.to_owned();
            let cancel = cancel.clone();
            move || hash_file(&path, &cancel, &tx)
        });
        self.emit(ImportEvent::Checking {
            name: name.to_owned(),
            done: 0,
            total,
        });
        loop {
            tokio::select! {
                result = &mut task => {
                    let hashed = result
                        .map_err(|e| io_err(path)(io::Error::other(e)))?
                        .map_err(io_err(path))?;
                    // The task can finish before its last update is seen above.
                    let done = *rx.borrow();
                    self.emit(ImportEvent::Checking { name: name.to_owned(), done, total });
                    return Ok(hashed);
                }
                Ok(()) = rx.changed() => {
                    let done = *rx.borrow_and_update();
                    self.emit(ImportEvent::Checking { name: name.to_owned(), done, total });
                }
                cmd = self.commands.recv() => {
                    // Other commands make no sense while hashing; the UI disables them.
                    if matches!(cmd, Some(Command::Cancel) | None) {
                        cancel.store(true, Ordering::Relaxed);
                        let _ = task.await;
                        return Ok(None);
                    }
                }
            }
        }
    }

    /// Checks a file, following a switch to another picked file.
    async fn check_chain(
        &mut self,
        mut path: PathBuf,
        mut chosen: bool,
    ) -> Result<Option<Found>, ImportError> {
        loop {
            match self.check(path, chosen).await? {
                Outcome::Accepted(found) => return Ok(Some(found)),
                Outcome::Rejected => return Ok(None),
                Outcome::Switch(other) => {
                    path = other;
                    chosen = true;
                }
            }
        }
    }
}

async fn list(dir: &Path) -> Result<Vec<Seen>, ImportError> {
    let owned = dir.to_owned();
    tokio::task::spawn_blocking(move || list_dir(&owned))
        .await
        .map_err(|e| io_err(dir)(io::Error::other(e)))?
        .map_err(io_err(dir))
}

/// File system events only wake the loop up; the listing decides. Without a
/// watcher (it can fail on network folders) the poll interval still works.
fn start_watcher(
    dir: &Path,
    wake: mpsc::UnboundedSender<()>,
) -> Option<notify::RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |_: notify::Result<notify::Event>| {
        let _ = wake.send(());
    })
    .ok()?;
    watcher.watch(dir, RecursiveMode::NonRecursive).ok()?;
    Some(watcher)
}

/// Local imports only consider files the user selected, even if Downloads
/// does not exist or another matching file appears there.
pub async fn wait_for_selection(
    opts: &ImportOptions,
    commands: &mut mpsc::Receiver<Command>,
    on_event: &mut (dyn FnMut(ImportEvent) + Send),
) -> Result<Found, ImportError> {
    let mut session = Session {
        opts,
        commands,
        on_event,
    };
    session.emit(ImportEvent::Waiting);
    loop {
        match session.commands.recv().await {
            Some(Command::ChooseFile(path)) => {
                if let Some(found) = session.check_chain(path, true).await? {
                    return Ok(found);
                }
            }
            Some(Command::Confirm(_)) => {}
            Some(Command::Cancel) | None => return Err(ImportError::Cancelled),
        }
    }
}

/// Watches `opts.dir` until the expected file is found, the user picks a
/// file that passes the same checks, or the import is cancelled. The file
/// is left where it is; the caller moves it into the cache.
pub async fn wait_for_download(
    opts: &ImportOptions,
    commands: &mut mpsc::Receiver<Command>,
    on_event: &mut (dyn FnMut(ImportEvent) + Send),
) -> Result<Found, ImportError> {
    let (wake_tx, mut wake_rx) = mpsc::unbounded_channel();
    let _watcher = start_watcher(&opts.dir, wake_tx);
    let existing = match &opts.baseline {
        Some(files) => files.clone(),
        None => list(&opts.dir).await?,
    };
    let mut detector = Detector::new(opts.expected.clone(), opts.settle, &existing);
    let mut session = Session {
        opts,
        commands,
        on_event,
    };
    session.emit(ImportEvent::Waiting);
    let mut last_downloading: Option<Seen> = None;
    let mut read_failures = 0;
    loop {
        let listing = list(&opts.dir).await?;
        let seen = detector.observe(&listing, Instant::now());
        if seen.downloading != last_downloading {
            if let Some(d) = &seen.downloading {
                session.emit(ImportEvent::Downloading {
                    name: d.name.clone(),
                    size: d.size,
                });
            }
            last_downloading = seen.downloading;
        }
        for file in seen.ready {
            // The file may vanish between listing and checking, as when a
            // browser renames it again; it is picked up on the next pass.
            match session.check_chain(opts.dir.join(&file.name), false).await {
                Ok(Some(found)) => return Ok(found),
                Ok(None) => {}
                Err(e @ ImportError::Io { .. }) => {
                    read_failures += 1;
                    if read_failures >= MAX_READ_FAILURES {
                        return Err(e);
                    }
                    detector.retry(&file);
                }
                Err(e) => return Err(e),
            }
        }
        tokio::select! {
            cmd = session.commands.recv() => match cmd {
                Some(Command::ChooseFile(path)) => {
                    if let Some(found) = session.check_chain(path, true).await? {
                        return Ok(found);
                    }
                }
                Some(Command::Confirm(_)) => {}
                Some(Command::Cancel) | None => return Err(ImportError::Cancelled),
            },
            Some(()) = wake_rx.recv() => {
                // Browsers write in many small steps; drain the burst.
                while wake_rx.try_recv().is_ok() {}
            }
            () = tokio::time::sleep(opts.poll) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTLE: Duration = Duration::from_secs(2);

    #[test]
    fn interrupted_watch_restores_only_matching_job_candidates() {
        let dir = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut opts = ImportOptions::new(
            dir.path(),
            Expected {
                name: "target.zip".into(),
                size: None,
                sha256: None,
                pattern: None,
            },
        );
        std::fs::write(dir.path().join("target.zip"), b"existing").unwrap();
        let (_, resumed) = Checkpoint::open(root.path(), "job1", &mut opts).unwrap();
        assert!(!resumed);
        std::fs::write(dir.path().join("target (1).zip"), b"new").unwrap();
        let (_, resumed) = Checkpoint::open(root.path(), "job2", &mut opts).unwrap();
        assert!(!resumed);
        assert_eq!(opts.baseline.as_ref().unwrap().len(), 2);
        let (checkpoint, resumed) = Checkpoint::open(root.path(), "job1", &mut opts).unwrap();
        assert!(resumed);
        assert_eq!(opts.baseline.as_ref().unwrap()[0].name, "target.zip");
        assert_eq!(opts.baseline.as_ref().unwrap().len(), 1);
        assert!(
            !std::fs::read_to_string(&checkpoint.0)
                .unwrap()
                .contains("target")
        );
        checkpoint.finish();
        assert!(!Checkpoint::open(root.path(), "job1", &mut opts).unwrap().1);
    }

    fn seen(name: &str, size: u64, t: u64) -> Seen {
        Seen {
            name: name.into(),
            size,
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(t)),
        }
    }

    fn expected(size: Option<u64>) -> Expected {
        Expected {
            name: "fw.zip".into(),
            size,
            sha256: None,
            pattern: None,
        }
    }

    #[test]
    fn a_pattern_matches_names_that_change_per_download() {
        let mut d = Detector::new(
            Expected {
                name: "MMI3G-Toolkit.zip".into(),
                size: None,
                sha256: None,
                pattern: Some("MMI3G-Toolkit-*.zip".into()),
            },
            SETTLE,
            &[],
        );
        let t0 = Instant::now();
        let seen = |name: &str| Seen {
            name: name.into(),
            size: 10,
            modified: Some(SystemTime::UNIX_EPOCH),
        };
        let listing = [seen("MMI3G-Toolkit-2026-12-11.zip"), seen("other.zip")];
        d.observe(&listing, t0);
        let o = d.observe(&listing, t0 + SETTLE + Duration::from_millis(1));
        assert_eq!(names(&o.ready), ["MMI3G-Toolkit-2026-12-11.zip"]);
    }

    fn names(list: &[Seen]) -> Vec<&str> {
        list.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn temporary_names() {
        for name in [
            "fw.zip.crdownload",
            "Unconfirmed 123456.crdownload",
            "fw.zip.part",
            "fw.zip.download",
            "fw.zip.PARTIAL",
            ".com.google.Chrome.a1B2c3",
            "x.tmp",
        ] {
            assert!(is_temporary(name), "{name}");
        }
        assert!(!is_temporary("fw.zip"));
        assert!(!is_temporary("partition.img"));
        assert_eq!(temp_target("FW.zip.part").as_deref(), Some("fw.zip"));
        assert_eq!(temp_target(".part"), None);
    }

    #[test]
    fn copy_numbers_match() {
        assert!(name_matches("fw.zip", "FW.ZIP"));
        assert!(name_matches("fw.zip", "fw (1).zip"));
        assert!(name_matches("fw.zip", "fw(2).zip"));
        assert!(name_matches("fw.zip", "fw-3.zip"));
        assert!(name_matches("fw.7z.001", "fw.7z (1).001"));
        assert!(name_matches("README", "README (1)"));
        assert!(!name_matches("fw.zip", "fw.7z"));
        assert!(!name_matches("fw.zip", "fw2.zip"));
        assert!(!name_matches("fw.zip", "fw (x).zip"));
        assert!(!name_matches("fw.zip", "other.zip"));
    }

    #[test]
    fn chrome_download_is_ready_after_rename_and_settle() {
        let t0 = Instant::now();
        let mut d = Detector::new(expected(Some(100)), SETTLE, &[]);
        let o = d.observe(&[seen("Unconfirmed 1.crdownload", 10, 1)], t0);
        assert_eq!(o.downloading.unwrap().size, 10);
        assert!(o.ready.is_empty());
        let o = d.observe(&[seen("fw.zip.crdownload", 100, 2)], t0 + SETTLE);
        assert!(o.ready.is_empty());
        let final_file = seen("fw.zip", 100, 3);
        let o = d.observe(std::slice::from_ref(&final_file), t0 + 2 * SETTLE);
        assert!(o.ready.is_empty(), "not settled yet");
        assert_eq!(o.downloading, None);
        let o = d.observe(std::slice::from_ref(&final_file), t0 + 3 * SETTLE);
        assert_eq!(names(&o.ready), ["fw.zip"]);
        let o = d.observe(&[final_file], t0 + 4 * SETTLE);
        assert!(o.ready.is_empty(), "reported once");
    }

    #[test]
    fn growing_file_restarts_the_settle_time() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut d = Detector::new(expected(None), SETTLE, &[]);
        assert!(d.observe(&[seen("fw.zip", 50, 1)], ms(0)).ready.is_empty());
        assert!(
            d.observe(&[seen("fw.zip", 80, 2)], ms(1900))
                .ready
                .is_empty()
        );
        assert!(
            d.observe(&[seen("fw.zip", 80, 2)], ms(3000))
                .ready
                .is_empty()
        );
        assert_eq!(
            names(&d.observe(&[seen("fw.zip", 80, 2)], ms(3900)).ready),
            ["fw.zip"]
        );
    }

    #[test]
    fn firefox_placeholder_waits_for_the_part_file() {
        let t0 = Instant::now();
        let mut d = Detector::new(expected(None), SETTLE, &[]);
        let busy = [seen("fw.zip", 0, 1), seen("fw.zip.part", 500, 1)];
        d.observe(&busy, t0);
        let o = d.observe(&busy, t0 + 2 * SETTLE);
        assert!(o.ready.is_empty());
        assert_eq!(o.downloading.unwrap().name, "fw.zip.part");
        // Firefox fills the placeholder at the end, then drops the .part.
        let done = [seen("fw.zip", 900, 2), seen("fw.zip.part", 900, 2)];
        assert!(d.observe(&done, t0 + 3 * SETTLE).ready.is_empty());
        assert!(d.observe(&done, t0 + 5 * SETTLE).ready.is_empty());
        let done = [seen("fw.zip", 900, 2)];
        d.observe(&done, t0 + 6 * SETTLE);
        assert_eq!(names(&d.observe(&done, t0 + 7 * SETTLE).ready), ["fw.zip"]);
    }

    #[test]
    fn files_present_at_start_are_ignored_unless_they_change() {
        let t0 = Instant::now();
        let old = seen("fw.zip", 100, 1);
        let mut d = Detector::new(expected(Some(100)), SETTLE, std::slice::from_ref(&old));
        d.observe(std::slice::from_ref(&old), t0);
        assert!(
            d.observe(std::slice::from_ref(&old), t0 + 2 * SETTLE)
                .ready
                .is_empty()
        );
        let rewritten = seen("fw.zip", 100, 9);
        d.observe(std::slice::from_ref(&rewritten), t0 + 3 * SETTLE);
        assert_eq!(
            names(&d.observe(&[rewritten], t0 + 4 * SETTLE).ready),
            ["fw.zip"]
        );
    }

    #[test]
    fn the_right_name_with_the_wrong_size_is_reported_after_a_longer_wait() {
        let t0 = Instant::now();
        let listing = [seen("fw.zip", 99, 1), seen("other.zip", 99, 1)];
        let mut d = Detector::new(expected(Some(100)), SETTLE, &[]);
        d.observe(&listing, t0);
        assert!(d.observe(&listing, t0 + 2 * SETTLE).ready.is_empty());
        let late = t0 + WRONG_SIZE_PATIENCE * SETTLE;
        assert_eq!(names(&d.observe(&listing, late).ready), ["fw.zip"]);
        assert!(d.observe(&listing, late + 2 * SETTLE).ready.is_empty());
        d.retry(&listing[0]);
        d.observe(&listing, late + 3 * SETTLE);
        let again = late + (3 + WRONG_SIZE_PATIENCE) * SETTLE;
        assert_eq!(names(&d.observe(&listing, again).ready), ["fw.zip"]);
    }

    #[test]
    fn size_decides_when_known_name_otherwise() {
        let t0 = Instant::now();
        let listing = [
            seen("renamed-by-host.bin", 100, 1),
            seen("fw.zip", 99, 1),
            seen("fw (1).zip", 5, 1),
            seen("empty.zip", 0, 1),
        ];
        let mut by_size = Detector::new(expected(Some(100)), SETTLE, &[]);
        by_size.observe(&listing, t0);
        assert_eq!(
            names(&by_size.observe(&listing, t0 + SETTLE).ready),
            ["renamed-by-host.bin"]
        );
        let mut by_name = Detector::new(expected(None), SETTLE, &[]);
        by_name.observe(&listing, t0);
        let mut ready = by_name.observe(&listing, t0 + SETTLE).ready;
        ready.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(names(&ready), ["fw (1).zip", "fw.zip"]);
    }
}
