//! Package downloads: resumable HTTP, the package cache, source ordering,
//! browser-assisted import and toolbox releases from GitHub.

pub mod cache;
pub mod download;
pub mod github;
mod http;
pub mod import;
pub mod limiter;
pub mod retry;
pub mod sources;

pub use cache::{
    Cache, CacheError, CacheUsage, Entry, INDEX_FILE, RepairReport, Verification, check_space,
};
pub use download::{
    Completed, Control, DEFAULT_CONCURRENCY, DownloadError, Downloader, Phase, Progress, Request,
    client,
};
pub use limiter::RateLimiter;
pub use retry::RetryPolicy;
pub use sources::{Candidate, FailureLog, SourceOrder, order_sources};

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

pub(crate) fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
