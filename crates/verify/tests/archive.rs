// allow-unwrap-in-tests does not cover helper functions in integration tests.
#![allow(clippy::unwrap_used)]

//! Archives are generated here by the same crates' writers, plus hand-made
//! headers for the malicious cases those writers refuse to produce.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use vagflash_verify::archive::{ArchiveError, ArchiveKind, ArchiveSource, Progress, extract, list};
use zip::write::SimpleFileOptions;

fn payload(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u32).wrapping_mul(2_654_435_761).to_le_bytes()[2] ^ seed)
        .collect()
}

fn files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("metainfo2.txt", b"[common]\n".to_vec()),
        ("Unit/0/default/app.bin", payload(300_000, 1)),
        ("Unit/1/default/empty.bin", Vec::new()),
        ("Tools/sub/deep/b.bin", payload(70_000, 2)),
    ]
}

fn make_zip(path: &Path, entries: &[(&str, Vec<u8>)]) {
    let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
    let options = SimpleFileOptions::default();
    zip.add_directory("Unit/", options).unwrap();
    for (name, data) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

fn make_7z(path: &Path, entries: &[(&str, Vec<u8>)]) {
    let mut w = sevenz_rust2::ArchiveWriter::create(path).unwrap();
    w.push_archive_entry::<&[u8]>(sevenz_rust2::ArchiveEntry::new_directory("Unit"), None)
        .unwrap();
    for (name, data) in entries {
        w.push_archive_entry(
            sevenz_rust2::ArchiveEntry::new_file(name),
            Some(data.as_slice()),
        )
        .unwrap();
    }
    w.finish().unwrap();
}

fn tar_header(name: &[u8], size: u64, kind: tar::EntryType) -> tar::Header {
    let mut h = tar::Header::new_gnu();
    // Written into the raw field so tar's own path checks cannot refuse it.
    h.as_old_mut().name[..name.len()].copy_from_slice(name);
    h.set_size(size);
    h.set_mode(0o644);
    h.set_entry_type(kind);
    h.set_cksum();
    h
}

fn make_tar(path: &Path, entries: &[(&str, Vec<u8>)]) {
    let mut b = tar::Builder::new(File::create(path).unwrap());
    b.append(&tar_header(b"Unit/", 0, tar::EntryType::Directory), &[][..])
        .unwrap();
    for (name, data) in entries {
        let h = tar_header(name.as_bytes(), data.len() as u64, tar::EntryType::Regular);
        b.append(&h, data.as_slice()).unwrap();
    }
    b.finish().unwrap();
}

struct Run {
    result: Result<vagflash_verify::Extracted, ArchiveError>,
    staging: PathBuf,
    last: Option<Progress>,
}

fn run(src: &ArchiveSource, base: &Path) -> Run {
    let staging = base.join("job-1");
    let mut last = None;
    let cancel = AtomicBool::new(false);
    let result = extract(src, &staging, &mut |p| last = Some(p), &cancel);
    Run {
        result,
        staging,
        last,
    }
}

fn assert_tree(staging: &Path, entries: &[(&str, Vec<u8>)]) {
    for (name, data) in entries {
        assert_eq!(&fs::read(staging.join(name)).unwrap(), data, "{name}");
    }
    assert!(staging.join("Unit").is_dir());
}

fn assert_extracts(src: &ArchiveSource, base: &Path) {
    let entries = files();
    let total: u64 = entries.iter().map(|(_, d)| d.len() as u64).sum();
    let run = run(src, base);
    let done = run.result.unwrap();
    assert_eq!(done.files, entries.len());
    assert_eq!(done.bytes, total);
    assert_eq!(run.last, Some(Progress { done: total, total }));
    assert_tree(&run.staging, &entries);
}

#[test]
fn zip_extracts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pkg.zip");
    make_zip(&path, &files());
    let src = ArchiveSource::detect(&path).unwrap();
    assert_eq!(src.kind, ArchiveKind::Zip);
    assert_extracts(&src, dir.path());
}

#[test]
fn sevenz_extracts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pkg.7z");
    make_7z(&path, &files());
    assert_extracts(&ArchiveSource::detect(&path).unwrap(), dir.path());
}

#[test]
fn tar_extracts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pkg.tar");
    make_tar(&path, &files());
    assert_extracts(&ArchiveSource::detect(&path).unwrap(), dir.path());
}

fn split(path: &Path, parts: usize) {
    let data = fs::read(path).unwrap();
    let size = data.len().div_ceil(parts);
    for (i, chunk) in data.chunks(size).enumerate() {
        let name = format!(
            "{}.{:03}",
            path.file_name().unwrap().to_string_lossy(),
            i + 1
        );
        fs::write(path.with_file_name(name), chunk).unwrap();
    }
    fs::remove_file(path).unwrap();
}

#[test]
fn multi_part_zip_extracts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pkg.zip");
    make_zip(&path, &files());
    split(&path, 3);
    let src = ArchiveSource::detect(&dir.path().join("pkg.zip.001")).unwrap();
    assert_eq!(src.parts.len(), 3);
    assert_extracts(&src, dir.path());
}

#[test]
fn multi_part_zip_with_a_missing_part_fails_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pkg.zip");
    make_zip(&path, &files());
    split(&path, 3);
    fs::remove_file(dir.path().join("pkg.zip.003")).unwrap();
    let src = ArchiveSource::detect(&dir.path().join("pkg.zip.001")).unwrap();
    let run = run(&src, dir.path());
    assert!(
        matches!(run.result, Err(ArchiveError::Corrupt(_))),
        "{:?}",
        run.result
    );
    assert!(!run.staging.exists());
}

fn assert_refused(src: &ArchiveSource, base: &Path, check: impl Fn(&ArchiveError) -> bool) {
    let run = run(src, base);
    let err = run.result.unwrap_err();
    assert!(check(&err), "{err:?}");
    assert!(!run.staging.exists(), "staging left behind");
    assert!(!base.join("evil.txt").exists(), "wrote outside staging");
}

fn unsafe_path(e: &ArchiveError) -> bool {
    matches!(e, ArchiveError::UnsafePath(_))
}

#[test]
fn zip_slip_entries_are_refused() {
    for name in [
        "../evil.txt",
        "/tmp/evil.txt",
        "a/../../evil.txt",
        "C:\\evil.txt",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.zip");
        let mut entries = files();
        entries.push((name, b"evil".to_vec()));
        make_zip(&path, &entries);
        assert_refused(
            &ArchiveSource::detect(&path).unwrap(),
            dir.path(),
            unsafe_path,
        );
    }
}

#[test]
fn zip_symlinks_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("link.zip");
    let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
    zip.start_file("ok.txt", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"fine").unwrap();
    zip.add_symlink("link", "../../etc", SimpleFileOptions::default())
        .unwrap();
    zip.finish().unwrap();
    assert_refused(&ArchiveSource::detect(&path).unwrap(), dir.path(), |e| {
        matches!(e, ArchiveError::Link(_))
    });
}

#[test]
fn names_differing_only_in_case_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dup.zip");
    make_zip(
        &path,
        &[("Data/A.bin", b"1".to_vec()), ("data/a.bin", b"2".to_vec())],
    );
    assert_refused(&ArchiveSource::detect(&path).unwrap(), dir.path(), |e| {
        matches!(e, ArchiveError::Duplicate(_))
    });
}

#[test]
fn sevenz_slip_entries_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bad.7z");
    let mut entries = files();
    entries.push(("../evil.txt", b"evil".to_vec()));
    make_7z(&path, &entries);
    assert_refused(
        &ArchiveSource::detect(&path).unwrap(),
        dir.path(),
        unsafe_path,
    );
}

#[test]
fn sevenz_symlinks_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("link.7z");
    let mut w = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
    let mut link = sevenz_rust2::ArchiveEntry::new_file("link");
    link.has_windows_attributes = true;
    // Unix-extension bit plus S_IFLNK in the high half, as p7zip stores links.
    link.windows_attributes = 0x8000 | (0o120_777 << 16);
    w.push_archive_entry(link, Some(&b"/etc/passwd"[..]))
        .unwrap();
    w.finish().unwrap();
    assert_refused(&ArchiveSource::detect(&path).unwrap(), dir.path(), |e| {
        matches!(e, ArchiveError::Link(_))
    });
}

#[test]
fn tar_slip_and_links_are_refused() {
    let cases: [(&[u8], tar::EntryType); 4] = [
        (b"../evil.txt", tar::EntryType::Regular),
        (b"/evil.txt", tar::EntryType::Regular),
        (b"link", tar::EntryType::Symlink),
        (b"hard", tar::EntryType::Link),
    ];
    for (name, kind) in cases {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.tar");
        let mut b = tar::Builder::new(File::create(&path).unwrap());
        let ok = b"fine";
        b.append(&tar_header(b"ok.txt", 4, tar::EntryType::Regular), &ok[..])
            .unwrap();
        let mut h = tar_header(name, 0, kind);
        if kind != tar::EntryType::Regular {
            h.set_link_name("../../etc/passwd").unwrap();
            h.set_cksum();
        }
        b.append(&h, &[][..]).unwrap();
        b.finish().unwrap();
        assert_refused(&ArchiveSource::detect(&path).unwrap(), dir.path(), |e| {
            matches!(e, ArchiveError::UnsafePath(_) | ArchiveError::Link(_))
        });
    }
}

#[test]
fn tar_device_entries_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dev.tar");
    let mut b = tar::Builder::new(File::create(&path).unwrap());
    b.append(&tar_header(b"fifo", 0, tar::EntryType::Fifo), &[][..])
        .unwrap();
    b.finish().unwrap();
    assert_refused(&ArchiveSource::detect(&path).unwrap(), dir.path(), |e| {
        matches!(e, ArchiveError::SpecialEntry(_))
    });
}

#[test]
fn truncated_tar_data_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("short.tar");
    make_tar(&path, &files());
    let data = fs::read(&path).unwrap();
    fs::write(&path, &data[..data.len() / 2]).unwrap();
    let run = run(&ArchiveSource::detect(&path).unwrap(), dir.path());
    assert!(run.result.is_err());
    assert!(!run.staging.exists());
}

#[test]
fn list_checks_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pkg.zip");
    make_zip(&path, &files());
    let members = list(&ArchiveSource::detect(&path).unwrap()).unwrap();
    assert_eq!(members.len(), files().len() + 1);
    assert!(members[0].is_dir);
    assert_eq!(
        members.iter().map(|m| m.size).sum::<u64>(),
        files().iter().map(|(_, d)| d.len() as u64).sum::<u64>()
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn cancel_stops_and_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pkg.7z");
    make_7z(&path, &files());
    let src = ArchiveSource::detect(&path).unwrap();
    let staging = dir.path().join("job");
    let cancel = AtomicBool::new(false);
    let result = extract(
        &src,
        &staging,
        &mut |p| {
            if p.done > 0 {
                cancel.store(true, Ordering::Relaxed);
            }
        },
        &cancel,
    );
    assert!(matches!(result, Err(ArchiveError::Cancelled)), "{result:?}");
    assert!(!staging.exists());
}

#[test]
fn staging_must_be_empty_and_is_kept_then() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pkg.zip");
    make_zip(&path, &files());
    let staging = dir.path().join("job-1");
    fs::create_dir(&staging).unwrap();
    fs::write(staging.join("mine.txt"), b"keep").unwrap();
    let run = run(&ArchiveSource::detect(&path).unwrap(), dir.path());
    assert!(matches!(run.result, Err(ArchiveError::StagingNotEmpty(_))));
    assert_eq!(fs::read(staging.join("mine.txt")).unwrap(), b"keep");
}
