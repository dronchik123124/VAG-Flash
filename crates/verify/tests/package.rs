// allow-unwrap-in-tests does not cover helper functions in integration tests.
#![allow(clippy::unwrap_used)]

//! Packages are laid out as the download cache stores them: each file in its
//! own folder, split parts not next to each other.

mod support;

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};
use support::{Package, bytes, corrupt};
use vagflash_verify::metainfo::FileStatus;
use vagflash_verify::package::{Outcome, PackageError, PackageFile, Stage, verify_package};
use zip::write::SimpleFileOptions;

const RELEASE: &str = "MHI2_ER_VWG11_P4364";

fn sha256(path: &Path) -> String {
    Sha256::digest(fs::read(path).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A synthetic firmware folder wrapped in a folder named after the release.
fn firmware(dir: &Path) -> PathBuf {
    Package::new(&dir.join(RELEASE))
        .header("release", RELEASE)
        .application("Unit\\0\\default", "app.bin", &bytes(5000, 1), 1024)
        .dir("Data\\0\\default", &[("a.bin", &bytes(3000, 2))], 1024)
        .write();
    dir.to_owned()
}

fn zip_dir(src: &Path, out: &Path) {
    fn walk(base: &Path, dir: &Path, zip: &mut zip::ZipWriter<File>) {
        let mut entries: Vec<_> = fs::read_dir(dir).unwrap().flatten().collect();
        entries.sort_by_key(fs::DirEntry::path);
        for entry in entries {
            let path = entry.path();
            let name = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if path.is_dir() {
                walk(base, &path, zip);
            } else {
                zip.start_file(name, SimpleFileOptions::default()).unwrap();
                zip.write_all(&fs::read(&path).unwrap()).unwrap();
            }
        }
    }
    fs::create_dir_all(out.parent().unwrap()).unwrap();
    let mut zip = zip::ZipWriter::new(File::create(out).unwrap());
    walk(src, src, &mut zip);
    zip.finish().unwrap();
}

/// Stores `data` as the cache would, under its own hash-named folder.
fn cached(cache: &Path, name: &str, data: &[u8]) -> PackageFile {
    fs::create_dir_all(cache).unwrap();
    let tmp = cache.join("tmp");
    fs::write(&tmp, data).unwrap();
    let sha = sha256(&tmp);
    let path = cache.join(&sha[..2]).join(&sha).join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::rename(&tmp, &path).unwrap();
    PackageFile {
        name: name.to_owned(),
        path,
        stored_sha256: sha,
        catalog_sha256: None,
    }
}

fn run(files: &[PackageFile], scratch: &Path) -> Result<Outcome, PackageError> {
    verify_package(files, scratch, &mut |_| {}, &AtomicBool::new(false))
}

struct Fixture {
    _dir: tempfile::TempDir,
    cache: PathBuf,
    scratch: PathBuf,
    zip: Vec<u8>,
}

fn fixture(prepare: impl FnOnce(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let src = firmware(&dir.path().join("src"));
    prepare(&src.join(RELEASE));
    let zip_path = dir.path().join("fw.zip");
    zip_dir(&src, &zip_path);
    Fixture {
        cache: dir.path().join("cache"),
        scratch: dir.path().join("scratch"),
        zip: fs::read(&zip_path).unwrap(),
        _dir: dir,
    }
}

#[test]
fn catalog_hashes_decide_when_every_file_has_one() {
    let f = fixture(|_| {});
    let mut file = cached(&f.cache, "fw.zip", &f.zip);
    file.catalog_sha256 = Some(file.stored_sha256.clone());
    assert_eq!(run(&[file], &f.scratch).unwrap(), Outcome::Catalog);
    // Nothing was unpacked.
    assert!(!f.scratch.exists());
}

#[test]
fn damaged_file_is_reported_before_anything_else() {
    let f = fixture(|_| {});
    let file = cached(&f.cache, "fw.zip", &f.zip);
    corrupt(&file.path, 10);
    assert_eq!(
        run(&[file], &f.scratch).unwrap(),
        Outcome::Damaged {
            file: "fw.zip".into()
        }
    );
}

#[test]
fn catalog_hash_mismatch() {
    let f = fixture(|_| {});
    let mut file = cached(&f.cache, "fw.zip", &f.zip);
    file.catalog_sha256 = Some("0".repeat(64));
    assert_eq!(
        run(&[file], &f.scratch).unwrap(),
        Outcome::CatalogMismatch {
            file: "fw.zip".into()
        }
    );
}

#[test]
fn metainfo_inside_the_archive_verifies_the_package() {
    let f = fixture(|_| {});
    let file = cached(&f.cache, "fw.zip", &f.zip);
    let mut stages = Vec::new();
    let outcome = verify_package(
        &[file],
        &f.scratch,
        &mut |p| {
            assert!(p.done <= p.total, "{p:?}");
            if stages.last() != Some(&p.stage) {
                stages.push(p.stage);
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(
        outcome,
        Outcome::Metainfo {
            release: Some(RELEASE.into())
        }
    );
    assert_eq!(stages, [Stage::Hashing, Stage::Extracting, Stage::Checking]);
    assert!(!f.scratch.exists());
}

#[test]
fn imported_zip_with_a_generic_7z_cache_key_verifies() {
    let f = fixture(|_| {});
    let file = cached(&f.cache, "job-firmware.7z", &f.zip);
    assert_eq!(
        run(&[file], &f.scratch).unwrap(),
        Outcome::Metainfo {
            release: Some(RELEASE.into())
        }
    );
}

#[test]
fn payload_that_differs_from_metainfo_is_listed() {
    let f = fixture(|root| corrupt(&root.join("Unit/0/default/app.bin"), 2000));
    let file = cached(&f.cache, "fw.zip", &f.zip);
    let Outcome::MetainfoMismatch { failures } = run(&[file], &f.scratch).unwrap() else {
        panic!("expected a mismatch");
    };
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].path, "Unit/0/default/app.bin");
    assert_eq!(
        failures[0].status,
        FileStatus::ChecksumMismatch { block: 1 }
    );
    assert!(!f.scratch.exists());
}

#[test]
fn hash_mismatch_is_not_damage_when_the_manifest_skips_file_checks() {
    let f = fixture(|root| {
        corrupt(&root.join("Unit/0/default/app.bin"), 2000);
        let meta = root.join("metainfo2.txt");
        let text = fs::read_to_string(&meta).unwrap();
        let text = text.replacen("[common]\n", "[common]\nskipFileCopyCrc = \"true\"\n", 1);
        assert!(text.contains("skipFileCopyCrc"));
        fs::write(&meta, text).unwrap();
    });
    let file = cached(&f.cache, "fw.zip", &f.zip);
    assert_eq!(run(&[file], &f.scratch).unwrap(), Outcome::Unverified);
}

#[test]
fn split_parts_from_different_folders() {
    let f = fixture(|_| {});
    let third = f.zip.len() / 3;
    let parts = [
        &f.zip[..third],
        &f.zip[third..2 * third],
        &f.zip[2 * third..],
    ];
    // Out of order on purpose: the cache keeps no order.
    let files: Vec<_> = [2, 0, 1]
        .iter()
        .map(|&i| cached(&f.cache, &format!("fw.zip.{:03}", i + 1), parts[i]))
        .collect();
    assert_eq!(
        run(&files, &f.scratch).unwrap(),
        Outcome::Metainfo {
            release: Some(RELEASE.into())
        }
    );
}

#[test]
fn nothing_to_check_against_is_unverified() {
    let f = fixture(|_| {});
    let plain = cached(&f.cache, "logos.bin", b"not an archive");
    assert_eq!(run(&[plain], &f.scratch).unwrap(), Outcome::Unverified);

    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("maps");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("map.db"), b"map data").unwrap();
    let zip_path = dir.path().join("maps.zip");
    zip_dir(&src, &zip_path);
    let maps = cached(&f.cache, "maps.zip", &fs::read(zip_path).unwrap());
    assert_eq!(run(&[maps], &f.scratch).unwrap(), Outcome::Unverified);
    assert!(!f.scratch.exists());
}

#[test]
fn leftover_scratch_folder_is_replaced() {
    let f = fixture(|_| {});
    fs::create_dir_all(f.scratch.join("old")).unwrap();
    fs::write(f.scratch.join("old/junk"), b"x").unwrap();
    let file = cached(&f.cache, "fw.zip", &f.zip);
    assert!(matches!(
        run(&[file], &f.scratch).unwrap(),
        Outcome::Metainfo { .. }
    ));
    assert!(!f.scratch.exists());
}

#[test]
fn cancel_stops_and_cleans_up() {
    let f = fixture(|_| {});
    let file = cached(&f.cache, "fw.zip", &f.zip);
    let cancel = AtomicBool::new(false);
    let result = verify_package(
        &[file],
        &f.scratch,
        &mut |p| {
            if p.stage == Stage::Extracting {
                cancel.store(true, Ordering::Relaxed);
            }
        },
        &cancel,
    );
    assert!(matches!(result, Err(PackageError::Cancelled)), "{result:?}");
    assert!(!f.scratch.exists());
}

#[test]
fn missing_file_is_an_error() {
    let f = fixture(|_| {});
    let mut file = cached(&f.cache, "fw.zip", &f.zip);
    file.path = f.cache.join("gone.zip");
    let err = run(&[file], &f.scratch).unwrap_err();
    assert_eq!(err.code(), "package_io");
}

#[test]
#[ignore = "requires the M.I.B. V3.6.0 source zip in VAG_MIB_ZIP"]
fn original_mib_toolbox_is_not_reported_as_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let data = fs::read(std::env::var_os("VAG_MIB_ZIP").unwrap()).unwrap();
    let file = cached(&dir.path().join("cache"), "V3.6.0.zip", &data);
    assert_eq!(
        run(&[file], &dir.path().join("scratch")).unwrap(),
        Outcome::Unverified
    );
}
