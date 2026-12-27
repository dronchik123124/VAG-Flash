//! The Prepare wizard from Unit to Steps without the UI: a fake catalog, a
//! local file server and image files instead of drives.

// allow-unwrap-in-tests does not cover helper functions in integration tests.
#![allow(clippy::unwrap_used)]

#[path = "../../../crates/fetch/tests/support/mod.rs"]
mod support;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use sha2::{Digest, Sha256};
use tokio::sync::watch;
use vagflash_app::garage::Car;
use vagflash_app::prepare::fetch::{Fetched, check_cache, fetch};
use vagflash_app::prepare::plan::{Goal, plan_for};
use vagflash_app::prepare::record::{
    DriveRecord, JobRecord, JobStore, PrepareOutcome, PrepareStage, now,
};
use vagflash_app::prepare::stage::{Confirm, JobInput, drive_job, stage_drive, written_cleanly};
use vagflash_app::prepare::steps::{GuideLanguage, StepPart, steps};
use vagflash_catalog::Content;
use vagflash_catalog::types::*;
use vagflash_elevate::{
    ExfatHost, Identity, Job, JobError, Operation, Target, run_exfat, run_on_device,
};
use vagflash_fetch::{Cache, Control, Downloader, FailureLog, Progress, client};
use vagflash_media::{Bus, DriveInfo, ImageFile, Manifest, open_volume, read_partition};

const MIB: u64 = 1 << 20;

fn date() -> Date {
    Date::parse("2026-12-05").unwrap()
}

fn text(s: &str) -> Text {
    Text {
        en: s.into(),
        uk: format!("{s} (uk)"),
    }
}

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut out);
    for (name, data) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
    out.into_inner()
}

fn sha(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn step(id: &str, en: &str) -> Step {
    Step {
        id: id.into(),
        kind: StepType::CarAction,
        text: text(en),
        detail: None,
        menu: vec![],
        duration: None,
        image: None,
        when: None,
        sources: vec!["https://example.org/a".into()],
    }
}

fn procedure(id: &str, steps: Vec<Step>, closing: bool) -> Procedure {
    Procedure {
        id: id.into(),
        title: text(id),
        applies_to: AppliesTo::default(),
        goal: None,
        expert_only: false,
        before: vec![],
        steps,
        if_it_fails: closing.then(|| Section::Procedure("recovery".into())),
        after_update: closing.then(|| Section::Steps(vec![step("check", "Check {train}.")])),
        shares_drive_with: vec![],
        sources: vec![Citation {
            source: None,
            url: "https://example.org/a".into(),
        }],
        checked: date(),
        verified: false,
        todo: None,
    }
}

struct Fixture {
    toolbox_zip: Vec<u8>,
    maps_zip: Vec<u8>,
    poi_zip: Vec<u8>,
    logos_zip: Vec<u8>,
}

/// A logo pack release the way `cargo xtask logos pack` writes it: the card tree, zipped.
/// With `unlisted`, one more image sits in the folder without a provenance entry.
fn logos_zip(unlisted: bool) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let (repo, card) = (dir.path().join("repo"), dir.path().join("card"));
    std::fs::create_dir_all(repo.join("logos")).unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(200, 100, image::Rgba([10, 120, 200, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    std::fs::write(repo.join("logos/alpha.png"), &png).unwrap();
    std::fs::write(
        repo.join("PROVENANCE.yaml"),
        "schema_version: 1
images:
  - file: alpha.png
    station: Alpha FM
    source_url: https://example.test/alpha
    basis: permission
    terms: Allowed by the station
    date: 2026-12-07
",
    )
    .unwrap();
    vagflash_content::logopack::build_card(&repo, &card, vagflash_content::station::LogoSize::Mib2)
        .unwrap();
    if unlisted {
        std::fs::copy(card.join("logos/alpha.png"), card.join("logos/stray.png")).unwrap();
    }
    let mut names: Vec<_> = std::fs::read_dir(card.join("logos"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let data: Vec<(String, Vec<u8>)> = names
        .iter()
        .map(|n| {
            (
                format!("logos/{n}"),
                std::fs::read(card.join("logos").join(n)).unwrap(),
            )
        })
        .collect();
    let files: Vec<(&str, &[u8])> = data
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    zip_of(&files)
}

fn fixture() -> Fixture {
    Fixture {
        // A GitHub source archive: everything under one top-level folder.
        toolbox_zip: zip_of(&[
            ("Toolbox-1.0/metainfo2.txt", b"[common]\n"),
            ("Toolbox-1.0/apps/run.sh", b"#!/bin/sh\necho hi\n"),
            (
                "Toolbox-1.0/backup/placeholder",
                b"Backups are stored here\n",
            ),
            ("__MACOSX/Toolbox-1.0/._run.sh", b"junk"),
        ]),
        maps_zip: zip_of(&[
            ("maps/EEC/data.nds", &[0x4D; 300_000]),
            ("maps/.DS_Store", b"junk"),
            ("version.txt", b"2710\n"),
        ]),
        // A POI package as the author ships it: metainfo2.txt and a folder in the root.
        poi_zip: zip_of(&[
            ("metainfo2.txt", b"[common]\nrelease = \"POI 29.10.2026\"\n"),
            ("PersonalPOI/Package/0/default/poidata.db", &[0x50; 20_000]),
        ]),
        logos_zip: logos_zip(false),
    }
}

#[allow(clippy::too_many_arguments)] // a fixture builder; named fields would only add noise
fn package(
    id: &str,
    kind: PackageKind,
    file: &str,
    data: &[u8],
    url: String,
    trains: &str,
    medium: Medium,
    procedure: &str,
) -> Package {
    Package {
        id: id.into(),
        kind,
        name: text(id),
        version: "1.0".into(),
        files: vec![PackageFile {
            name: file.into(),
            size: Some(data.len() as u64),
            sha256: Some(sha(data)),
            unpack_root: (kind == PackageKind::Toolbox).then(|| "*".into()),
            download_name: None,
        }],
        sources: vec![PackageSource {
            source: "test_host".into(),
            url,
        }],
        compatible: Compatibility {
            trains: vec![trains.into()],
            mu: vec![],
            hardware: vec![],
            exclude_trains: vec![],
            exclude_hardware: vec![],
            hardware_versions: vec![],
        },
        requires: vec![],
        medium,
        procedure: Some(procedure.into()),
        expert_only: false,
        warnings: vec![],
        expect: vec![],
        identity: vec![],
        logo_pack: None,
        release: None,
        verified: false,
        citations: vec![],
        checked: date(),
        todo: None,
    }
}

/// A package the way the catalog lists the third-party POI zips: no size, no checksum.
fn unpinned(mut p: Package) -> Package {
    for file in &mut p.files {
        file.size = None;
        file.sha256 = None;
    }
    p
}

fn catalog(f: &Fixture, server: &support::Server) -> Content {
    let family = |id: &str, prefix: &str| Family {
        id: id.into(),
        name: text(id),
        prefixes: vec![prefix.into()],
        suppliers: vec![],
        supported: true,
        media: None,
        sources: vec![],
        checked: date(),
        todo: None,
    };
    let fat32 = |role, mode, cluster| Medium {
        role,
        filesystem: Filesystem::Fat32,
        min_size: None,
        max_size: None,
        cluster_size: cluster,
        replace: if mode == MediumMode::Clean {
            vec!["maps".into(), "version.txt".into()]
        } else {
            vec![]
        },
        mode,
    };
    let mut prepare = procedure(
        "prepare",
        vec![step("charger", "Connect a charger.")],
        false,
    );
    prepare.applies_to = AppliesTo::default();
    let mut toolbox = procedure(
        "toolbox/install",
        vec![step(
            "insert",
            "Insert {toolbox_label} and install {toolbox_name} {toolbox_version}.",
        )],
        true,
    );
    toolbox.before = vec!["prepare".into()];
    let maps = procedure(
        "maps/install",
        vec![step("insert", "Insert the map card.")],
        true,
    );
    Content {
        families: vec![family("mib2_high", "MHI2"), family("mib2_standard", "MST2")],
        sources: vec![Source {
            id: "test_host".into(),
            name: "Test host".into(),
            url: server.url("/"),
            kind: SourceKind::Official,
            access: SourceAccess::Auto,
            status: SourceStatus::Up,
            checked: date(),
            robots_allowed: true,
            notes: None,
        }],
        packages: vec![
            package(
                "toolbox",
                PackageKind::Toolbox,
                "Toolbox-1.0.zip",
                &f.toolbox_zip,
                server.url("/toolbox.zip"),
                "MHI2_*",
                fat32(MediumRole::Toolbox, MediumMode::Format, None),
                "toolbox/install",
            ),
            package(
                "maps",
                PackageKind::Maps,
                "maps.zip",
                &f.maps_zip,
                server.url("/maps.zip"),
                "MST2_*T",
                fat32(MediumRole::Maps, MediumMode::Clean, Some(4096)),
                "maps/install",
            ),
            unpinned(package(
                "poi",
                PackageKind::Poi,
                "poi.zip",
                &f.poi_zip,
                server.url("/poi.zip"),
                "MHI2_*",
                fat32(MediumRole::Extras, MediumMode::Format, None),
                "poi/install",
            )),
            Package {
                logo_pack: Some(LogoPackSize::Mib2),
                release: None,
                ..package(
                    "logos",
                    PackageKind::Logos,
                    "logos.zip",
                    &f.logos_zip,
                    server.url("/logos.zip"),
                    "MHI2_*",
                    fat32(MediumRole::Extras, MediumMode::Format, None),
                    "logos/install",
                )
            },
        ],
        procedures: vec![
            prepare,
            toolbox,
            maps,
            procedure("recovery", vec![step("retry", "Try another card.")], false),
            procedure(
                "logos/install",
                vec![step("assign", "Assign the images from {extras_label}.")],
                false,
            ),
            procedure(
                "poi/install",
                vec![step("start", "Install the POI from {extras_label}.")],
                false,
            ),
        ],
        ..Content::default()
    }
}

fn car(train: &str) -> Car {
    Car {
        id: "3f8f7f61-4a4b-4f71-9f0c-8b9a2d1c0e5a".into(),
        name: "Test car".into(),
        brand: Some(Brand::Volkswagen),
        model: None,
        year: None,
        train: train.into(),
        mu_version: None,
        hardware_part_number: None,
        hardware_version: None,
        navigation: None,
        nav_button: None,
        component_versions: Default::default(),
        notes: String::new(),
        created: now(),
        updated: now(),
    }
}

fn drive(image: &Path, size: u64) -> DriveInfo {
    DriveInfo {
        id: "disk9".into(),
        os_path: image.to_string_lossy().into_owned(),
        model: "Test stick".into(),
        vendor: None,
        size,
        bus: Bus::Usb,
        removable: true,
        internal: false,
        is_system: false,
        label: None,
        mount_points: Vec::new(),
    }
}

fn files_on(image: &Path) -> Vec<String> {
    let mut device = ImageFile::open(image, 512).unwrap();
    let partition = read_partition(&mut device).unwrap();
    let volume = open_volume(&mut device, &partition).unwrap();
    let mut names = Vec::new();
    let mut dirs = vec![(volume.root_dir(), String::new())];
    while let Some((dir, prefix)) = dirs.pop() {
        for entry in dir.iter() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let path = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if entry.is_dir() {
                dirs.push((entry.to_dir(), path.clone()));
            }
            names.push(path);
        }
    }
    names.sort();
    names
}

struct Env {
    _dir: tempfile::TempDir,
    root: PathBuf,
    cache_root: PathBuf,
    store: JobStore,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let cache_root = root.join("cache");
    Cache::open(&cache_root).unwrap();
    Env {
        store: JobStore::new(&root.join("data")),
        cache_root,
        root,
        _dir: dir,
    }
}

/// Download one package through the same cache path as the wizard.
async fn download(env: &Env, content: &Content, job_id: &str, expect_verified: bool) {
    let lock = Mutex::new(());
    let failures = Mutex::new(FailureLog::default());
    let record = env.store.get(job_id).unwrap();
    let (present, missing) = {
        let (cache, _) = Cache::open(&env.cache_root).unwrap();
        check_cache(
            &record,
            content,
            &cache,
            &FailureLog::default(),
            &AtomicBool::new(false),
        )
        .unwrap()
    };
    assert!(present.is_empty());
    assert_eq!(missing.len(), 1);
    let downloader = Downloader::new(client().unwrap(), 2);
    for item in missing {
        let (tx, _rx) = watch::channel(Progress::default());
        let fetched = fetch(
            &downloader,
            &env.cache_root,
            &lock,
            &item,
            &failures,
            &Control::new(),
            &tx,
        )
        .await;
        let Fetched::Done(file) = fetched else {
            panic!("{fetched:?}");
        };
        assert_eq!(file.verified, expect_verified);
        env.store
            .update(job_id, |r| {
                r.record_file(file);
                if r.all_files_present() {
                    r.stage = PrepareStage::Drives;
                }
                Ok(())
            })
            .unwrap();
    }
    // A second look finds everything in the cache and downloads nothing.
    let (cache, _) = Cache::open(&env.cache_root).unwrap();
    let record = env.store.get(job_id).unwrap();
    let (present, missing) = check_cache(
        &record,
        content,
        &cache,
        &FailureLog::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!((present.len(), missing.len()), (1, 0));
}

async fn start_server(f: &Fixture) -> support::Server {
    let (toolbox, maps, poi, logos) = (
        f.toolbox_zip.clone(),
        f.maps_zip.clone(),
        f.poi_zip.clone(),
        f.logos_zip.clone(),
    );
    support::Server::start(move |req, _| match req.path.as_str() {
        "/toolbox.zip" => support::serve_file(req, &toolbox, "\"t1\"", true),
        "/maps.zip" => support::serve_file(req, &maps, "\"m1\"", true),
        "/poi.zip" => support::serve_file(req, &poi, "\"p1\"", true),
        "/logos.zip" => support::serve_file(req, &logos, "\"l1\"", true),
        _ => support::Reply::status(404),
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn toolbox_from_unit_to_steps() {
    let f = fixture();
    let server = start_server(&f).await;
    let content = catalog(&f, &server);
    let env = env();

    // Unit, goals, recipe.
    let car = car("MHI2_ER_VWG11_K4526");
    let planned = plan_for(&content, &car, &[Goal::Toolbox], false).unwrap();
    assert_eq!(planned.media.drives.len(), 1);
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id.clone(),
        car.train.clone(),
        vec![Goal::Toolbox],
        false,
        planned,
        &now(),
    );
    env.store.save(&mut record).unwrap();

    // Download.
    download(&env, &content, &record.id, true).await;
    let record = env.store.get(&record.id).unwrap();
    assert_eq!(record.stage, PrepareStage::Drives);

    // Drives: stage, build the writer job, run it on an image file.
    let planned = &record.plan.media.drives[0];
    let (cache, _) = Cache::open(&env.cache_root).unwrap();
    let staged = stage_drive(
        planned,
        &record,
        &content,
        &cache,
        &env.root.join("staging/0"),
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(staged.top_level, ["apps", "backup", "metainfo2.txt"]);
    let image = env.root.join("stick.img");
    ImageFile::create(&image, 2304 * MIB, 512).unwrap();
    let stick = drive(&image, 2304 * MIB);
    let job = drive_job(JobInput {
        planned,
        drive: &stick,
        staged: &staged,
        confirm: &Confirm::default(),
        backup_markers: vec!["backup".into()],
        saved_backup: None,
        volume_id: 7,
    })
    .unwrap();
    assert!(matches!(&job.operation, Operation::Format { label, .. } if label == "VFLASH_TB"));
    let report = run_on_device(
        &job,
        ImageFile::open(&image, 512).unwrap(),
        &mut |_, _, _| {},
    )
    .unwrap();
    assert!(report.verify.is_clean(), "{:?}", report.verify);
    assert_eq!(
        files_on(&image),
        [
            "apps",
            "apps/run.sh",
            "backup",
            "backup/placeholder",
            "metainfo2.txt"
        ]
    );
    env.store
        .update(&record.id, |r| {
            r.record_drive(DriveRecord {
                index: 0,
                label: planned.label.clone(),
                size: Some(stick.size),
                manual: false,
                verified: true,
                at: now(),
            });
            assert!(r.all_drives_done());
            r.stage = PrepareStage::Steps;
            Ok(())
        })
        .unwrap();

    // Steps, as saved: closing the app and opening the job again shows them.
    let record = env.store.get(&record.id).unwrap();
    let rendered = steps(&record, &content, GuideLanguage::En).unwrap();
    let main: Vec<(&str, &str)> = rendered
        .iter()
        .map(|s| (s.key.as_str(), s.text.as_str()))
        .collect();
    assert_eq!(
        main,
        [
            ("prepare/steps/charger", "Connect a charger."),
            (
                "toolbox/install/steps/insert",
                "Insert VFLASH_TB and install toolbox 1.0."
            ),
            ("recovery/if_it_fails/retry", "Try another card."),
            (
                "toolbox/install/after_update/check",
                "Check MHI2_ER_VWG11_K4526."
            ),
        ]
    );
    assert_eq!(rendered[2].part, StepPart::IfItFails);
    let uk = steps(&record, &content, GuideLanguage::Uk).unwrap();
    assert_eq!(uk[0].text, "Connect a charger. (uk)");
}

#[tokio::test(flavor = "multi_thread")]
async fn map_card_is_cleaned_not_formatted() {
    let f = fixture();
    let server = start_server(&f).await;
    let content = catalog(&f, &server);
    let env = env();

    let car = car("MST2_EU_VW_ZR_P0480T");
    let planned = plan_for(&content, &car, &[Goal::Maps], false).unwrap();
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id.clone(),
        car.train.clone(),
        vec![Goal::Maps],
        false,
        planned,
        &now(),
    );
    env.store.save(&mut record).unwrap();
    download(&env, &content, &record.id, true).await;
    let record = env.store.get(&record.id).unwrap();

    // The VW map card as it comes out of the car: FAT32, old maps, a file
    // the job must leave alone.
    let image = env.root.join("card.img");
    ImageFile::create(&image, 320 * MIB, 512).unwrap();
    let card = drive(&image, 320 * MIB);
    let old = env.root.join("old");
    std::fs::create_dir_all(old.join("maps/EEC")).unwrap();
    std::fs::write(old.join("maps/EEC/old.nds"), b"old").unwrap();
    std::fs::write(old.join("keep.txt"), b"keep").unwrap();
    let plan = vagflash_media::plan_tree(&old).unwrap();
    let format = Job {
        target: Target::of(&card),
        operation: Operation::Format {
            label: "VW_MAPS".into(),
            cluster_size: 4096,
            volume_id: 1,
            backup_markers: vec![],
            saved_backup: None,
            capacity_check: false,
        },
        staging: old.clone(),
        manifest: vagflash_media::hash_tree(&plan).unwrap(),
    };
    run_on_device(
        &format,
        ImageFile::open(&image, 512).unwrap(),
        &mut |_, _, _| {},
    )
    .unwrap();

    // The wizard reads the volume for the user to confirm.
    let read = Job {
        target: Target::of(&card),
        operation: Operation::ReadIdentity,
        staging: PathBuf::new(),
        manifest: Manifest::default(),
    };
    let identity: Identity = run_on_device(
        &read,
        ImageFile::open(&image, 512).unwrap(),
        &mut |_, _, _| {},
    )
    .unwrap()
    .identity
    .unwrap();
    assert_eq!(identity.label, "VW_MAPS");

    let planned = &record.plan.media.drives[0];
    let (cache, _) = Cache::open(&env.cache_root).unwrap();
    let staged = stage_drive(
        planned,
        &record,
        &content,
        &cache,
        &env.root.join("staging/0"),
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap();
    let confirm = Confirm {
        capacity_check: false,
        identity: None,
        card_backup: true,
    };
    let input = |confirm| JobInput {
        planned,
        drive: &card,
        staged: &staged,
        confirm,
        backup_markers: vec![],
        saved_backup: None,
        volume_id: 1,
    };
    assert_eq!(
        drive_job(input(&confirm)).unwrap_err().code,
        "prepare_identity_required"
    );
    let unsaved = Confirm {
        capacity_check: false,
        identity: Some(identity.clone()),
        card_backup: false,
    };
    assert_eq!(
        drive_job(input(&unsaved)).unwrap_err().code,
        "prepare_card_backup_required"
    );
    let confirm = Confirm {
        card_backup: true,
        ..unsaved.clone()
    };
    let job = drive_job(input(&confirm)).unwrap();
    let Operation::Clean { remove, .. } = &job.operation else {
        panic!("{:?}", job.operation);
    };
    assert_eq!(remove, &["maps", "version.txt"]);
    let report = run_on_device(
        &job,
        ImageFile::open(&image, 512).unwrap(),
        &mut |_, _, _| {},
    )
    .unwrap();
    assert_eq!(report.removed, ["maps"]);
    assert!(report.verify.is_clean(), "{:?}", report.verify);
    assert_eq!(
        files_on(&image),
        [
            "keep.txt",
            "maps",
            "maps/EEC",
            "maps/EEC/data.nds",
            "version.txt"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn map_archive_cannot_widen_what_clean_deletes() {
    let mut f = fixture();
    // A local import with the right maps/ folder and the user's music next to it.
    f.maps_zip = zip_of(&[
        ("maps/EEC/data.nds", &[0x4D; 1_000]),
        ("version.txt", b"2710\n"),
        ("Music/song.mp3", b"tune"),
    ]);
    let server = start_server(&f).await;
    let content = catalog(&f, &server);
    let env = env();
    let car = car("MST2_EU_VW_ZR_P0480T");
    let planned = plan_for(&content, &car, &[Goal::Maps], false).unwrap();
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id.clone(),
        car.train.clone(),
        vec![Goal::Maps],
        false,
        planned,
        &now(),
    );
    env.store.save(&mut record).unwrap();
    download(&env, &content, &record.id, true).await;
    let record = env.store.get(&record.id).unwrap();
    let (cache, _) = Cache::open(&env.cache_root).unwrap();
    let err = stage_drive(
        &record.plan.media.drives[0],
        &record,
        &content,
        &cache,
        &env.root.join("staging/0"),
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap_err();
    assert_eq!(err.code, "prepare_clean_unexpected");
    assert_eq!(err.params["path"], "Music");
    assert!(!env.root.join("staging/0").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn back_during_a_write_keeps_the_drive_uncounted() {
    let f = fixture();
    let server = start_server(&f).await;
    let content = catalog(&f, &server);
    let car = car("MST2_EU_VW_ZR_P0480T");
    let planned = plan_for(&content, &car, &[Goal::Maps], false).unwrap();
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id.clone(),
        car.train.clone(),
        vec![Goal::Maps],
        false,
        planned,
        &now(),
    );
    record.stage = PrepareStage::Drives;
    // What the writer started with.
    let started = record.clone();
    let written = DriveRecord {
        index: 0,
        label: Some("VW_MAPS".into()),
        size: Some(320 * MIB),
        manual: false,
        verified: true,
        at: now(),
    };
    // The user pressed Back while the card was being written.
    record.stage = PrepareStage::Download;
    assert_eq!(
        record
            .accept_drive(&started.plan, written.clone())
            .unwrap_err()
            .code,
        "prepare_stage_changed"
    );
    assert!(record.drives.is_empty());
    assert_eq!(record.stage, PrepareStage::Download);

    record.stage = PrepareStage::Drives;
    record.accept_drive(&started.plan, written.clone()).unwrap();
    assert_eq!(record.stage, PrepareStage::Steps);

    // A lost card is written again from the instructions step.
    let again = DriveRecord {
        label: Some("VW_MAPS_2".into()),
        ..written.clone()
    };
    record.accept_drive(&started.plan, again).unwrap();
    assert_eq!(record.stage, PrepareStage::Steps);
    assert_eq!(record.drives.len(), 1);
    assert_eq!(record.drives[0].label.as_deref(), Some("VW_MAPS_2"));

    record.finish(PrepareOutcome::Success, &now());
    assert!(!record.drives_writable());
    assert!(record.accept_drive(&started.plan, written).is_err());
}

#[test]
fn delphi_with_a_technisat_platform_is_refused() {
    let content = Content {
        families: vec![Family {
            id: "mib2_standard".into(),
            name: text("x"),
            prefixes: vec!["MST2".into()],
            suppliers: vec![],
            supported: true,
            media: None,
            sources: vec![],
            checked: date(),
            todo: None,
        }],
        ..Content::default()
    };
    let error = plan_for(&content, &car("MST2_EU_VW_ZR_P0480D"), &[Goal::Maps], false).unwrap_err();
    assert_eq!(error.code, "recipe_supplier_not_supported");
}

/// The third-party POI zips are listed without size or checksum, because the author replaces
/// them at the same address. They must still download, unpack and reach the card.
#[tokio::test(flavor = "multi_thread")]
async fn poi_without_size_or_checksum_reaches_the_card() {
    let f = fixture();
    let server = start_server(&f).await;
    let content = catalog(&f, &server);
    let env = env();

    let car = car("MHI2_ER_VWG11_K4526");
    let planned = plan_for(&content, &car, &[Goal::Poi], false).unwrap();
    assert_eq!(planned.media.drives.len(), 1);
    assert!(!planned.media.drives[0].sizes_complete);
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id.clone(),
        car.train.clone(),
        vec![Goal::Poi],
        false,
        planned,
        &now(),
    );
    env.store.save(&mut record).unwrap();

    download(&env, &content, &record.id, false).await;
    let record = env.store.get(&record.id).unwrap();
    assert_eq!(record.stage, PrepareStage::Drives);

    let planned = &record.plan.media.drives[0];
    let (cache, _) = Cache::open(&env.cache_root).unwrap();
    let staged = stage_drive(
        planned,
        &record,
        &content,
        &cache,
        &env.root.join("staging/0"),
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(staged.top_level, ["PersonalPOI", "metainfo2.txt"]);
    let image = env.root.join("stick.img");
    ImageFile::create(&image, 2304 * MIB, 512).unwrap();
    let stick = drive(&image, 2304 * MIB);
    let job = drive_job(JobInput {
        planned,
        drive: &stick,
        staged: &staged,
        confirm: &Confirm::default(),
        backup_markers: vec![],
        saved_backup: None,
        volume_id: 9,
    })
    .unwrap();
    assert!(matches!(&job.operation, Operation::Format { label, .. } if label == "VFLASH_EXT"));
    let report = run_on_device(
        &job,
        ImageFile::open(&image, 512).unwrap(),
        &mut |_, _, _| {},
    )
    .unwrap();
    assert!(report.verify.is_clean(), "{:?}", report.verify);
    assert_eq!(
        files_on(&image),
        [
            "PersonalPOI",
            "PersonalPOI/Package",
            "PersonalPOI/Package/0",
            "PersonalPOI/Package/0/default",
            "PersonalPOI/Package/0/default/poidata.db",
            "metainfo2.txt"
        ]
    );
    let rendered = steps(&record, &content, GuideLanguage::En).unwrap();
    assert!(
        rendered
            .iter()
            .any(|s| s.text == "Install the POI from VFLASH_EXT.")
    );
}

/// The pack goes from the catalog source to a card as the manual import menu expects it,
/// and its provenance travels with the images.
#[tokio::test(flavor = "multi_thread")]
async fn logo_pack_is_checked_and_reaches_the_card() {
    let f = fixture();
    let server = start_server(&f).await;
    let content = catalog(&f, &server);
    let env = env();

    let car = car("MHI2_ER_VWG11_K4526");
    let planned = plan_for(&content, &car, &[Goal::Logos], false).unwrap();
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id.clone(),
        car.train.clone(),
        vec![Goal::Logos],
        false,
        planned,
        &now(),
    );
    env.store.save(&mut record).unwrap();
    download(&env, &content, &record.id, true).await;
    let record = env.store.get(&record.id).unwrap();

    let planned = &record.plan.media.drives[0];
    let (cache, _) = Cache::open(&env.cache_root).unwrap();
    let staged = stage_drive(
        planned,
        &record,
        &content,
        &cache,
        &env.root.join("staging/0"),
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(staged.top_level, ["logos"]);
    let image = env.root.join("stick.img");
    ImageFile::create(&image, 2304 * MIB, 512).unwrap();
    let job = drive_job(JobInput {
        planned,
        drive: &drive(&image, 2304 * MIB),
        staged: &staged,
        confirm: &Confirm::default(),
        backup_markers: vec![],
        saved_backup: None,
        volume_id: 9,
    })
    .unwrap();
    let report = run_on_device(
        &job,
        ImageFile::open(&image, 512).unwrap(),
        &mut |_, _, _| {},
    )
    .unwrap();
    assert!(report.verify.is_clean(), "{:?}", report.verify);
    assert_eq!(
        files_on(&image),
        [
            "logos",
            "logos/ATTRIBUTION.txt",
            "logos/PROVENANCE.yaml",
            "logos/alpha.png"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn logo_pack_with_an_image_without_provenance_is_not_staged() {
    let f = fixture();
    let server = start_server(&f).await;
    let mut content = catalog(&f, &server);
    // Exercise the provenance check after transport integrity has succeeded.
    content
        .packages
        .iter_mut()
        .find(|p| p.id == "logos")
        .unwrap()
        .files[0]
        .sha256 = Some(sha(&logos_zip(true)));
    let env = env();
    let car = car("MHI2_ER_VWG11_K4526");
    let planned = plan_for(&content, &car, &[Goal::Logos], false).unwrap();
    let record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id.clone(),
        car.train.clone(),
        vec![Goal::Logos],
        false,
        planned,
        &now(),
    );

    let bad = env.root.join("logos.zip");
    std::fs::write(&bad, logos_zip(true)).unwrap();
    let (mut cache, _) = Cache::open(&env.cache_root).unwrap();
    cache
        .insert("logos", "logos.zip", &bad, &sha(&logos_zip(true)))
        .unwrap();

    let staging = env.root.join("staging/0");
    let error = stage_drive(
        &record.plan.media.drives[0],
        &record,
        &content,
        &cache,
        &staging,
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap_err();
    assert_eq!(error.code, "logopack_invalid");
    assert_eq!(
        error.params.get("first").unwrap(),
        "stray.png: no provenance entry"
    );
    assert!(!staging.exists(), "a refused tree is not left behind");
}

/// Stands in for diskutil or diskpart: the "volume" is a folder.
struct FolderVolume(PathBuf);

impl ExfatHost for FolderVolume {
    fn check_unmounted_backup(
        &mut self,
        markers: &[String],
        saved: Option<&Path>,
    ) -> Result<(), JobError> {
        vagflash_media::check_backup_saved_mounted(&self.0, markers, saved)?;
        Ok(())
    }

    fn confirm(&mut self, _: &vagflash_elevate::Job) -> Result<(), JobError> {
        Ok(())
    }

    fn erase(&mut self, _label: &str) -> Result<PathBuf, JobError> {
        std::fs::create_dir_all(self.0.join(".fseventsd"))?;
        Ok(self.0.clone())
    }

    fn remount_read_only(&mut self, root: &Path) -> Result<PathBuf, JobError> {
        Ok(root.to_owned())
    }

    fn eject(&mut self) -> bool {
        true
    }
}

/// MIB3 offline maps: an exFAT stick formatted by the OS, files copied through
/// the mount, junk swept and everything read back.
#[tokio::test(flavor = "multi_thread")]
async fn exfat_maps_go_through_the_os_formatter() {
    let f = fixture();
    let server = start_server(&f).await;
    let mut content = catalog(&f, &server);
    content.families.push(Family {
        id: "mib3_standard".into(),
        name: text("MIB3"),
        prefixes: vec!["MOI3".into()],
        suppliers: vec![],
        supported: true,
        media: None,
        sources: vec![],
        checked: date(),
        todo: None,
    });
    content.packages.push(package(
        "maps_mib3",
        PackageKind::Maps,
        "maps.zip",
        &f.maps_zip,
        server.url("/maps.zip"),
        "MOI3_*",
        Medium {
            role: MediumRole::Maps,
            filesystem: Filesystem::Exfat,
            min_size: None,
            max_size: None,
            cluster_size: None,
            mode: MediumMode::Format,
            replace: vec![],
        },
        "maps/install",
    ));
    let env = env();

    let car = car("MOI3_EU_SE_P0457L");
    let planned = plan_for(&content, &car, &[Goal::Maps], false).unwrap();
    assert_eq!(planned.media.drives.len(), 1);
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id.clone(),
        car.train.clone(),
        vec![Goal::Maps],
        false,
        planned,
        &now(),
    );
    env.store.save(&mut record).unwrap();
    download(&env, &content, &record.id, true).await;
    let record = env.store.get(&record.id).unwrap();

    let planned = &record.plan.media.drives[0];
    let (cache, _) = Cache::open(&env.cache_root).unwrap();
    let staged = stage_drive(
        planned,
        &record,
        &content,
        &cache,
        &env.root.join("staging/0"),
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap();
    let stick = drive(&env.root.join("unused.img"), 64 * 1024 * MIB);
    let job = drive_job(JobInput {
        planned,
        drive: &stick,
        staged: &staged,
        confirm: &Confirm::default(),
        backup_markers: vec![],
        saved_backup: None,
        volume_id: 9,
    })
    .unwrap();
    assert!(
        matches!(&job.operation, Operation::FormatExfat { label, .. } if label == "VFLASH_MAP"),
        "{:?}",
        job.operation
    );

    let volume = env.root.join("volume");
    let report = run_exfat(
        &job,
        &stick,
        &mut FolderVolume(volume.clone()),
        &mut |_, _, _| {},
    )
    .unwrap();
    assert!(report.verify.is_clean(), "{:?}", report.verify);
    assert!(volume.join("maps/EEC/data.nds").is_file());
    assert!(volume.join("version.txt").is_file());
    assert!(!volume.join(".fseventsd").exists());
    assert!(!volume.join("maps/.DS_Store").exists());
}

/// A Toolkit card for an SDHC slot refuses an SDXC card before anything is erased.
#[tokio::test(flavor = "multi_thread")]
async fn a_card_above_the_slot_limit_is_refused() {
    let f = fixture();
    let server = start_server(&f).await;
    let mut content = catalog(&f, &server);
    for p in &mut content.packages {
        if p.id == "toolbox" {
            p.medium.max_size = Some(32 * 1024 * MIB);
        }
    }
    let env = env();
    let car = car("MHI2_ER_VWG11_K4526");
    let planned = plan_for(&content, &car, &[Goal::Toolbox], false).unwrap();
    assert_eq!(planned.media.drives[0].max_size, Some(32 * 1024 * MIB));
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id.clone(),
        car.train.clone(),
        vec![Goal::Toolbox],
        false,
        planned,
        &now(),
    );
    env.store.save(&mut record).unwrap();
    download(&env, &content, &record.id, true).await;
    let record = env.store.get(&record.id).unwrap();
    let planned = &record.plan.media.drives[0];
    let (cache, _) = Cache::open(&env.cache_root).unwrap();
    let staged = stage_drive(
        planned,
        &record,
        &content,
        &cache,
        &env.root.join("staging/0"),
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap();
    let card = drive(&env.root.join("unused.img"), 64 * 1024 * MIB);
    let err = drive_job(JobInput {
        planned,
        drive: &card,
        staged: &staged,
        confirm: &Confirm::default(),
        backup_markers: vec![],
        saved_backup: None,
        volume_id: 9,
    })
    .unwrap_err();
    assert_eq!(err.code, "prepare_drive_too_large");
}

#[test]
fn imported_firmware_is_bound_to_the_job_train_and_verified_before_writing() {
    let content = vagflash_catalog::compile::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
    )
    .content;
    let env = env();
    let car = car("MST2_EU_VW_ZR_P0478T");
    let plan = plan_for(&content, &car, &[Goal::Firmware], false).unwrap();
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id,
        car.train,
        vec![Goal::Firmware],
        false,
        plan,
        &now(),
    );
    let (mut cache, _) = Cache::open(&env.cache_root).unwrap();
    let (pkg, name) = record.wanted_files().next().unwrap();
    let pkg = pkg.to_string();
    let name = record.cache_name(&pkg, name);
    assert_eq!(
        record.plan.recipe.target_build,
        vagflash_core::Build::parse("P0480T")
    );
    let out = env.root.join("firmware");
    for (supported, release, payload, error) in [
        ("MST2_EU_VW_ZR_*", "MST2_EU_VW_ZR_P0480T", "abc", None),
        (
            "MST2_EU_VW_ZR_*",
            "MST2_EU_VW_ZR_P0490T",
            "abc",
            Some("recipe_no_upgrade_path"),
        ),
        (
            "MST2_EU_SK_ZR_*",
            "MST2_EU_VW_ZR_P0480T",
            "abc",
            Some("firmware_train"),
        ),
        (
            "MST2_EU_VW_ZR_*",
            "MST2_US_VW_ZR_P0480T",
            "abc",
            Some("firmware_train"),
        ),
        (
            "MST2_EU_VW_ZR_*",
            "MST2_EU_VW_ZR_P0480D",
            "abc",
            Some("firmware_train"),
        ),
        (
            "MST2_EU_VW_ZR_*",
            "MST2_EU_VW_ZR_P0478T",
            "abc",
            Some("firmware_older"),
        ),
        (
            "MST2_EU_VW_ZR_*",
            "MST2_EU_VW_ZR_P0469T",
            "abc",
            Some("firmware_older"),
        ),
        (
            "MST2_EU_VW_ZR_*",
            "MST2_EU_VW_ZR_P0480T",
            "bad",
            Some("prepare_metainfo_mismatch"),
        ),
    ] {
        let meta = format!(
            "[common]\nrelease={release}\nMUVersion=0480\nSupportedTrains={supported}\n[File]\nFileName=app.bin\nFileSize=3\nCheckSum=a9993e364706816aba3e25717850c26c9cd0d89d\n"
        );
        let zip = zip_of(&[
            ("folder/metainfo2.txt", meta.as_bytes()),
            ("folder/app.bin", payload.as_bytes()),
        ]);
        let path = env.root.join("test.zip");
        std::fs::write(&path, &zip).unwrap();
        cache.insert(&pkg, &name, &path, &sha(&zip)).unwrap();
        let result = stage_drive(
            &record.plan.media.drives[0],
            &record,
            &content,
            &cache,
            &out,
            &AtomicBool::new(false),
            &mut |_, _| {},
        );
        assert_eq!(
            result.as_ref().err().map(|e| e.code.as_str()),
            error,
            "{result:?}"
        );
        assert_eq!(out.exists(), error.is_none());
        if error.is_none() {
            let staged = result.unwrap();
            let tiny = drive(&env.root.join("too-small.img"), 1);
            let err = drive_job(JobInput {
                planned: &record.plan.media.drives[0],
                drive: &tiny,
                staged: &staged,
                confirm: &Confirm::default(),
                backup_markers: vec![],
                saved_backup: None,
                volume_id: 1,
            })
            .unwrap_err();
            assert_eq!(err.code, "prepare_drive_too_small");
            let blob = cache.path_of(cache.get(&pkg, &name).unwrap());
            let mut changed = zip.clone();
            changed[0] ^= 1;
            std::fs::write(&blob, &changed).unwrap();
            assert_eq!(
                check_cache(
                    &record,
                    &content,
                    &cache,
                    &FailureLog::default(),
                    &AtomicBool::new(false)
                )
                .unwrap()
                .1
                .len(),
                1
            );
            assert_eq!(
                stage_drive(
                    &record.plan.media.drives[0],
                    &record,
                    &content,
                    &cache,
                    &out,
                    &AtomicBool::new(false),
                    &mut |_, _| {}
                )
                .unwrap_err()
                .code,
                "firmware_conflict"
            );
            std::fs::write(&path, &zip).unwrap();
            cache.insert(&pkg, &name, &path, &sha(&zip)).unwrap();
            assert_eq!(
                check_cache(
                    &record,
                    &content,
                    &cache,
                    &FailureLog::default(),
                    &AtomicBool::new(false)
                )
                .unwrap()
                .0
                .len(),
                1
            );
            let mut old = record.clone();
            old.train_before = "MST2_EU_VW_ZR_P0369T".into();
            let err = stage_drive(
                &old.plan.media.drives[0],
                &old,
                &content,
                &cache,
                &out,
                &AtomicBool::new(false),
                &mut |_, _| {},
            )
            .unwrap_err();
            assert_eq!(err.code, "firmware_series");
            assert!(!out.exists());
        }
    }
    record.id = uuid::Uuid::new_v4().to_string();
    assert_eq!(
        check_cache(
            &record,
            &content,
            &cache,
            &FailureLog::default(),
            &AtomicBool::new(false)
        )
        .unwrap()
        .1
        .len(),
        1
    );
}

#[test]
#[ignore = "requires the local radio package archives"]
fn local_radio_archives_stage_without_writing_a_device() {
    let content = vagflash_catalog::compile::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
    )
    .content;
    for (train, var, expected) in [
        (
            "MST2_EU_VW_ZR_P0480T",
            "VAG_LOGO_ZIP",
            "logos/109fm-1418.png",
        ),
        (
            "MHI2Q_ER_AUG22_P5092",
            "VAG_RSDB_ZIP",
            "mod/RSDB/VW_STL_DB.sqlite",
        ),
    ] {
        let env = env();
        let unit = car(train);
        let plan = plan_for(&content, &unit, &[Goal::Logos], false).unwrap();
        let mut record = JobRecord::new(
            uuid::Uuid::new_v4().to_string(),
            unit.id,
            unit.train,
            vec![Goal::Logos],
            false,
            plan,
            &now(),
        );
        record.logo_files = Some(vec!["109fm-1418.png".into()]);
        let (mut cache, _) = Cache::open(&env.cache_root).unwrap();
        let (pkg, name) = record.wanted_files().next().unwrap();
        let src = env.root.join("copy.zip");
        std::fs::copy(std::env::var(var).unwrap(), &src).unwrap();
        let digest = sha(&std::fs::read(&src).unwrap());
        cache.insert(pkg, name, &src, &digest).unwrap();
        assert!(
            check_cache(
                &record,
                &content,
                &cache,
                &FailureLog::default(),
                &AtomicBool::new(false)
            )
            .unwrap()
            .1
            .is_empty()
        );
        let out = env.root.join("card");
        stage_drive(
            &record.plan.media.drives[0],
            &record,
            &content,
            &cache,
            &out,
            &AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap();
        assert!(out.join(expected).is_file());
        if var == "VAG_RSDB_ZIP" {
            use vagflash_content::station::{LogoSize, inspect_ukrainian_base};
            assert_eq!(
                inspect_ukrainian_base(&out.join(expected), LogoSize::Mib2)
                    .unwrap()
                    .id,
                38
            );
            assert!(inspect_ukrainian_base(&out.join(expected), LogoSize::Mh2p).is_err());
            let copy = env.root.join("custom.sqlite");
            std::fs::copy(out.join(expected), &copy).unwrap();
            rusqlite::Connection::open(&copy)
                .unwrap()
                .execute(
                    "UPDATE DatabaseVersion SET versionRevision=versionRevision+1",
                    [],
                )
                .unwrap();
            let file =
                vagflash_app::prepare::radio::cache_audi_database(&mut cache, &record, &copy)
                    .unwrap();
            record.record_file(file);
            let stage = |record: &JobRecord| {
                stage_drive(
                    &record.plan.media.drives[0],
                    record,
                    &content,
                    &cache,
                    &out,
                    &AtomicBool::new(false),
                    &mut |_, _| {},
                )
            };
            stage(&record).unwrap();
            assert_eq!(
                std::fs::read(out.join(expected)).unwrap(),
                std::fs::read(&copy).unwrap()
            );
            record.id = uuid::Uuid::new_v4().to_string();
            assert_eq!(stage(&record).unwrap_err().code, "station_selected_missing");
        }
    }
}

#[test]
fn mh2p_database_built_from_a_backup_reaches_its_own_card() {
    use std::fs;
    use vagflash_app::prepare::radio;
    use vagflash_content::station::LogoSize;
    let env = env();
    let base = env.root.join("backup.sqlite");
    let output = env.root.join("VW_STL_DB.sqlite");
    let pack = env.root.join("logos.zip");
    let csv = env.root.join("stations.csv");
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(320, 240, image::Rgba([10, 50, 70, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let conn = rusqlite::Connection::open(&base).unwrap();
    conn.execute_batch("
        CREATE TABLE CountryRegionData(countryId INTEGER PRIMARY KEY, countryNameInternational TEXT);
        INSERT INTO CountryRegionData VALUES(77,'Ukraine');
        CREATE TABLE Stations(stationId INTEGER PRIMARY KEY, country INTEGER NOT NULL, ecc INTEGER NOT NULL, piSid INTEGER NOT NULL, linkedPi INTEGER NOT NULL, ensembleId INTEGER NOT NULL, scidi INTEGER NOT NULL, subChannelId INTEGER NOT NULL, frequency INTEGER NOT NULL, shortName TEXT NOT NULL, type TEXT NOT NULL, logoId INTEGER NOT NULL);
        INSERT INTO Stations VALUES(80000,77,228,24576,-1,-1,-1,-1,98500,'Other','FM',1000);
        CREATE TABLE StationLogos(logoId INTEGER PRIMARY KEY, country INTEGER, isOnPreset INTEGER, fileName TEXT, stationLogo BLOB);
        CREATE TABLE DatabaseVersion(versionRevision INTEGER,creationDate TEXT,regionCode TEXT);
        INSERT INTO DatabaseVersion VALUES(1,'2026-08-23','Europe');
    ").unwrap();
    conn.execute(
        "INSERT INTO StationLogos VALUES(1000,-1,NULL,'-1',?1)",
        [png.get_ref()],
    )
    .unwrap();
    drop(conn);
    let before = fs::read(&base).unwrap();
    let metadata = b"schema_version: 1
images:
  - file: alpha.png
    station: Alpha FM
    source_url: https://example.test/alpha
    basis: permission
    terms: Allowed by the station
    date: 2026-12-07
";
    fs::write(
        &pack,
        zip_of(&[
            ("repo/PROVENANCE.yaml", metadata),
            ("repo/logos/alpha.png", png.get_ref()),
        ]),
    )
    .unwrap();
    let build = |size| radio::build(&base, &csv, &pack, &output, &env.root, size);
    fs::write(&csv, "pi,frequency,ps\n6000,98.5,Alpha FM\n").unwrap();
    assert_eq!(
        build(LogoSize::Mib2).err().unwrap().code,
        "station_invalid_base"
    );
    assert_eq!(
        build(LogoSize::Mh2p).err().unwrap().code,
        "station_ambiguous"
    );
    assert!(!output.exists());
    fs::write(
        &csv,
        "pi,frequency,ps\n6000,98.6,Alpha FM\n,99.9,Missing\n7001,99.9,Ignored\n",
    )
    .unwrap();
    let result = build(LogoSize::Mh2p).unwrap();
    assert_eq!(
        (
            result.logos,
            result.stations,
            result.missing_pi,
            result.revision.as_str()
        ),
        (1, 1, 1, "2")
    );
    assert_eq!(
        build(LogoSize::Mh2p).err().unwrap().code,
        "station_output_exists"
    );
    assert_eq!(fs::read(&base).unwrap(), before);
    let content = vagflash_catalog::compile::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
    )
    .content;
    let unit = car("MH2p_ER_AUG35_P2873");
    let plan = plan_for(&content, &unit, &[Goal::Logos], false).unwrap();
    let mut record = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        unit.id,
        unit.train,
        vec![Goal::Logos],
        false,
        plan,
        &now(),
    );
    let (mut cache, _) = Cache::open(&env.cache_root).unwrap();
    let (pkg, name) = record.wanted_files().next().unwrap();
    assert_eq!(pkg, "mh2p_rsdb");
    let digest = sha(&fs::read(&output).unwrap());
    cache
        .insert(pkg, &record.cache_name(pkg, name), &output, &digest)
        .unwrap();
    let card = env.root.join("card");
    let staged = stage_drive(
        &record.plan.media.drives[0],
        &record,
        &content,
        &cache,
        &card,
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(staged.top_level, ["VW_STL_DB.sqlite"]);
    let db = rusqlite::Connection::open(card.join("VW_STL_DB.sqlite")).unwrap();
    let data:Vec<u8>=db.query_row("SELECT stationLogo FROM StationLogos JOIN Stations USING (logoId) WHERE Stations.country=77 AND frequency=98600 AND shortName='Alpha FM'",[],|r|r.get(0)).unwrap();
    assert_eq!(
        image::load_from_memory(&data)
            .unwrap()
            .into_rgba8()
            .dimensions(),
        (320, 240)
    );
    assert!(
        steps(&record, &content, GuideLanguage::Uk)
            .unwrap()
            .iter()
            .any(|s| s.procedure == "logos/mh2p-station-db")
    );
    record.id = uuid::Uuid::new_v4().to_string();
    assert_eq!(
        check_cache(
            &record,
            &content,
            &cache,
            &FailureLog::default(),
            &AtomicBool::new(false)
        )
        .unwrap()
        .1
        .len(),
        1
    );
}

#[tokio::test]
#[ignore = "downloads the pinned Toolbox release from GitHub"]
async fn technisat_release_downloads_and_stages_without_a_device() {
    let content = vagflash_catalog::compile::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
    )
    .content;
    let env = env();
    let unit = car("MST2_EU_VW_ZR_P0480T");
    let plan = plan_for(&content, &unit, &[Goal::Toolbox], false).unwrap();
    assert_eq!(plan.recipe.packages[0].id, "olli991_toolbox_v1_5_1");
    let mut job = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        unit.id,
        unit.train,
        vec![Goal::Toolbox],
        false,
        plan,
        &now(),
    );
    env.store.save(&mut job).unwrap();
    download(&env, &content, &job.id, true).await;
    let record = env.store.get(&job.id).unwrap();
    assert_eq!(record.stage, PrepareStage::Drives);
    let (cache, _) = Cache::open(&env.cache_root).unwrap();
    let card = env.root.join("card");
    stage_drive(
        &record.plan.media.drives[0],
        &record,
        &content,
        &cache,
        &card,
        &AtomicBool::new(false),
        &mut |_, _| {},
    )
    .unwrap();
    assert!(card.join("metainfo2.txt").is_file());
    assert!(card.join("toolbox").is_dir());
}

#[test]
fn resumed_firmware_requires_the_same_unit_and_the_next_documented_step() {
    let mut content = vagflash_catalog::compile::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
    )
    .content;
    let car = car("MST2_EU_VW_ZR_P0478T");
    let plan = plan_for(&content, &car, &[Goal::Firmware], false).unwrap();
    let mut job = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id.clone(),
        car.train.clone(),
        vec![Goal::Firmware],
        false,
        plan,
        &now(),
    );
    let tmp = tempfile::tempdir().unwrap();
    let store = JobStore::new(tmp.path());
    store.save(&mut job).unwrap();
    let mut saved = store.get(&job.id).unwrap();
    saved.validate_recipe(&content, &car).unwrap();
    let mut changed = car.clone();
    changed.mu_version = Some("MU0480".into());
    assert!(saved.validate_recipe(&content, &changed).is_err());
    changed.mu_version = None;
    changed.brand = Some(Brand::Seat);
    assert!(saved.validate_recipe(&content, &changed).is_err());
    changed.brand = car.brand;
    changed.train = "MST2_EU_VW_ZR_P0369T".into();
    saved.train_before = changed.train.clone();
    assert!(saved.validate_recipe(&content, &changed).is_err());
    saved.train_before = car.train.clone();
    saved.plan.recipe.target_build = vagflash_core::Build::parse("P0481T");
    assert!(saved.validate_recipe(&content, &car).is_err());
    content
        .builds
        .iter_mut()
        .find(|b| b.train == "MST2_EU_VW_ZR" && b.code() == "P0478T")
        .unwrap()
        .firmware
        .as_mut()
        .unwrap()
        .transitions
        .clear();
    assert!(job.validate_recipe(&content, &car).is_err());
}

#[test]
fn alpine_navigation_modkit_and_stock_firmware_are_not_interchangeable() {
    let mut content = vagflash_catalog::compile::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
    )
    .content;
    // Use a tiny ZIP fixture in place of the large 7z, preserving the real markers.
    let maps = content
        .packages
        .iter_mut()
        .find(|p| p.id == "mh2p_maps_eu_p810")
        .unwrap();
    maps.files[0].name = "maps.zip".into();
    maps.files[0].size = None;
    let navigation = zip_of(&[
        ("Data/NavDB.UKR_1180/test", b"map"),
        ("Meta/multiset.mnf", b"metadata"),
        ("Meta/NavDB.UKR_1180/NavDB/810.152.0.mnf", b"metadata"),
    ]);
    let mods = zip_of(&[
        ("Data/test", b"test"),
        ("Mods/test", b"test"),
        ("Meta/auto.mnf", b"a"),
        ("Meta/auto.mnf.cks", b"b"),
        ("Meta/auto.mnf_cks_S.sig", b"c"),
        ("Meta/MMX2P_POSTSCRIPT", b"d"),
    ]);
    let env = env();
    let (mut cache, _) = Cache::open(&env.cache_root).unwrap();
    for goal in [Goal::Toolbox, Goal::Maps, Goal::Firmware] {
        let user = car(if goal == Goal::Firmware {
            "MST2_EU_VW_ZR_P0478T"
        } else {
            "MH2p_ER_VWG36_P2869"
        });
        let plan = plan_for(&content, &user, &[goal], false).unwrap();
        let record = JobRecord::new(
            uuid::Uuid::new_v4().to_string(),
            user.id,
            user.train,
            vec![goal],
            false,
            plan,
            &now(),
        );
        let (pkg, file) = record.wanted_files().next().unwrap();
        let name = record.cache_name(pkg, file);
        for (bytes, accept) in [
            (navigation.as_slice(), goal == Goal::Maps),
            (mods.as_slice(), goal == Goal::Toolbox),
            (&b"PK\x03\x04corrupt"[..], false),
        ] {
            let path = env.root.join("fixture.zip");
            std::fs::write(&path, bytes).unwrap();
            cache.insert(pkg, &name, &path, &sha(bytes)).unwrap();
            let out = env.root.join("stage");
            let result = stage_drive(
                &record.plan.media.drives[0],
                &record,
                &content,
                &cache,
                &out,
                &AtomicBool::new(false),
                &mut |_, _| {},
            );
            assert_eq!(result.is_ok(), accept, "{goal:?}: {result:?}");
            assert_eq!(out.exists(), accept);
        }
    }
}

/// VAG_TOOLBOX_DIR contains the original GitHub ZIPs, named as below.
/// Exercise the normal plan, cache and staging code without a device.
#[test]
#[ignore = "requires local copies of the upstream M.I.B., jilleb and olli991 archives"]
fn toolbox_release_layouts_match_the_real_catalog() {
    let content = vagflash_catalog::compile::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
    )
    .content;
    let root = PathBuf::from(std::env::var_os("VAG_TOOLBOX_DIR").unwrap());
    for (train, expert, archive, package) in [
        (
            "MHI2_ER_VWG11_K4526",
            false,
            "mib.zip",
            "mib_toolbox_v3_6_0",
        ),
        (
            "MHI2Q_ER_AUG22_P5092",
            true,
            "jilleb.zip",
            "jilleb_mib2_toolbox_v4_1",
        ),
        (
            "MST2_EU_VW_ZR_P0480T",
            false,
            "olli.zip",
            "olli991_toolbox_v1_5_1",
        ),
    ] {
        let env = env();
        let mut unit = car(train);
        if train.starts_with("MHI2Q") {
            unit.brand = Some(Brand::Audi);
        }
        let plan = plan_for(&content, &unit, &[Goal::Toolbox], expert).unwrap();
        let mut record = JobRecord::new(
            uuid::Uuid::new_v4().to_string(),
            unit.id,
            unit.train,
            vec![Goal::Toolbox],
            expert,
            plan,
            &now(),
        );
        let (mut cache, _) = Cache::open(&env.cache_root).unwrap();
        let (pkg, file) = record.wanted_files().next().unwrap();
        assert_eq!(pkg, package);
        let copy = env.root.join("source.zip");
        std::fs::copy(root.join(archive), &copy).unwrap();
        let digest = sha(&std::fs::read(&copy).unwrap());
        cache.insert(pkg, file, &copy, &digest).unwrap();
        let (present, missing) = check_cache(
            &record,
            &content,
            &cache,
            &FailureLog::default(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(missing.is_empty(), "{archive}");
        assert_eq!(present[0].verified, archive != "mib.zip");
        record.files = present;
        let card = env.root.join("card");
        stage_drive(
            &record.plan.media.drives[0],
            &record,
            &content,
            &cache,
            &card,
            &AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap_or_else(|e| panic!("{archive}: {e:?}"));
        assert!(card.join("metainfo2.txt").is_file());
    }
}

#[tokio::test]
#[ignore = "downloads the pinned public POI, logo and Delphi station database ZIPs"]
async fn delphi_direct_packages_stage_without_a_device() {
    let content = vagflash_catalog::compile::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
    )
    .content;
    let mut unit = car("MST2_EU_VW_E0220D");
    unit.navigation = Some(true);
    unit.mu_version = Some("MU0624".into());
    unit.hardware_part_number = Some("3Q0035846".into());
    for goal in [Goal::Poi, Goal::Logos, Goal::StationDatabase] {
        let env = env();
        unit.hardware_version = Some("820".into());
        let plan = plan_for(&content, &unit, &[goal], false).unwrap();
        let mut job = JobRecord::new(
            uuid::Uuid::new_v4().to_string(),
            unit.id.clone(),
            unit.train.clone(),
            vec![goal],
            false,
            plan,
            &now(),
        );
        env.store.save(&mut job).unwrap();
        download(&env, &content, &job.id, true).await;
        job = env.store.get(&job.id).unwrap();
        let (cache, _) = Cache::open(&env.cache_root).unwrap();
        if goal == Goal::Logos {
            job.select_logos(&content, vec!["109fm-1418.png".into()])
                .unwrap();
        }
        let card = env.root.join("card");
        stage_drive(
            &job.plan.media.drives[0],
            &job,
            &content,
            &cache,
            &card,
            &AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap();
        assert!(
            card.join(match goal {
                Goal::Poi => "PersonalPOI/MIB2DE/metainfo2.txt",
                Goal::Logos => "logos",
                _ => "STD_DE/metainfo2.txt",
            })
            .exists()
        );
    }
}

#[tokio::test]
async fn same_package_failover_and_cache_repair() {
    let f = fixture();
    let server = start_server(&f).await;
    let content = catalog(&f, &server);
    let env = env();
    let unit = car("MHI2_ER_VWG11_K4526");
    let plan = plan_for(&content, &unit, &[Goal::Logos], false).unwrap();
    let job = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        unit.id,
        unit.train,
        vec![Goal::Logos],
        false,
        plan,
        &now(),
    );
    let missing = || {
        let (cache, _) = Cache::open(&env.cache_root).unwrap();
        check_cache(
            &job,
            &content,
            &cache,
            &FailureLog::default(),
            &AtomicBool::new(false),
        )
        .unwrap()
        .1
    };
    let mut item = missing().remove(0);
    let good = item.order.fetch[0].clone();
    item.order.fetch[0].url = server.url("/missing");
    let downloader = Downloader::new(client().unwrap(), 1);
    let lock = Mutex::new(());
    let failures = Mutex::new(FailureLog::default());
    let (tx, _) = watch::channel(Progress::default());
    let control = Control::new();
    macro_rules! run {
        () => {
            fetch(
                &downloader,
                &env.cache_root,
                &lock,
                &item,
                &failures,
                &control,
                &tx,
            )
        };
    }
    assert!(matches!(run!().await, Fetched::Failed(_)));
    item.order.fetch.push(good);
    assert!(matches!(run!().await, Fetched::Done(_)));
    assert!(missing().is_empty());
    let (cache, _) = Cache::open(&env.cache_root).unwrap();
    let blob = cache.path_of(cache.get("logos", "logos.zip").unwrap());
    std::fs::write(blob, vec![0; f.logos_zip.len()]).unwrap();
    assert_eq!(missing().len(), 1);
    assert!(matches!(run!().await, Fetched::Done(_)));
    assert!(missing().is_empty());
}

#[path = "prepare_flow/journey.rs"]
mod journey;
