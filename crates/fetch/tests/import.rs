//! A temp folder stands in for Downloads; tasks write into it the way
//! browsers do.

// allow-unwrap-in-tests does not cover helper functions in integration tests.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use vagflash_fetch::import::{
    Command, Expected, Found, ImportError, ImportEvent, ImportOptions, Rejection, wait_for_download,
};

const DATA_LEN: usize = 300_000;

fn data(seed: u8) -> Vec<u8> {
    (0..DATA_LEN)
        .map(|i| (i as u32).wrapping_mul(2_654_435_761).to_le_bytes()[1] ^ seed)
        .collect()
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn options(dir: &Path, size: Option<u64>, sha256: Option<String>) -> ImportOptions {
    ImportOptions {
        settle: Duration::from_millis(150),
        poll: Duration::from_millis(40),
        ..ImportOptions::new(
            dir,
            Expected {
                name: "fw.zip".into(),
                size,
                sha256,
                pattern: None,
            },
        )
    }
}

type Events = Arc<Mutex<Vec<ImportEvent>>>;

/// Runs the import in the background; returns its handle, the command
/// sender and the recorded events.
fn start(
    opts: ImportOptions,
) -> (
    tokio::task::JoinHandle<Result<Found, ImportError>>,
    mpsc::Sender<Command>,
    Events,
) {
    let (tx, mut rx) = mpsc::channel(8);
    let events: Events = Arc::default();
    let log = events.clone();
    let handle = tokio::spawn(async move {
        let mut on_event = move |e: ImportEvent| log.lock().unwrap().push(e);
        wait_for_download(&opts, &mut rx, &mut on_event).await
    });
    (handle, tx, events)
}

async fn sleep(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

/// Writes `bytes` into `path` in a few appends, as a download arrives.
async fn trickle(path: &Path, bytes: &[u8]) {
    use tokio::io::AsyncWriteExt;
    let mut f = tokio::fs::File::create(path).await.unwrap();
    for chunk in bytes.chunks(bytes.len() / 4 + 1) {
        f.write_all(chunk).await.unwrap();
        f.flush().await.unwrap();
        sleep(60).await;
    }
}

async fn wait_for(events: &Events, what: impl Fn(&ImportEvent) -> bool) {
    for _ in 0..200 {
        if events.lock().unwrap().iter().any(&what) {
            return;
        }
        sleep(20).await;
    }
    panic!("event not seen: {:?}", events.lock().unwrap());
}

async fn finish(
    handle: tokio::task::JoinHandle<Result<Found, ImportError>>,
) -> Result<Found, ImportError> {
    tokio::time::timeout(Duration::from_secs(10), handle)
        .await
        .expect("import did not finish")
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn chrome_style_download_is_picked_up() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = data(1);
    let (handle, _tx, events) = start(options(
        dir.path(),
        Some(bytes.len() as u64),
        Some(sha(&bytes)),
    ));
    wait_for(&events, |e| *e == ImportEvent::Waiting).await;
    let part = dir.path().join("fw.zip.crdownload");
    trickle(&part, &bytes).await;
    tokio::fs::rename(&part, dir.path().join("fw.zip"))
        .await
        .unwrap();
    let found = finish(handle).await.unwrap();
    assert_eq!(found.path, dir.path().join("fw.zip"));
    assert!(found.verified);
    assert!(!found.chosen);
    assert_eq!(found.sha256, sha(&bytes));
    let events = events.lock().unwrap();
    assert!(events.iter().any(
        |e| matches!(e, ImportEvent::Downloading { name, .. } if name == "fw.zip.crdownload")
    ));
    assert!(events.iter().any(|e| matches!(
        e,
        ImportEvent::Checking { done, total, .. } if done == total
    )));
}

#[tokio::test(flavor = "multi_thread")]
async fn firefox_style_download_is_picked_up() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = data(2);
    let (handle, _tx, events) = start(options(dir.path(), None, Some(sha(&bytes))));
    wait_for(&events, |e| *e == ImportEvent::Waiting).await;
    let final_path = dir.path().join("fw.zip");
    let part = dir.path().join("fw.zip.part");
    tokio::fs::write(&final_path, b"").await.unwrap();
    trickle(&part, &bytes).await;
    // Long enough to settle if the empty placeholder were mistaken for the file.
    sleep(300).await;
    assert!(!handle.is_finished());
    tokio::fs::rename(&part, &final_path).await.unwrap();
    let found = finish(handle).await.unwrap();
    assert_eq!(found.size, DATA_LEN as u64);
    assert!(found.verified);
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_file_is_rejected_and_watching_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let good = data(3);
    let (handle, _tx, events) = start(options(
        dir.path(),
        Some(good.len() as u64),
        Some(sha(&good)),
    ));
    wait_for(&events, |e| *e == ImportEvent::Waiting).await;
    // Same size, other content: only the hash can tell.
    tokio::fs::write(dir.path().join("fw.zip"), data(4))
        .await
        .unwrap();
    wait_for(&events, |e| {
        matches!(
            e,
            ImportEvent::Rejected {
                reason: Rejection::WrongHash,
                ..
            }
        )
    })
    .await;
    tokio::fs::write(dir.path().join("fw (1).zip"), &good)
        .await
        .unwrap();
    let found = finish(handle).await.unwrap();
    assert_eq!(found.path, dir.path().join("fw (1).zip"));
}

#[tokio::test(flavor = "multi_thread")]
async fn unverified_file_needs_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = data(5);
    let (handle, tx, events) = start(options(dir.path(), Some(bytes.len() as u64), None));
    wait_for(&events, |e| *e == ImportEvent::Waiting).await;
    tokio::fs::write(dir.path().join("fw.zip"), &bytes)
        .await
        .unwrap();
    wait_for(&events, |e| {
        matches!(e, ImportEvent::NeedsConfirmation { .. })
    })
    .await;
    tx.send(Command::Confirm(true)).await.unwrap();
    let found = finish(handle).await.unwrap();
    assert!(!found.verified);
    assert_eq!(found.sha256, sha(&bytes));
}

#[tokio::test(flavor = "multi_thread")]
async fn declined_file_is_not_offered_again() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = data(6);
    let (handle, tx, events) = start(options(dir.path(), None, None));
    wait_for(&events, |e| *e == ImportEvent::Waiting).await;
    tokio::fs::write(dir.path().join("fw.zip"), &bytes)
        .await
        .unwrap();
    wait_for(&events, |e| {
        matches!(e, ImportEvent::NeedsConfirmation { .. })
    })
    .await;
    tx.send(Command::Confirm(false)).await.unwrap();
    wait_for(&events, |e| {
        matches!(
            e,
            ImportEvent::Rejected {
                reason: Rejection::Declined,
                ..
            }
        )
    })
    .await;
    sleep(400).await;
    let asked = events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| matches!(e, ImportEvent::NeedsConfirmation { .. }))
        .count();
    assert_eq!(asked, 1);
    tx.send(Command::Cancel).await.unwrap();
    assert!(matches!(finish(handle).await, Err(ImportError::Cancelled)));
}

#[tokio::test(flavor = "multi_thread")]
async fn manually_chosen_file_is_checked_the_same_way() {
    let downloads = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let good = data(7);
    let wrong_size: PathBuf = elsewhere.path().join("small.zip");
    let right: PathBuf = elsewhere.path().join("renamed.zip");
    std::fs::write(&wrong_size, b"too small").unwrap();
    std::fs::write(&right, &good).unwrap();
    let (handle, tx, events) = start(options(
        downloads.path(),
        Some(good.len() as u64),
        Some(sha(&good)),
    ));
    wait_for(&events, |e| *e == ImportEvent::Waiting).await;
    tx.send(Command::ChooseFile(wrong_size)).await.unwrap();
    wait_for(&events, |e| {
        matches!(
            e,
            ImportEvent::Rejected {
                reason: Rejection::WrongSize { .. },
                ..
            }
        )
    })
    .await;
    tx.send(Command::ChooseFile(right.clone())).await.unwrap();
    let found = finish(handle).await.unwrap();
    assert_eq!(found.path, right);
    assert!(found.verified);
    assert!(found.chosen);
}

#[tokio::test(flavor = "multi_thread")]
async fn files_already_there_are_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = data(8);
    std::fs::write(dir.path().join("fw.zip"), &bytes).unwrap();
    let (handle, tx, events) = start(options(
        dir.path(),
        Some(bytes.len() as u64),
        Some(sha(&bytes)),
    ));
    wait_for(&events, |e| *e == ImportEvent::Waiting).await;
    sleep(400).await;
    assert!(!handle.is_finished());
    tx.send(Command::Cancel).await.unwrap();
    assert!(matches!(finish(handle).await, Err(ImportError::Cancelled)));
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_the_command_channel_cancels() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, tx, events) = start(options(dir.path(), None, None));
    wait_for(&events, |e| *e == ImportEvent::Waiting).await;
    drop(tx);
    assert!(matches!(finish(handle).await, Err(ImportError::Cancelled)));
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_downloads_folder_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _tx, _events) = start(options(&dir.path().join("gone"), None, None));
    assert!(matches!(finish(handle).await, Err(ImportError::Io { .. })));
}

#[tokio::test]
async fn selection_never_scans_downloads_and_rechecks_a_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let ok = dir.path().join("existing.7z");
    let wrong = dir.path().join("other.7z");
    std::fs::write(&ok, b"valid").unwrap();
    std::fs::write(&wrong, b"no").unwrap();
    let opts = options(&dir.path().join("absent"), Some(5), Some(sha(b"valid")));
    let (tx, mut rx) = mpsc::channel(4);
    tx.send(Command::ChooseFile(wrong)).await.unwrap();
    tx.send(Command::ChooseFile(ok.clone())).await.unwrap();
    let mut events = Vec::new();
    let found = vagflash_fetch::import::wait_for_selection(&opts, &mut rx, &mut |e| events.push(e))
        .await
        .unwrap();
    assert!(found.chosen && found.verified);
    assert_eq!(found.path, ok);
    assert!(events.iter().any(|e| matches!(
        e,
        ImportEvent::Rejected {
            reason: Rejection::WrongSize { .. },
            ..
        }
    )));
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupted_browser_download_resumes_only_after_final_rename() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = data(24);
    let opts = || options(dir.path(), None, Some(sha(&bytes)));
    let part = dir.path().join("fw.zip.crdownload");
    let (handle, tx, events) = start(opts());
    wait_for(&events, |e| *e == ImportEvent::Waiting).await;
    std::fs::write(&part, &bytes[..8192]).unwrap();
    wait_for(&events, |e| matches!(e, ImportEvent::Downloading { .. })).await;
    tx.send(Command::Cancel).await.unwrap();
    assert!(matches!(finish(handle).await, Err(ImportError::Cancelled)));
    let (handle, _tx, events) = start(opts());
    wait_for(&events, |e| *e == ImportEvent::Waiting).await;
    std::fs::write(&part, &bytes).unwrap();
    sleep(220).await;
    assert!(!handle.is_finished());
    std::fs::rename(part, dir.path().join("fw.zip")).unwrap();
    assert!(finish(handle).await.unwrap().verified);
}

#[tokio::test]
async fn instant_browser_transfer_after_snapshot_is_not_missed() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = data(3);
    let mut opts = options(dir.path(), Some(bytes.len() as u64), Some(sha(&bytes)));
    opts.baseline = Some(vagflash_fetch::import::list_dir(dir.path()).unwrap());
    let file = dir.path().join("fw (1).zip");
    std::fs::write(&file, bytes).unwrap();
    let (handle, _tx, _events) = start(opts);
    assert_eq!(finish(handle).await.unwrap().path, file);
}

#[test]
fn safari_download_bundle_counts_as_a_transfer_in_progress() {
    use vagflash_fetch::import::{is_temporary, list_dir};
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("fw.7z.download");
    std::fs::create_dir(&bundle).unwrap();
    std::fs::write(bundle.join("fw.7z"), data(5)).unwrap();
    std::fs::write(bundle.join("Info.plist"), b"plist").unwrap();
    std::fs::create_dir(dir.path().join("Some folder")).unwrap();
    std::fs::write(dir.path().join("fw.zip"), b"zip").unwrap();

    let mut listing = list_dir(dir.path()).unwrap();
    listing.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<&str> = listing.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["fw.7z.download", "fw.zip"]);
    assert!(is_temporary(&listing[0].name));
    assert_eq!(listing[0].size, data(5).len() as u64 + 5);
}
