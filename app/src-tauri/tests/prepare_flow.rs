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
use vagflash_app::prepare::record::{DriveRecord, JobRecord, JobStore, PrepareStage, now};
use vagflash_app::prepare::stage::{Confirm, JobInput, drive_job, stage_drive};
use vagflash_app::prepare::steps::{GuideLanguage, StepPart, steps};
use vagflash_catalog::Content;
use vagflash_catalog::types::*;
use vagflash_core::compat::PackageKind as CoreKind;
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
        },
        requires: vec![],
        medium,
        procedure: Some(procedure.into()),
        expert_only: false,
        warnings: vec![],
        expect: vec![],
        logo_pack: None,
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

/// Download stage: everything comes from the local server into the cache.
async fn download(env: &Env, content: &Content, job_id: &str, expect_verified: bool) {
    let lock = Mutex::new(());
    let failures = Mutex::new(FailureLog::default());
    let record = env.store.get(job_id).unwrap();
    let (present, missing) = {
        let (cache, _) = Cache::open(&env.cache_root).unwrap();
        check_cache(&record, content, &cache, &FailureLog::default()).unwrap()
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
    let (present, missing) = check_cache(&record, content, &cache, &FailureLog::default()).unwrap();
    assert_eq!((present.len(), missing.len()), (1, 0));
}

fn kind_of(record: &JobRecord) -> impl Fn(&str) -> Option<CoreKind> + '_ {
    |id| {
        record
            .plan
            .recipe
            .packages
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.kind)
    }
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
        &kind_of(&record),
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
    assert!(matches!(&job.operation, Operation::Format { label, .. } if label == "VAGFIX_TB"));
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
                "Insert VAGFIX_TB and install toolbox 1.0."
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
        &kind_of(&record),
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
    let confirm = Confirm {
        capacity_check: false,
        identity: Some(identity),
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

#[test]
fn delphi_units_are_refused_by_name() {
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
        &kind_of(&record),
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
    assert!(matches!(&job.operation, Operation::Format { label, .. } if label == "VAGFIX_EXT"));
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
            .any(|s| s.text == "Install the POI from VAGFIX_EXT.")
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
        &kind_of(&record),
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
    let content = catalog(&f, &server);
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
        &kind_of(&record),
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
        &kind_of(&record),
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
        matches!(&job.operation, Operation::FormatExfat { label, .. } if label == "VAGFIX_MAP"),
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
        &kind_of(&record),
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
