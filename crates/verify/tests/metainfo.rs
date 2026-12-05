// allow-unwrap-in-tests does not cover helper functions in integration tests.
#![allow(clippy::unwrap_used)]

mod support;

use std::fs;
use std::path::Path;

use support::{Package, bytes, corrupt};
use vagflash_core::Train;
use vagflash_verify::metainfo::{
    Check, FileStatus, Metainfo, NameCheck, PayloadError, Unit, Verdict,
};

const BLOCK: u64 = 1024;

/// Three payload styles, several blocks, a whole-file hash and an empty file.
fn build(root: &Path) {
    Package::new(root)
        .header("vendor", "SYNTHETIC")
        .header("variant", "TEST-VARIANT")
        .header("region", "TestRegion")
        .header("release", "MHI2_ER_VWG11_P4364")
        .header("MUVersion", "4364")
        .header("SupportedTrains", "MHI2_ER_VWG11_*")
        .application(
            "Unit\\0\\default",
            "app.bin",
            &bytes(3 * 1024 + 100, 1),
            BLOCK,
        )
        .application("Unit\\1\\default", "whole.bin", &bytes(5000, 2), 0)
        .application("Unit\\2\\default", "empty.bin", &[], BLOCK)
        .file_source(
            "Marker\\version\\0\\default",
            "../../MARKER",
            "Marker/version/MARKER",
            b"marker",
        )
        .dir(
            "Tools\\0\\default",
            &[
                ("a.sh", b"echo a\n".as_slice()),
                ("sub/b.bin", bytes(2500, 3).as_slice()),
            ],
            BLOCK,
        )
        .write();
}

fn read(root: &Path) -> Metainfo {
    Metainfo::read(&root.join("metainfo2.txt")).unwrap()
}

fn status_of<'a>(report: &'a vagflash_verify::VerifyReport, path: &str) -> &'a FileStatus {
    &report
        .files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("{path} not in report: {report:#?}"))
        .status
}

#[test]
fn intact_package_verifies() {
    let dir = tempfile::tempdir().unwrap();
    build(dir.path());
    let info = read(dir.path());
    assert_eq!(info.release(), Some("MHI2_ER_VWG11_P4364"));
    assert_eq!(info.mu_version(), Some("4364"));
    assert_eq!(info.vendor(), Some("SYNTHETIC"));
    let report = info.verify(dir.path());
    assert!(report.is_ok(), "{report:#?}");
    let paths: Vec<_> = report.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "Unit/0/default/app.bin",
            "Unit/1/default/whole.bin",
            "Unit/2/default/empty.bin",
            "Marker/version/MARKER",
            "Tools/0/default/hashes.txt",
            "Tools/0/default/a.sh",
            "Tools/0/default/sub/b.bin",
        ]
    );
}

#[test]
fn progress_counts_every_hashed_byte() {
    let dir = tempfile::tempdir().unwrap();
    build(dir.path());
    let info = read(dir.path());
    let mut last = 0;
    let mut calls = 0;
    info.verify_with(dir.path(), &mut |n| {
        assert!(n >= last);
        last = n;
        calls += 1;
    });
    assert!(calls > 0);
    // Every payload byte plus hashes.txt is read once; total_size counts the same.
    assert_eq!(last, info.total_size());
}

#[test]
fn verification_can_be_cancelled() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir().unwrap();
    build(dir.path());
    let info = read(dir.path());
    let cancel = AtomicBool::new(false);
    let mut calls = 0;
    let report = info.verify_cancellable(
        dir.path(),
        &mut |_| {
            calls += 1;
            cancel.store(true, Ordering::Relaxed);
        },
        &cancel,
    );
    assert!(report.is_none());
    // Stopped after the first read instead of hashing the rest.
    assert_eq!(calls, 1);
    let never = AtomicBool::new(false);
    let report = info.verify_cancellable(dir.path(), &mut |_| {}, &never);
    assert!(report.unwrap().is_ok());
}

#[test]
fn size_mismatch_is_reported_without_hashing() {
    let dir = tempfile::tempdir().unwrap();
    build(dir.path());
    let path = dir.path().join("Unit/0/default/app.bin");
    let mut data = fs::read(&path).unwrap();
    data.truncate(100);
    fs::write(&path, data).unwrap();
    let report = read(dir.path()).verify(dir.path());
    assert_eq!(
        status_of(&report, "Unit/0/default/app.bin"),
        &FileStatus::SizeMismatch {
            expected: 3 * 1024 + 100,
            actual: 100
        }
    );
    assert!(!report.is_ok());
    assert_eq!(report.failures().count(), 1);
}

#[test]
fn checksum_mismatch_names_the_block() {
    let dir = tempfile::tempdir().unwrap();
    build(dir.path());
    corrupt(&dir.path().join("Unit/0/default/app.bin"), 2 * 1024 + 5);
    corrupt(&dir.path().join("Unit/1/default/whole.bin"), 4999);
    let report = read(dir.path()).verify(dir.path());
    assert_eq!(
        status_of(&report, "Unit/0/default/app.bin"),
        &FileStatus::ChecksumMismatch { block: 2 }
    );
    assert_eq!(
        status_of(&report, "Unit/1/default/whole.bin"),
        &FileStatus::ChecksumMismatch { block: 0 }
    );
}

#[test]
fn missing_files_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    build(dir.path());
    fs::remove_file(dir.path().join("Marker/version/MARKER")).unwrap();
    fs::remove_file(dir.path().join("Tools/0/default/sub/b.bin")).unwrap();
    let report = read(dir.path()).verify(dir.path());
    assert_eq!(
        status_of(&report, "Marker/version/MARKER"),
        &FileStatus::Missing
    );
    assert_eq!(
        status_of(&report, "Tools/0/default/sub/b.bin"),
        &FileStatus::Missing
    );
    assert_eq!(report.failures().count(), 2);
}

#[test]
fn dir_payload_checks_listed_files() {
    let dir = tempfile::tempdir().unwrap();
    build(dir.path());
    corrupt(&dir.path().join("Tools/0/default/sub/b.bin"), 2100);
    let report = read(dir.path()).verify(dir.path());
    assert_eq!(
        status_of(&report, "Tools/0/default/hashes.txt"),
        &FileStatus::Ok
    );
    assert_eq!(
        status_of(&report, "Tools/0/default/sub/b.bin"),
        &FileStatus::ChecksumMismatch { block: 2 }
    );
}

#[test]
fn tampered_hashes_file_is_not_trusted() {
    let dir = tempfile::tempdir().unwrap();
    build(dir.path());
    let hashes = dir.path().join("Tools/0/default/hashes.txt");
    let text = fs::read_to_string(&hashes).unwrap();
    fs::write(&hashes, text.replace("synthetic", "SYNTHETIC")).unwrap();
    let report = read(dir.path()).verify(dir.path());
    assert_eq!(
        status_of(&report, "Tools/0/default/hashes.txt"),
        &FileStatus::ChecksumMismatch { block: 0 }
    );
    assert!(!report.files.iter().any(|f| f.path.ends_with("a.sh")));
}

#[test]
fn file_name_differing_from_release_is_caught() {
    let base = tempfile::tempdir().unwrap();
    // The folder name claims another build than the metainfo inside it.
    let root = base.path().join("MHI2_ER_VWG11_P4526_full");
    build(&root);
    let info = read(&root);
    let name = root.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        info.check_name(&name),
        NameCheck::Differs {
            named: "MHI2_ER_VWG11_P4526".into()
        }
    );
    assert_eq!(info.release(), Some("MHI2_ER_VWG11_P4364"));
    assert!(info.verify(&root).is_ok());
}

#[test]
fn compatibility_from_the_package() {
    let dir = tempfile::tempdir().unwrap();
    build(dir.path());
    let info = read(dir.path());
    let ok = Train::parse("MHI2_ER_VWG11_P4364").unwrap();
    let c = info.accepts(&Unit {
        train: &ok,
        variant: Some("TEST-VARIANT"),
        region: None,
    });
    assert_eq!(c.verdict, Verdict::Accepted);
    assert_eq!(c.region, Check::UnitUnknown);
    let other = Train::parse("MHI2Q_ER_AUG22_K5165").unwrap();
    let c = info.accepts(&Unit {
        train: &other,
        variant: None,
        region: None,
    });
    assert_eq!(c.verdict, Verdict::Rejected);
}

#[test]
fn paths_leaving_the_package_are_refused() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("pkg");
    fs::write(base.path().join("outside.bin"), b"secret").unwrap();
    Package::new(&root)
        .raw_section("[X\\Application]\nFileName = \"../../outside.bin\"\nFileSize = \"6\"\n")
        .raw_section("[..\\..\\Dir]\nFileSize = \"0\"\n")
        .write();
    let report = read(&root).verify(&root);
    assert_eq!(report.files.len(), 2);
    for file in &report.files {
        assert!(
            matches!(file.status, FileStatus::Invalid(PayloadError::Escapes(_))),
            "{file:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn symlinks_out_of_the_package_are_refused() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("pkg");
    fs::write(base.path().join("outside.bin"), b"secret").unwrap();
    Package::new(&root)
        .raw_section("[X\\Application]\nFileName = \"link.bin\"\nFileSize = \"6\"\n")
        .write();
    fs::create_dir_all(root.join("X")).unwrap();
    std::os::unix::fs::symlink(base.path().join("outside.bin"), root.join("X/link.bin")).unwrap();
    let report = read(&root).verify(&root);
    assert!(matches!(
        report.files[0].status,
        FileStatus::Invalid(PayloadError::Escapes(_))
    ));
}

#[test]
fn bad_numbers_are_invalid_entries() {
    let dir = tempfile::tempdir().unwrap();
    Package::new(dir.path())
        .raw_section("[X\\Application]\nFileName = \"a\"\nFileSize = \"12k\"\n")
        .raw_section("[Y\\Application]\nFileName = \"b\"\nCheckSumSize = \"-1\"\n")
        .write();
    let report = read(dir.path()).verify(dir.path());
    assert!(
        report.files.iter().all(|f| matches!(
            f.status,
            FileStatus::Invalid(PayloadError::NotANumber { .. })
        )),
        "{report:#?}"
    );
}

#[test]
fn an_empty_metainfo_is_not_ok() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("metainfo2.txt"), "[common]\n").unwrap();
    assert!(!read(dir.path()).verify(dir.path()).is_ok());
}
