//! Toolbox releases from the GitHub REST API, without a token.
//!
//! Anonymous clients get 60 requests an hour per IP
//! (<https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api>),
//! so every response is kept on disk with its `ETag`, reused without asking
//! for six hours and revalidated with `If-None-Match` after that.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::{StatusCode, header};
use serde::{Deserialize, Serialize};
use vagflash_catalog::types::ToolboxAsset;
use vagflash_core::pattern;

use crate::is_sha256_hex;

pub const API_BASE: &str = "https://api.github.com";
pub const CACHE_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const API_VERSION: &str = "2022-11-28";

#[derive(Debug, thiserror::Error)]
pub enum GithubError {
    #[error("{0} is not a GitHub repository URL")]
    InvalidRepo(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("GitHub answered {status} for {url}")]
    Status { url: String, status: u16 },
    /// `reset` is when the limit lifts, in Unix seconds.
    #[error("GitHub rate limit reached until {reset}")]
    RateLimited { reset: u64 },
    #[error("{0} has no published release")]
    NoRelease(String),
    #[error("release {tag} has no asset matching {pattern}")]
    NoAsset { tag: String, pattern: String },
    #[error("release {tag} has several assets matching {pattern}: {matches:?}")]
    AmbiguousAsset {
        tag: String,
        pattern: String,
        matches: Vec<String>,
    },
    #[error("unexpected response from GitHub: {0}")]
    Decode(String),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl GithubError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidRepo(_) => "github_invalid_repo",
            Self::Network(_) => "github_network",
            Self::Status { .. } => "github_status",
            Self::RateLimited { .. } => "github_rate_limited",
            Self::NoRelease(_) => "github_no_release",
            Self::NoAsset { .. } => "github_no_asset",
            Self::AmbiguousAsset { .. } => "github_ambiguous_asset",
            Self::Decode(_) => "github_decode",
            Self::Io { .. } => "github_io",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    pub owner: String,
    pub name: String,
}

impl Repo {
    /// Accepts `https://github.com/owner/name` (with or without `.git` or a
    /// trailing slash) and `owner/name`.
    pub fn parse(input: &str) -> Result<Self, GithubError> {
        let invalid = || GithubError::InvalidRepo(input.to_owned());
        let rest = input.trim().trim_end_matches('/');
        let rest = ["https://github.com/", "http://github.com/", "github.com/"]
            .iter()
            .find_map(|p| rest.strip_prefix(p))
            .unwrap_or(rest);
        let rest = rest.strip_suffix(".git").unwrap_or(rest);
        let (owner, name) = rest.split_once('/').ok_or_else(invalid)?;
        let valid = |s: &str| {
            !s.is_empty()
                && s != "."
                && s != ".."
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        };
        if !valid(owner) || !valid(name) {
            return Err(invalid());
        }
        Ok(Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub browser_download_url: String,
    #[serde(default)]
    pub content_type: Option<String>,
    /// `sha256:<hex>`; GitHub fills it for assets uploaded since mid-2025, older ones have null.
    #[serde(default)]
    pub digest: Option<String>,
}

impl Asset {
    pub fn sha256(&self) -> Option<String> {
        let hex = self.digest.as_deref()?.strip_prefix("sha256:")?;
        let hex = hex.to_ascii_lowercase();
        is_sha256_hex(&hex).then_some(hex)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub published_at: Option<String>,
    pub html_url: String,
    #[serde(default)]
    pub zipball_url: Option<String>,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

/// What to download for a toolbox release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAsset {
    pub tag: String,
    pub name: String,
    pub url: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
}

/// Picks the file the catalog asks for: the one asset matching the
/// pattern, or the source archive GitHub builds for the tag.
pub fn resolve_asset(
    repo: &Repo,
    release: &Release,
    wanted: &ToolboxAsset,
) -> Result<ResolvedAsset, GithubError> {
    match wanted {
        ToolboxAsset::ReleaseAsset(glob) => {
            let matches: Vec<&Asset> = release
                .assets
                .iter()
                .filter(|a| pattern::matches(glob, &a.name))
                .collect();
            match matches.as_slice() {
                [asset] => Ok(ResolvedAsset {
                    tag: release.tag_name.clone(),
                    name: asset.name.clone(),
                    url: asset.browser_download_url.clone(),
                    size: Some(asset.size),
                    sha256: asset.sha256(),
                }),
                [] => Err(GithubError::NoAsset {
                    tag: release.tag_name.clone(),
                    pattern: glob.clone(),
                }),
                many => Err(GithubError::AmbiguousAsset {
                    tag: release.tag_name.clone(),
                    pattern: glob.clone(),
                    matches: many.iter().map(|a| a.name.clone()).collect(),
                }),
            }
        }
        ToolboxAsset::SourceArchive => {
            let tag = &release.tag_name;
            let url = release
                .zipball_url
                .clone()
                .unwrap_or_else(|| format!("{API_BASE}/repos/{}/zipball/{tag}", repo.slug()));
            // Tags may contain `/`, which cannot appear in a file name.
            let safe_tag: String = tag
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                        c
                    } else {
                        '-'
                    }
                })
                .collect();
            Ok(ResolvedAsset {
                tag: tag.clone(),
                name: format!("{}-{safe_tag}.zip", repo.name),
                url,
                size: None,
                sha256: None,
            })
        }
    }
}

pub fn release_by_tag<'a>(releases: &'a [Release], tag: &str) -> Option<&'a Release> {
    releases.iter().find(|r| r.tag_name == tag && !r.draft)
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedResponse {
    url: String,
    etag: Option<String>,
    /// Unix seconds.
    fetched_at: u64,
    body: String,
}

#[derive(Debug, Clone)]
pub struct Github {
    client: reqwest::Client,
    base: String,
    cache_dir: PathBuf,
    ttl: Duration,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn header_u64(resp: &reqwest::Response, name: &str) -> Option<u64> {
    resp.headers().get(name)?.to_str().ok()?.trim().parse().ok()
}

impl Github {
    /// Responses are cached as JSON files under `cache_dir`.
    pub fn new(client: reqwest::Client, cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            client,
            base: API_BASE.to_owned(),
            cache_dir: cache_dir.into(),
            ttl: CACHE_TTL,
        }
    }

    /// Points at another API host, for tests.
    #[must_use]
    pub fn with_base(mut self, base: impl Into<String>) -> Self {
        self.base = base.into().trim_end_matches('/').to_owned();
        self
    }

    #[must_use]
    pub fn with_ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    /// The newest release that is neither a draft nor a pre-release.
    pub async fn latest_release(&self, repo: &Repo) -> Result<Release, GithubError> {
        let path = format!("/repos/{}/releases/latest", repo.slug());
        match self
            .get(&path, &format!("{}__{}__latest", repo.owner, repo.name))
            .await
        {
            Err(GithubError::Status { status: 404, .. }) => {
                Err(GithubError::NoRelease(repo.slug()))
            }
            Err(e) => Err(e),
            Ok(body) => serde_json::from_str(&body).map_err(|e| GithubError::Decode(e.to_string())),
        }
    }

    /// The first page of releases, newest first, pre-releases included.
    pub async fn releases(&self, repo: &Repo) -> Result<Vec<Release>, GithubError> {
        let path = format!("/repos/{}/releases?per_page=30", repo.slug());
        let body = self
            .get(&path, &format!("{}__{}__releases", repo.owner, repo.name))
            .await?;
        let releases: Vec<Release> =
            serde_json::from_str(&body).map_err(|e| GithubError::Decode(e.to_string()))?;
        Ok(releases.into_iter().filter(|r| !r.draft).collect())
    }

    fn cache_path(&self, key: &str) -> PathBuf {
        self.cache_dir.join(format!("{key}.json"))
    }

    async fn read_cache(&self, path: &Path, url: &str) -> Option<CachedResponse> {
        let bytes = tokio::fs::read(path).await.ok()?;
        let cached: CachedResponse = serde_json::from_slice(&bytes).ok()?;
        (cached.url == url).then_some(cached)
    }

    async fn write_cache(&self, path: &Path, cached: &CachedResponse) -> Result<(), GithubError> {
        let io = |source| GithubError::Io {
            path: path.to_owned(),
            source,
        };
        tokio::fs::create_dir_all(&self.cache_dir)
            .await
            .map_err(io)?;
        let json = serde_json::to_vec(cached).map_err(|e| io(e.into()))?;
        let tmp = path.with_extension("json.tmp");
        tokio::fs::write(&tmp, json).await.map_err(io)?;
        tokio::fs::rename(&tmp, path).await.map_err(io)
    }

    async fn get(&self, path: &str, key: &str) -> Result<String, GithubError> {
        let url = format!("{}{path}", self.base);
        let file = self.cache_path(key);
        let cached = self.read_cache(&file, &url).await;
        let now = unix_now();
        if let Some(c) = &cached
            && now.saturating_sub(c.fetched_at) < self.ttl.as_secs()
        {
            return Ok(c.body.clone());
        }
        let mut req = self
            .client
            .get(&url)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", API_VERSION);
        if let Some(etag) = cached.as_ref().and_then(|c| c.etag.as_deref()) {
            req = req.header(header::IF_NONE_MATCH, etag);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| GithubError::Network(e.without_url().to_string()))?;
        let status = resp.status();
        if status == StatusCode::NOT_MODIFIED
            && let Some(mut c) = cached
        {
            c.fetched_at = now;
            self.write_cache(&file, &c).await?;
            return Ok(c.body);
        }
        if status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS {
            // Primary limits report remaining 0 and a reset time; secondary
            // limits send Retry-After instead.
            let remaining = header_u64(&resp, "x-ratelimit-remaining");
            let reset = header_u64(&resp, "x-ratelimit-reset");
            let retry_after = header_u64(&resp, "retry-after");
            if remaining == Some(0) || retry_after.is_some() {
                let reset = match (reset, retry_after) {
                    (Some(reset), _) if remaining == Some(0) => reset,
                    (_, Some(secs)) => now + secs,
                    (Some(reset), None) => reset,
                    (None, None) => now,
                };
                return Err(GithubError::RateLimited { reset });
            }
        }
        if !status.is_success() {
            return Err(GithubError::Status {
                url,
                status: status.as_u16(),
            });
        }
        let etag = resp
            .headers()
            .get(header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let body = resp
            .text()
            .await
            .map_err(|e| GithubError::Network(e.without_url().to_string()))?;
        // Parse before caching so a broken body is never served from the cache later.
        serde_json::from_str::<serde_json::Value>(&body)
            .map_err(|e| GithubError::Decode(e.to_string()))?;
        self.write_cache(
            &file,
            &CachedResponse {
                url,
                etag,
                fetched_at: now,
                body: body.clone(),
            },
        )
        .await?;
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_forms() {
        let want = Repo {
            owner: "olli991".into(),
            name: "mib-std2-pq-zr-toolbox".into(),
        };
        for input in [
            "https://github.com/olli991/mib-std2-pq-zr-toolbox",
            "https://github.com/olli991/mib-std2-pq-zr-toolbox/",
            "https://github.com/olli991/mib-std2-pq-zr-toolbox.git",
            "olli991/mib-std2-pq-zr-toolbox",
        ] {
            assert_eq!(Repo::parse(input).unwrap(), want, "{input}");
        }
        assert_eq!(
            Repo::parse("https://github.com/Mr-MIBonk/M.I.B._More-Incredible-Bash")
                .unwrap()
                .name,
            "M.I.B._More-Incredible-Bash"
        );
        for bad in [
            "https://gitlab.com/a/b",
            "a",
            "a/b/c",
            "../b",
            "https://github.com/a/b?x=1",
        ] {
            assert!(Repo::parse(bad).is_err(), "{bad}");
        }
    }

    fn release(assets: &[(&str, Option<&str>)]) -> Release {
        Release {
            tag_name: "v1.2".into(),
            name: None,
            draft: false,
            prerelease: false,
            published_at: None,
            html_url: "https://github.com/o/r/releases/tag/v1.2".into(),
            zipball_url: Some("https://api.github.com/repos/o/r/zipball/v1.2".into()),
            assets: assets
                .iter()
                .map(|(name, digest)| Asset {
                    name: (*name).into(),
                    size: 10,
                    browser_download_url: format!(
                        "https://github.com/o/r/releases/download/v1.2/{name}"
                    ),
                    content_type: None,
                    digest: digest.map(str::to_owned),
                })
                .collect(),
        }
    }

    #[test]
    fn asset_by_pattern() {
        let repo = Repo::parse("o/r").unwrap();
        let sha = "a".repeat(64);
        let digest = format!("sha256:{sha}");
        let rel = release(&[("Toolbox-v1.2.zip", Some(&digest)), ("notes.txt", None)]);
        let got = resolve_asset(&repo, &rel, &ToolboxAsset::ReleaseAsset("*.zip".into())).unwrap();
        assert_eq!(got.name, "Toolbox-v1.2.zip");
        assert_eq!(got.sha256, Some(sha));
        assert_eq!(got.size, Some(10));
        assert!(matches!(
            resolve_asset(&repo, &rel, &ToolboxAsset::ReleaseAsset("*.7z".into())),
            Err(GithubError::NoAsset { .. })
        ));
        assert!(matches!(
            resolve_asset(&repo, &rel, &ToolboxAsset::ReleaseAsset("*".into())),
            Err(GithubError::AmbiguousAsset { matches, .. }) if matches.len() == 2
        ));
    }

    #[test]
    fn source_archive() {
        let repo = Repo::parse("o/r").unwrap();
        let mut rel = release(&[]);
        rel.tag_name = "release/2".into();
        let got = resolve_asset(&repo, &rel, &ToolboxAsset::SourceArchive).unwrap();
        assert_eq!(got.name, "r-release-2.zip");
        assert_eq!(got.url, "https://api.github.com/repos/o/r/zipball/v1.2");
        assert_eq!((got.size, got.sha256), (None, None));
    }

    #[test]
    fn digest_must_be_sha256() {
        let mut asset = release(&[("a", Some("sha512:abc"))]).assets.remove(0);
        assert_eq!(asset.sha256(), None);
        asset.digest = Some(format!("sha256:{}", "F".repeat(64)));
        assert_eq!(asset.sha256(), Some("f".repeat(64)));
        asset.digest = Some("sha256:short".into());
        assert_eq!(asset.sha256(), None);
    }
}
