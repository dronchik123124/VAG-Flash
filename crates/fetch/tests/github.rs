// allow-unwrap-in-tests does not cover helper functions in integration tests.
#![allow(clippy::unwrap_used)]

mod support;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use support::{Reply, Server};
use vagflash_catalog::types::ToolboxAsset;
use vagflash_fetch::github::{Github, GithubError, Repo, release_by_tag, resolve_asset};

const LATEST: &str = include_str!("fixtures/github/latest.json");
const RELEASES: &str = include_str!("fixtures/github/releases.json");
const RATE_LIMITED: &str = include_str!("fixtures/github/rate_limited.json");
const ETAG: &str = "W/\"0123abcd\"";

fn json(body: &str) -> Reply {
    Reply {
        body: body.as_bytes().to_vec(),
        ..Reply::status(200)
            .header("content-type", "application/json; charset=utf-8")
            .header("etag", ETAG)
            .header("x-ratelimit-limit", 60)
            .header("x-ratelimit-remaining", 59)
    }
}

fn repo() -> Repo {
    Repo::parse("https://github.com/example-owner/example-toolbox").unwrap()
}

fn client(server: &Server, dir: &std::path::Path) -> Github {
    Github::new(vagflash_fetch::client().unwrap(), dir).with_base(server.url(""))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[tokio::test]
async fn latest_release_is_requested_and_parsed() {
    let server = Server::start(|_, _| json(LATEST)).await;
    let dir = tempfile::tempdir().unwrap();
    let release = client(&server, dir.path())
        .latest_release(&repo())
        .await
        .unwrap();
    assert_eq!(release.tag_name, "v2.0");
    assert_eq!(release.assets.len(), 2);
    let req = &server.requests()[0];
    assert_eq!(
        req.path,
        "/repos/example-owner/example-toolbox/releases/latest"
    );
    assert_eq!(req.header("accept"), Some("application/vnd.github+json"));
    assert_eq!(req.header("x-github-api-version"), Some("2022-11-28"));
    assert!(req.header("authorization").is_none());
    assert!(req.header("user-agent").is_some());

    let asset = resolve_asset(
        &repo(),
        &release,
        &ToolboxAsset::ReleaseAsset("Example_Toolbox-*.zip".into()),
    )
    .unwrap();
    assert_eq!(asset.name, "Example_Toolbox-v2.0.zip");
    assert_eq!(asset.size, Some(598_911));
    assert_eq!(asset.sha256, Some("1".repeat(64)));
    assert!(
        asset
            .url
            .ends_with("/releases/download/v2.0/Example_Toolbox-v2.0.zip")
    );
}

#[tokio::test]
async fn fresh_cache_answers_without_a_request() {
    let server = Server::start(|_, _| json(LATEST)).await;
    let dir = tempfile::tempdir().unwrap();
    let github = client(&server, dir.path());
    github.latest_release(&repo()).await.unwrap();
    github.latest_release(&repo()).await.unwrap();
    // A new client on the same folder, as after an app restart.
    client(&server, dir.path())
        .latest_release(&repo())
        .await
        .unwrap();
    assert_eq!(server.hits(), 1);
}

#[tokio::test]
async fn stale_cache_is_revalidated_with_the_etag() {
    let server = Server::start(|req, n| {
        if n > 0 && req.header("if-none-match") == Some(ETAG) {
            Reply::status(304).header("etag", ETAG)
        } else {
            json(LATEST)
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let github = client(&server, dir.path()).with_ttl(Duration::ZERO);
    let first = github.latest_release(&repo()).await.unwrap();
    let second = github.latest_release(&repo()).await.unwrap();
    assert_eq!(first, second);
    assert_eq!(server.hits(), 2);
    assert_eq!(server.requests()[1].header("if-none-match"), Some(ETAG));
}

#[tokio::test]
async fn changed_release_replaces_the_cache() {
    let newer = LATEST.replace("v2.0", "v2.2");
    let server = Server::start(move |_, n| {
        if n == 0 {
            json(LATEST)
        } else {
            json(&newer).header("etag", "\"changed\"")
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let stale = client(&server, dir.path()).with_ttl(Duration::ZERO);
    assert_eq!(
        stale.latest_release(&repo()).await.unwrap().tag_name,
        "v2.0"
    );
    assert_eq!(
        stale.latest_release(&repo()).await.unwrap().tag_name,
        "v2.2"
    );
    // The fresh entry is now served from disk.
    let fresh = client(&server, dir.path());
    assert_eq!(
        fresh.latest_release(&repo()).await.unwrap().tag_name,
        "v2.2"
    );
    assert_eq!(server.hits(), 2);
}

#[tokio::test]
async fn primary_rate_limit_reports_the_reset_time() {
    let reset = now() + 1800;
    let server = Server::start(move |_, _| Reply {
        body: RATE_LIMITED.as_bytes().to_vec(),
        ..Reply::status(403)
            .header("x-ratelimit-limit", 60)
            .header("x-ratelimit-remaining", 0)
            .header("x-ratelimit-reset", reset)
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let err = client(&server, dir.path())
        .latest_release(&repo())
        .await
        .unwrap_err();
    assert!(
        matches!(err, GithubError::RateLimited { reset: r } if r == reset),
        "{err:?}"
    );
    assert_eq!(err.code(), "github_rate_limited");
    // Nothing was cached, so the next call asks again.
    assert!(
        client(&server, dir.path())
            .latest_release(&repo())
            .await
            .is_err()
    );
    assert_eq!(server.hits(), 2);
}

#[tokio::test]
async fn secondary_rate_limit_uses_retry_after() {
    let server = Server::start(|_, _| Reply::status(429).header("retry-after", 60)).await;
    let dir = tempfile::tempdir().unwrap();
    let before = now();
    let err = client(&server, dir.path())
        .releases(&repo())
        .await
        .unwrap_err();
    let GithubError::RateLimited { reset } = err else {
        panic!("{err:?}");
    };
    assert!((before + 60..=now() + 60).contains(&reset));
}

#[tokio::test]
async fn other_403_is_a_plain_status_error() {
    let server = Server::start(|_, _| Reply::status(403)).await;
    let dir = tempfile::tempdir().unwrap();
    let err = client(&server, dir.path())
        .latest_release(&repo())
        .await
        .unwrap_err();
    assert!(
        matches!(err, GithubError::Status { status: 403, .. }),
        "{err:?}"
    );
}

#[tokio::test]
async fn repository_without_releases() {
    let server = Server::start(|_, _| Reply {
        body: br#"{"message":"Not Found","status":"404"}"#.to_vec(),
        ..Reply::status(404)
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let err = client(&server, dir.path())
        .latest_release(&repo())
        .await
        .unwrap_err();
    assert!(matches!(err, GithubError::NoRelease(_)), "{err:?}");
}

#[tokio::test]
async fn release_list_skips_drafts() {
    let server = Server::start(|_, _| json(RELEASES)).await;
    let dir = tempfile::tempdir().unwrap();
    let releases = client(&server, dir.path()).releases(&repo()).await.unwrap();
    assert_eq!(
        server.requests()[0].path,
        "/repos/example-owner/example-toolbox/releases?per_page=30"
    );
    let tags: Vec<_> = releases.iter().map(|r| r.tag_name.as_str()).collect();
    assert_eq!(tags, ["v2.1-beta", "v2.0", "v1.0"]);
    assert!(releases[0].prerelease);
    let pinned = release_by_tag(&releases, "v1.0").unwrap();
    let asset =
        resolve_asset(&repo(), pinned, &ToolboxAsset::ReleaseAsset("*.zip".into())).unwrap();
    assert_eq!(asset.sha256, None);
    assert!(release_by_tag(&releases, "v3.0").is_none());
    let source = resolve_asset(&repo(), &releases[0], &ToolboxAsset::SourceArchive).unwrap();
    assert_eq!(source.name, "example-toolbox-v2.1-beta.zip");
    assert_eq!(
        source.url,
        "https://api.github.com/repos/example-owner/example-toolbox/zipball/v2.1-beta"
    );
}

#[tokio::test]
async fn broken_body_is_not_cached() {
    let server = Server::start(|_, n| {
        if n == 0 {
            json("{not json")
        } else {
            json(LATEST)
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let github = client(&server, dir.path());
    let err = github.latest_release(&repo()).await.unwrap_err();
    assert!(matches!(err, GithubError::Decode(_)), "{err:?}");
    assert_eq!(
        github.latest_release(&repo()).await.unwrap().tag_name,
        "v2.0"
    );
}
