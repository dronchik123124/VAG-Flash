#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use support::{Reply, Server, serve_file};
use tokio::sync::watch;
use vagflash_fetch::{
    Control, DownloadError, Downloader, Phase, Progress, Request, RetryPolicy, client,
};

fn data(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn fast_retry() -> RetryPolicy {
    RetryPolicy {
        max_retries: 5,
        base_delay: Duration::from_millis(10),
        max_delay: Duration::from_millis(50),
        max_retry_after: Duration::from_secs(5),
    }
}

fn downloader() -> Downloader {
    Downloader::new(client().unwrap(), 2).with_retry(fast_retry())
}

fn request(server: &Server, dir: &Path, expected: Option<&[u8]>) -> Request {
    Request {
        url: server.url("/file.bin"),
        dest: dir.join("file.bin"),
        expected_len: expected.map(|d| d.len() as u64),
        expected_sha256: expected.map(sha),
    }
}

async fn run(dl: &Downloader, req: &Request) -> Result<vagflash_fetch::Completed, DownloadError> {
    let (tx, _rx) = watch::channel(Progress::default());
    dl.download(req, &Control::new(), &tx).await
}

fn leftovers(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".part"))
        .collect()
}

#[tokio::test]
async fn downloads_and_verifies() {
    let body = data(300_000, 1);
    let served = body.clone();
    let server = Server::start(move |req, _| serve_file(req, &served, "\"v1\"", true)).await;
    let dir = tempfile::tempdir().unwrap();
    let req = request(&server, dir.path(), Some(&body));
    let (tx, rx) = watch::channel(Progress::default());
    let done = downloader()
        .download(&req, &Control::new(), &tx)
        .await
        .unwrap();
    assert_eq!(done.sha256, sha(&body));
    assert_eq!(done.len, body.len() as u64);
    assert_eq!(std::fs::read(&req.dest).unwrap(), body);
    assert!(leftovers(dir.path()).is_empty());
    assert_eq!(rx.borrow().phase, Phase::Done);
    assert_eq!(server.hits(), 1);
}

#[tokio::test]
async fn resumes_after_a_dropped_connection() {
    let body = data(500_000, 2);
    let served = body.clone();
    let server = Server::start(move |req, n| {
        let reply = serve_file(req, &served, "\"v1\"", true);
        if n == 0 { reply.cut(200_000) } else { reply }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let req = request(&server, dir.path(), Some(&body));
    let done = run(&downloader(), &req).await.unwrap();
    assert_eq!(done.sha256, sha(&body));
    assert_eq!(std::fs::read(&req.dest).unwrap(), body);

    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].header("range"), None);
    let range = requests[1].header("range").unwrap();
    let start: u64 = range[6..range.len() - 1].parse().unwrap();
    assert!(start > 0 && start <= 200_000, "{range}");
    assert_eq!(requests[1].header("if-range"), Some("\"v1\""));
}

#[tokio::test]
async fn resumes_a_part_file_left_by_an_earlier_run() {
    let body = data(400_000, 3);
    let served = body.clone();
    let server = Server::start(move |req, _| serve_file(req, &served, "\"v1\"", true)).await;
    let dir = tempfile::tempdir().unwrap();
    let req = request(&server, dir.path(), None);
    std::fs::write(dir.path().join("file.bin.part"), &body[..150_000]).unwrap();
    std::fs::write(
        dir.path().join("file.bin.part.json"),
        serde_json::json!({
            "url": req.url, "etag": "\"v1\"", "last_modified": null, "total": body.len()
        })
        .to_string(),
    )
    .unwrap();
    let done = run(&downloader(), &req).await.unwrap();
    // Re-hashing the existing bytes gives the hash of the whole file.
    assert_eq!(done.sha256, sha(&body));
    assert_eq!(server.requests()[0].header("range"), Some("bytes=150000-"));
    assert_eq!(server.hits(), 1);
}

#[tokio::test]
async fn server_without_range_support_restarts_from_zero() {
    let body = data(300_000, 4);
    let served = body.clone();
    let server = Server::start(move |req, n| {
        let reply = serve_file(req, &served, "\"v1\"", false);
        if n == 0 { reply.cut(100_000) } else { reply }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let req = request(&server, dir.path(), Some(&body));
    let done = run(&downloader(), &req).await.unwrap();
    assert_eq!(done.sha256, sha(&body));
    assert_eq!(std::fs::read(&req.dest).unwrap(), body);
    assert!(server.requests()[1].header("range").is_some());
    assert_eq!(server.hits(), 2);
}

#[tokio::test]
async fn changed_etag_downloads_the_new_file_whole() {
    let old = data(300_000, 5);
    let new = data(320_000, 6);
    let (old_s, new_s) = (old.clone(), new.clone());
    let server = Server::start(move |req, n| {
        if n == 0 {
            serve_file(req, &old_s, "\"old\"", true).cut(120_000)
        } else {
            serve_file(req, &new_s, "\"new\"", true)
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let req = request(&server, dir.path(), None);
    let done = run(&downloader(), &req).await.unwrap();
    assert_eq!(std::fs::read(&req.dest).unwrap(), new);
    assert_eq!(done.sha256, sha(&new));
    assert_eq!(server.requests()[1].header("if-range"), Some("\"old\""));
}

#[tokio::test]
async fn range_reply_for_another_file_is_not_spliced() {
    // A broken server that ignores If-Range and answers 206 for the new file.
    let old = data(300_000, 7);
    let new = data(300_000, 8);
    let (old_s, new_s) = (old.clone(), new.clone());
    let server = Server::start(move |req, n| match n {
        0 => serve_file(req, &old_s, "\"old\"", true).cut(100_000),
        _ => {
            let mut req = req.clone();
            req.headers.remove("if-range");
            serve_file(&req, &new_s, "\"new\"", true)
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let req = request(&server, dir.path(), None);
    let done = run(&downloader(), &req).await.unwrap();
    assert_eq!(std::fs::read(&req.dest).unwrap(), new);
    assert_eq!(done.sha256, sha(&new));
    // Only the ETag changed, so the third request must restart.
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[2].header("range"), None);
}

#[tokio::test]
async fn wrong_length_is_refused_and_cleaned_up() {
    let body = data(100_000, 9);
    let served = body.clone();
    let server = Server::start(move |req, _| serve_file(req, &served, "\"v1\"", true)).await;
    let dir = tempfile::tempdir().unwrap();
    let mut req = request(&server, dir.path(), Some(&body));
    req.expected_len = Some(body.len() as u64 + 1);
    let err = run(&downloader(), &req).await.unwrap_err();
    assert!(
        matches!(err, DownloadError::LengthMismatch { expected, actual }
            if expected == 100_001 && actual == 100_000),
        "{err:?}"
    );
    assert!(leftovers(dir.path()).is_empty());
    assert!(!req.dest.exists());
    assert_eq!(server.hits(), 1);
}

#[tokio::test]
async fn short_body_is_retried_until_the_limit() {
    let server = Server::start(|_, _| Reply {
        body: vec![0; 1000],
        declared_len: Some(5000),
        ..Reply::status(200).header("etag", "\"v1\"")
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let req = request(&server, dir.path(), None);
    let err = run(&downloader(), &req).await.unwrap_err();
    assert!(
        matches!(err, DownloadError::RetriesExhausted { .. }),
        "{err:?}"
    );
    // The first attempt made progress, so the count started again once.
    assert!(server.hits() >= 6, "{}", server.hits());
}

#[tokio::test]
async fn honours_retry_after_on_429() {
    let body = data(50_000, 10);
    let served = body.clone();
    let server = Server::start(move |req, n| {
        if n == 0 {
            Reply::status(429).header("retry-after", "1")
        } else {
            serve_file(req, &served, "\"v1\"", true)
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let req = request(&server, dir.path(), Some(&body));
    let (tx, mut rx) = watch::channel(Progress::default());
    let watcher = tokio::spawn(async move {
        let mut seen = Vec::new();
        while rx.changed().await.is_ok() {
            seen.push(rx.borrow().phase);
        }
        seen
    });
    let start = Instant::now();
    downloader()
        .download(&req, &Control::new(), &tx)
        .await
        .unwrap();
    assert!(start.elapsed() >= Duration::from_secs(1));
    drop(tx);
    let phases = watcher.await.unwrap();
    assert!(phases.contains(&Phase::Retrying {
        attempt: 1,
        delay_ms: 1000
    }));
    assert_eq!(server.hits(), 2);
}

#[tokio::test]
async fn too_long_retry_after_gives_up() {
    let server = Server::start(|_, _| Reply::status(429).header("retry-after", "3600")).await;
    let dir = tempfile::tempdir().unwrap();
    let req = request(&server, dir.path(), None);
    let err = run(&downloader(), &req).await.unwrap_err();
    assert!(
        matches!(err, DownloadError::RateLimited { seconds: 3600, .. }),
        "{err:?}"
    );
    assert_eq!(server.hits(), 1);
}

#[tokio::test]
async fn range_not_satisfiable_means_complete() {
    let body = data(200_000, 11);
    let served = body.clone();
    let server = Server::start(move |req, _| serve_file(req, &served, "\"v1\"", true)).await;
    let dir = tempfile::tempdir().unwrap();
    let req = request(&server, dir.path(), Some(&body));
    std::fs::write(dir.path().join("file.bin.part"), &body).unwrap();
    std::fs::write(
        dir.path().join("file.bin.part.json"),
        serde_json::json!({ "url": req.url, "etag": "\"v1\"", "total": body.len() }).to_string(),
    )
    .unwrap();
    let done = run(&downloader(), &req).await.unwrap();
    assert_eq!(done.sha256, sha(&body));
    assert_eq!(std::fs::read(&req.dest).unwrap(), body);
    assert!(leftovers(dir.path()).is_empty());
    assert_eq!(server.hits(), 1);
}

#[tokio::test]
async fn hash_mismatch_deletes_the_file() {
    let body = data(10_000, 12);
    let served = body.clone();
    let server = Server::start(move |req, _| serve_file(req, &served, "\"v1\"", true)).await;
    let dir = tempfile::tempdir().unwrap();
    let mut req = request(&server, dir.path(), Some(&body));
    req.expected_sha256 = Some(sha(b"something else"));
    let err = run(&downloader(), &req).await.unwrap_err();
    assert!(matches!(err, DownloadError::HashMismatch { .. }), "{err:?}");
    assert!(leftovers(dir.path()).is_empty());
    assert!(!req.dest.exists());
}

#[tokio::test]
async fn client_errors_are_not_retried() {
    for code in [401, 403, 404, 405] {
        let server = Server::start(move |_, _| Reply::status(code)).await;
        let dir = tempfile::tempdir().unwrap();
        let err = run(&downloader(), &request(&server, dir.path(), None))
            .await
            .unwrap_err();
        assert!(
            matches!(err, DownloadError::Status { status, .. } if status==code),
            "{err:?}"
        );
        assert_eq!(server.hits(), 1);
    }
}

#[tokio::test]
async fn server_errors_are_retried_five_times() {
    for code in [500, 503, 530] {
        let server = Server::start(move |_, _| Reply::status(code)).await;
        let dir = tempfile::tempdir().unwrap();
        let err = run(&downloader(), &request(&server, dir.path(), None))
            .await
            .unwrap_err();
        assert!(
            matches!(err, DownloadError::RetriesExhausted { attempts: 6, .. }),
            "{err:?}"
        );
        assert_eq!(server.hits(), 6);
    }
}

fn slow(req: &support::Req, body: &[u8]) -> Reply {
    Reply {
        chunk_delay: Some(Duration::from_millis(40)),
        ..serve_file(req, body, "\"v1\"", true)
    }
}

async fn wait_for(rx: &mut watch::Receiver<Progress>, f: impl Fn(&Progress) -> bool) {
    tokio::time::timeout(Duration::from_secs(10), rx.wait_for(|p| f(p)))
        .await
        .expect("timed out")
        .unwrap();
}

#[tokio::test]
async fn pause_and_resume() {
    let body = data(400_000, 13);
    let served = body.clone();
    let server = Server::start(move |req, _| slow(req, &served)).await;
    let dir = tempfile::tempdir().unwrap();
    let req = request(&server, dir.path(), Some(&body));
    let control = Control::new();
    let (tx, mut rx) = watch::channel(Progress::default());
    let dl = downloader();
    let task = {
        let (control, req) = (control.clone(), req.clone());
        tokio::spawn(async move { dl.download(&req, &control, &tx).await })
    };
    wait_for(&mut rx, |p| p.done > 0).await;
    control.pause();
    wait_for(&mut rx, |p| p.phase == Phase::Paused).await;
    let paused_at = rx.borrow().done;
    assert!(paused_at < body.len() as u64);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(rx.borrow().done, paused_at);
    assert_eq!(server.hits(), 1);

    control.resume();
    let done = task.await.unwrap().unwrap();
    assert_eq!(done.sha256, sha(&body));
    assert_eq!(
        server.requests()[1].header("range"),
        Some(format!("bytes={paused_at}-").as_str())
    );
}

#[tokio::test]
async fn cancel_removes_the_partial_file() {
    let body = data(400_000, 14);
    let served = body.clone();
    let server = Server::start(move |req, _| slow(req, &served)).await;
    let dir = tempfile::tempdir().unwrap();
    let req = request(&server, dir.path(), None);
    let control = Control::new();
    let (tx, mut rx) = watch::channel(Progress::default());
    let dl = downloader();
    let task = {
        let (control, req) = (control.clone(), req.clone());
        tokio::spawn(async move { dl.download(&req, &control, &tx).await })
    };
    wait_for(&mut rx, |p| p.done > 0).await;
    control.cancel();
    // Resume after cancel must not bring it back.
    control.resume();
    let err = task.await.unwrap().unwrap_err();
    assert!(matches!(err, DownloadError::Cancelled), "{err:?}");
    assert!(leftovers(dir.path()).is_empty());
    assert!(!req.dest.exists());
}

#[tokio::test]
async fn concurrency_is_limited() {
    let body = Arc::new(data(150_000, 15));
    let served = body.clone();
    let server = Server::start(move |req, _| slow(req, &served)).await;
    let dir = tempfile::tempdir().unwrap();
    let dl = Downloader::new(client().unwrap(), 2).with_retry(fast_retry());
    let tasks: Vec<_> = (0..4)
        .map(|i| {
            let dl = dl.clone();
            let req = Request {
                url: server.url(&format!("/f{i}")),
                dest: dir.path().join(format!("f{i}")),
                expected_len: None,
                expected_sha256: None,
            };
            tokio::spawn(async move {
                let (tx, _rx) = watch::channel(Progress::default());
                dl.download(&req, &Control::new(), &tx).await
            })
        })
        .collect();
    for task in tasks {
        assert_eq!(task.await.unwrap().unwrap().sha256, sha(&body));
    }
    assert_eq!(server.hits(), 4);
    assert_eq!(server.max_in_flight(), 2);
}

#[tokio::test]
async fn bandwidth_limit_slows_the_transfer() {
    let body = data(150_000, 16);
    let served = body.clone();
    let server = Server::start(move |req, _| serve_file(req, &served, "\"v1\"", true)).await;
    let dir = tempfile::tempdir().unwrap();
    let dl = downloader();
    dl.limiter().set_rate(Some(100_000));
    let start = Instant::now();
    run(&dl, &request(&server, dir.path(), Some(&body)))
        .await
        .unwrap();
    // 100 kB burst, then 50 kB at 100 kB/s.
    assert!(
        start.elapsed() >= Duration::from_millis(450),
        "{:?}",
        start.elapsed()
    );
}
