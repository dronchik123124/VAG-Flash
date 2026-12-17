//! Resumable downloads. Bytes go to `<dest>.part`, with `<dest>.part.json`
//! holding what is needed to resume safely; the part file is renamed to
//! `dest` only after its length and hash check out.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use reqwest::{StatusCode, header};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::fs::{self, File, OpenOptions};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Semaphore, watch};
use tokio::time::Instant;

use crate::http::{ContentRange, parse_content_range, parse_retry_after, strong_etag};
use crate::limiter::RateLimiter;
use crate::retry::RetryPolicy;
use crate::{hex, is_sha256_hex};

pub const DEFAULT_CONCURRENCY: usize = 2;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
// A server that keeps changing the file under us is not worth chasing forever.
const MAX_RESTARTS: u32 = 3;

pub fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("VAG-Flash/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        // No total timeout: multi-gigabyte files take hours on slow links.
        .read_timeout(Duration::from_secs(60))
        .build()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    pub dest: PathBuf,
    /// From the catalog. A server reporting another length is refused.
    pub expected_len: Option<u64>,
    /// Lowercase hex, from the catalog.
    pub expected_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completed {
    pub path: PathBuf,
    pub len: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "phase")]
pub enum Phase {
    Queued,
    Connecting,
    Downloading,
    Paused,
    Retrying { attempt: u32, delay_ms: u64 },
    Verifying,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub source_index: usize,
    pub phase: Phase,
    pub done: u64,
    pub total: Option<u64>,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            source_index: 0,
            phase: Phase::Queued,
            done: 0,
            total: None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    #[error("cancelled")]
    Cancelled,
    #[error("{url} answered with HTTP {status}")]
    Status { url: String, status: u16 },
    #[error("{url} asks to wait {seconds} s before retrying")]
    RateLimited { url: String, seconds: u64 },
    #[error("expected {expected} bytes, the server has {actual}")]
    LengthMismatch { expected: u64, actual: u64 },
    #[error("SHA-256 is {actual}, expected {expected}")]
    HashMismatch { expected: String, actual: String },
    #[error("the file kept changing on the server")]
    Unstable,
    #[error("gave up after {attempts} attempts: {last}")]
    RetriesExhausted { attempts: u32, last: String },
    #[error("invalid download request: {0}")]
    InvalidRequest(String),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl DownloadError {
    /// Stable code for the UI's `error.<code>` messages.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Cancelled => "download_cancelled",
            Self::Status { .. } => "download_http_status",
            Self::RateLimited { .. } => "download_rate_limited",
            Self::LengthMismatch { .. } => "download_length_mismatch",
            Self::HashMismatch { .. } => "download_hash_mismatch",
            Self::Unstable => "download_unstable",
            Self::RetriesExhausted { .. } => "download_failed",
            Self::InvalidRequest(_) => "download_invalid_request",
            Self::Io { .. } => "download_io",
        }
    }
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> DownloadError + '_ {
    move |source| DownloadError::Io {
        path: path.to_owned(),
        source,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControlState {
    Run,
    Pause,
    Cancel,
}

/// Pause, resume and cancel for one download. Cloning shares the control.
#[derive(Debug, Clone)]
pub struct Control(Arc<watch::Sender<ControlState>>);

impl Default for Control {
    fn default() -> Self {
        Self(Arc::new(watch::channel(ControlState::Run).0))
    }
}

impl Control {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancelled(&self) -> bool {
        *self.0.borrow() == ControlState::Cancel
    }
    pub fn pause(&self) {
        self.set(ControlState::Pause);
    }

    pub fn resume(&self) {
        self.set(ControlState::Run);
    }

    /// Stops the download and deletes the partial file.
    pub fn cancel(&self) {
        self.0.send_replace(ControlState::Cancel);
    }

    fn set(&self, state: ControlState) {
        // A cancel is final.
        self.0.send_if_modified(|current| {
            if *current == ControlState::Cancel || *current == state {
                return false;
            }
            *current = state;
            true
        });
    }
}

/// Resolves once the control leaves `Run`.
async fn interrupted(rx: &mut watch::Receiver<ControlState>) {
    let _ = rx.wait_for(|s| *s != ControlState::Run).await;
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Sidecar {
    url: String,
    etag: Option<String>,
    last_modified: Option<String>,
    /// Full length the server reported.
    total: Option<u64>,
}

impl Sidecar {
    fn if_range(&self) -> Option<&str> {
        self.etag
            .as_deref()
            .and_then(strong_etag)
            .or(self.last_modified.as_deref())
    }
}

fn with_suffix(dest: &Path, suffix: &str) -> PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

pub fn part_path(dest: &Path) -> PathBuf {
    with_suffix(dest, ".part")
}

fn sidecar_path(dest: &Path) -> PathBuf {
    with_suffix(dest, ".part.json")
}

async fn read_sidecar(path: &Path) -> Option<Sidecar> {
    let bytes = fs::read(path).await.ok()?;
    serde_json::from_slice(&bytes).ok()
}

async fn write_sidecar(path: &Path, sidecar: &Sidecar) -> Result<(), DownloadError> {
    let json = serde_json::to_vec(sidecar).map_err(|e| DownloadError::Io {
        path: path.to_owned(),
        source: e.into(),
    })?;
    fs::write(path, json).await.map_err(io_err(path))
}

async fn remove_if_exists(path: &Path) -> Result<(), DownloadError> {
    match fs::remove_file(path).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io_err(path)(e)),
        _ => Ok(()),
    }
}

async fn discard(dest: &Path) -> Result<(), DownloadError> {
    remove_if_exists(&part_path(dest)).await?;
    remove_if_exists(&sidecar_path(dest)).await
}

async fn hash_prefix(path: &Path, len: u64) -> Result<Sha256, DownloadError> {
    let mut file = File::open(path).await.map_err(io_err(path))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut left = len;
    while left > 0 {
        let want = usize::try_from(left.min(buf.len() as u64)).unwrap_or(buf.len());
        let n = file.read(&mut buf[..want]).await.map_err(io_err(path))?;
        if n == 0 {
            return Err(io_err(path)(std::io::ErrorKind::UnexpectedEof.into()));
        }
        hasher.update(&buf[..n]);
        left -= n as u64;
    }
    Ok(hasher)
}

/// Why an attempt ended without a complete file.
enum Stop {
    /// Paused or cancelled; the outer loop looks at the control.
    Interrupted,
    /// The part file cannot be resumed; start over from zero.
    Restart,
    Retry {
        reason: String,
        retry_after: Option<Duration>,
        progressed: bool,
    },
    Fatal(DownloadError),
}

impl From<DownloadError> for Stop {
    fn from(e: DownloadError) -> Self {
        Self::Fatal(e)
    }
}

struct Finished {
    hasher: Sha256,
    len: u64,
}

struct Reporter<'a> {
    source_index: usize,
    tx: &'a watch::Sender<Progress>,
    last: Option<Instant>,
}

impl Reporter<'_> {
    fn phase(&mut self, phase: Phase, done: u64, total: Option<u64>) {
        self.tx.send_replace(Progress {
            source_index: self.source_index,
            phase,
            done,
            total,
        });
        self.last = Some(Instant::now());
    }

    fn bytes(&mut self, done: u64, total: Option<u64>) {
        if self.last.is_some_and(|t| t.elapsed() < PROGRESS_INTERVAL) {
            return;
        }
        self.phase(Phase::Downloading, done, total);
    }
}

#[derive(Debug, Clone)]
pub struct Downloader {
    client: reqwest::Client,
    slots: Arc<Semaphore>,
    limiter: Arc<RateLimiter>,
    retry: RetryPolicy,
}

impl Downloader {
    /// `concurrency` downloads move bytes at once; the rest wait in `Queued`.
    pub fn new(client: reqwest::Client, concurrency: usize) -> Self {
        Self {
            client,
            slots: Arc::new(Semaphore::new(concurrency.max(1))),
            limiter: Arc::new(RateLimiter::new(None)),
            retry: RetryPolicy::default(),
        }
    }

    #[must_use]
    pub fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// The bandwidth limit shared by every download of this downloader.
    pub fn limiter(&self) -> &RateLimiter {
        &self.limiter
    }

    pub async fn download(
        &self,
        req: &Request,
        control: &Control,
        progress: &watch::Sender<Progress>,
    ) -> Result<Completed, DownloadError> {
        self.download_from(req, control, progress, 0).await
    }
    pub async fn download_from(
        &self,
        req: &Request,
        control: &Control,
        progress: &watch::Sender<Progress>,
        source_index: usize,
    ) -> Result<Completed, DownloadError> {
        if let Some(sha) = &req.expected_sha256
            && !is_sha256_hex(sha)
        {
            return Err(DownloadError::InvalidRequest(format!("bad SHA-256 {sha}")));
        }
        if let Some(parent) = req.dest.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).await.map_err(io_err(parent))?;
        }
        let mut report = Reporter {
            source_index,
            tx: progress,
            last: None,
        };
        let mut rx = control.0.subscribe();
        let mut retries = 0u32;
        let mut restarts = 0u32;
        loop {
            let state = *rx.borrow_and_update();
            match state {
                ControlState::Cancel => {
                    discard(&req.dest).await?;
                    return Err(DownloadError::Cancelled);
                }
                ControlState::Pause => {
                    let p = *progress.borrow();
                    report.phase(Phase::Paused, p.done, p.total);
                    let _ = rx.wait_for(|s| *s != ControlState::Pause).await;
                    continue;
                }
                ControlState::Run => {}
            }
            let permit = tokio::select! {
                permit = self.slots.acquire() => permit,
                () = interrupted(&mut rx) => continue,
            };
            let result = self.attempt(req, &mut rx, &mut report).await;
            drop(permit);
            match result {
                Ok(done) => return self.finish(req, done, &mut report).await,
                Err(Stop::Interrupted) => {}
                Err(Stop::Restart) => {
                    restarts += 1;
                    discard(&req.dest).await?;
                    if restarts > MAX_RESTARTS {
                        return Err(DownloadError::Unstable);
                    }
                }
                Err(Stop::Retry {
                    reason,
                    retry_after,
                    progressed,
                }) => {
                    if progressed {
                        retries = 0;
                    }
                    retries += 1;
                    if retries > self.retry.max_retries {
                        return Err(DownloadError::RetriesExhausted {
                            attempts: retries,
                            last: reason,
                        });
                    }
                    let delay = match retry_after {
                        Some(d) if d > self.retry.max_retry_after => {
                            return Err(DownloadError::RateLimited {
                                url: req.url.clone(),
                                seconds: d.as_secs(),
                            });
                        }
                        Some(d) => d,
                        None => self.retry.backoff(retries),
                    };
                    let p = *progress.borrow();
                    report.phase(
                        Phase::Retrying {
                            attempt: retries,
                            delay_ms: u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
                        },
                        p.done,
                        p.total,
                    );
                    tokio::select! {
                        () = tokio::time::sleep(delay) => {}
                        () = interrupted(&mut rx) => {}
                    }
                }
                Err(Stop::Fatal(e)) => {
                    if matches!(e, DownloadError::LengthMismatch { .. }) {
                        discard(&req.dest).await?;
                    }
                    return Err(e);
                }
            }
        }
    }

    async fn attempt(
        &self,
        req: &Request,
        rx: &mut watch::Receiver<ControlState>,
        report: &mut Reporter<'_>,
    ) -> Result<Finished, Stop> {
        let part = part_path(&req.dest);
        let side = sidecar_path(&req.dest);
        let mut sidecar = read_sidecar(&side)
            .await
            .filter(|s| s.url == req.url)
            .unwrap_or_default();
        let on_disk = fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
        let mut offset = on_disk;
        // Without a validator a changed file would be spliced silently; the
        // catalog hash would still catch that, so resume only with one of them.
        let resumable = sidecar.url == req.url
            && (sidecar.if_range().is_some() || req.expected_sha256.is_some())
            && sidecar.total.is_none_or(|t| offset <= t);
        if !resumable {
            offset = 0;
        }

        let mut request = self.client.get(&req.url);
        if offset > 0 {
            request = request.header(header::RANGE, format!("bytes={offset}-"));
            if let Some(validator) = sidecar.if_range() {
                request = request.header(header::IF_RANGE, validator);
            }
        }
        report.phase(Phase::Connecting, offset, sidecar.total);
        let response = tokio::select! {
            r = request.send() => r,
            () = interrupted(rx) => return Err(Stop::Interrupted),
        };
        let mut response = response.map_err(|e| Stop::Retry {
            reason: e.to_string(),
            retry_after: None,
            progressed: false,
        })?;

        let status = response.status();
        let content_range = response
            .headers()
            .get(header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range);
        let (mut file, mut hasher, total) = match status {
            StatusCode::PARTIAL_CONTENT if offset > 0 => {
                let Some(ContentRange::Bytes { first, total, .. }) = content_range else {
                    return Err(Stop::Restart);
                };
                let total = total.or(sidecar.total);
                if sidecar
                    .etag
                    .as_ref()
                    .zip(header_string(&response, header::ETAG).as_ref())
                    .is_some_and(|(old, new)| old != new)
                    || first != offset
                    || sidecar.total.is_some_and(|t| Some(t) != total)
                    || total.is_some_and(|t| offset >= t)
                {
                    return Err(Stop::Restart);
                }
                check_expected_len(req, total)?;
                let hasher = hash_prefix(&part, offset).await?;
                let file = OpenOptions::new()
                    .append(true)
                    .open(&part)
                    .await
                    .map_err(io_err(&part))?;
                (file, hasher, total)
            }
            StatusCode::OK => {
                offset = 0;
                let total = response.content_length();
                check_expected_len(req, total)?;
                sidecar = Sidecar {
                    url: req.url.clone(),
                    etag: header_string(&response, header::ETAG),
                    last_modified: header_string(&response, header::LAST_MODIFIED),
                    total,
                };
                write_sidecar(&side, &sidecar).await?;
                let file = File::create(&part).await.map_err(io_err(&part))?;
                (file, Sha256::new(), total)
            }
            StatusCode::RANGE_NOT_SATISFIABLE if offset > 0 => {
                // Our range starts at the end: the part file may already be whole.
                let total = match content_range {
                    Some(ContentRange::Unsatisfied { total }) => Some(total),
                    _ => sidecar.total,
                };
                if total != Some(offset) {
                    return Err(Stop::Restart);
                }
                check_expected_len(req, total)?;
                let hasher = hash_prefix(&part, offset).await?;
                return Ok(Finished {
                    hasher,
                    len: offset,
                });
            }
            StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE => {
                let retry_after = response
                    .headers()
                    .get(header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| parse_retry_after(v, SystemTime::now()));
                return Err(Stop::Retry {
                    reason: format!("HTTP {}", status.as_u16()),
                    retry_after,
                    progressed: false,
                });
            }
            s if s == StatusCode::REQUEST_TIMEOUT || s.is_server_error() => {
                return Err(Stop::Retry {
                    reason: format!("HTTP {}", s.as_u16()),
                    retry_after: None,
                    progressed: false,
                });
            }
            // 206 to a request without Range, 416 without one, or another code.
            s if s.is_success() || s == StatusCode::RANGE_NOT_SATISFIABLE => {
                return Err(Stop::Restart);
            }
            s => {
                return Err(Stop::Fatal(DownloadError::Status {
                    url: req.url.clone(),
                    status: s.as_u16(),
                }));
            }
        };

        let mut written = offset;
        report.phase(Phase::Downloading, written, total);
        let body = loop {
            let chunk = tokio::select! {
                c = response.chunk() => c,
                () = interrupted(rx) => break Err(Stop::Interrupted),
            };
            match chunk {
                Ok(Some(bytes)) => {
                    let len = bytes.len() as u64;
                    if total.is_some_and(|t| written + len > t) {
                        break Err(Stop::Restart);
                    }
                    tokio::select! {
                        () = self.limiter.acquire(len) => {}
                        () = interrupted(rx) => break Err(Stop::Interrupted),
                    }
                    file.write_all(&bytes).await.map_err(io_err(&part))?;
                    hasher.update(&bytes);
                    written += len;
                    report.bytes(written, total);
                }
                Ok(None) => break Ok(()),
                Err(e) => {
                    break Err(Stop::Retry {
                        reason: e.to_string(),
                        retry_after: None,
                        progressed: written > on_disk,
                    });
                }
            }
        };
        file.flush().await.map_err(io_err(&part))?;
        file.sync_data().await.map_err(io_err(&part))?;
        drop(file);
        body?;

        match total {
            Some(t) if written < t => Err(Stop::Retry {
                reason: format!("connection closed at {written} of {t} bytes"),
                retry_after: None,
                progressed: written > on_disk,
            }),
            _ => {
                check_expected_len(req, Some(written))?;
                Ok(Finished {
                    hasher,
                    len: written,
                })
            }
        }
    }

    async fn finish(
        &self,
        req: &Request,
        done: Finished,
        report: &mut Reporter<'_>,
    ) -> Result<Completed, DownloadError> {
        report.phase(Phase::Verifying, done.len, Some(done.len));
        let sha256 = hex(&done.hasher.finalize());
        if let Some(expected) = &req.expected_sha256
            && *expected != sha256
        {
            discard(&req.dest).await?;
            return Err(DownloadError::HashMismatch {
                expected: expected.clone(),
                actual: sha256,
            });
        }
        let part = part_path(&req.dest);
        fs::rename(&part, &req.dest)
            .await
            .map_err(io_err(&req.dest))?;
        remove_if_exists(&sidecar_path(&req.dest)).await?;
        report.phase(Phase::Done, done.len, Some(done.len));
        Ok(Completed {
            path: req.dest.clone(),
            len: done.len,
            sha256,
        })
    }
}

fn check_expected_len(req: &Request, actual: Option<u64>) -> Result<(), Stop> {
    match (req.expected_len, actual) {
        (Some(expected), Some(actual)) if expected != actual => {
            Err(Stop::Fatal(DownloadError::LengthMismatch {
                expected,
                actual,
            }))
        }
        _ => Ok(()),
    }
}

fn header_string(response: &reqwest::Response, name: header::HeaderName) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}
