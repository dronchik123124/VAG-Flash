use vagflash_app::garage::{CarInput, Garage};
use vagflash_app::prepare::journey::{Journey, confirm};
use vagflash_app::prepare::plan::{Goal, plan_for};
use vagflash_app::prepare::record::{
    DriveRecord, JobRecord, JobStore, PrepareOutcome, PrepareStage, now,
};
use vagflash_catalog::types::{Brand, TransitionStatus};

#[test]
fn two_intermediates_survive_restart_and_require_exact_observations() {
    let root = tempfile::tempdir().unwrap();
    let mut content = vagflash_catalog::compile::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
    )
    .content;
    let garage = Garage::new(root.path());
    let car = garage
        .create(CarInput {
            name: "Test".into(),
            train: "MHI2_ER_SKG11_P0260".into(),
            mu_version: Some("0200".into()),
            brand: Some(Brand::Skoda),
            model: None,
            year: None,
            hardware_part_number: None,
            hardware_version: None,
            navigation: None,
            nav_button: None,
            notes: String::new(),
            component_versions: Default::default(),
        })
        .unwrap();
    for build in content
        .builds
        .iter_mut()
        .filter(|b| b.train == "MHI2_ER_SKG11")
    {
        let code = build.code();
        if let Some(info) = build.firmware.as_mut() {
            for edge in &mut info.transitions {
                if code == "P0260" && edge.to == "P2104" {
                    edge.status = TransitionStatus::Documented;
                }
                if code == "P2104" && edge.to == "K3343" {
                    edge.to = "P3260".into();
                }
            }
        }
    }
    let route = Journey::start(&content, &car).unwrap();
    assert_eq!(route.route.len(), 3);
    let mut job = JobRecord::new(
        uuid::Uuid::new_v4().to_string(),
        car.id.clone(),
        car.train.clone(),
        vec![Goal::Firmware],
        false,
        plan_for(&content, &car, &[Goal::Firmware], false).unwrap(),
        &now(),
    );
    job.mu_before = car.mu_version.clone();
    job.journey = Some(route.clone());
    // A catalog that only rechecked its sources keeps the route.
    let mut rechecked = content.clone();
    for build in &mut rechecked.builds {
        build.checked = vagflash_catalog::types::Date::parse("2027-01-01").unwrap();
        if let Some(info) = build.firmware.as_mut() {
            for edge in &mut info.transitions {
                for citation in &mut edge.sources {
                    citation.url = format!("{}#rechecked", citation.url);
                }
            }
        }
    }
    assert_ne!(Journey::start(&rechecked, &car).unwrap().route, route.route);
    job.validate_recipe(&rechecked, &car).unwrap();
    let mut changed = car.clone();
    changed.hardware_version = Some("H22".into());
    assert!(job.validate_recipe(&content, &changed).is_err());
    let mut revoked = content.clone();
    revoked
        .builds
        .retain(|b| !(b.train == "MHI2_ER_SKG11" && b.code() == "P3260"));
    assert!(job.validate_recipe(&revoked, &car).is_err());
    // One transition withdrawn while both of its builds stay listed.
    let mut withdrawn = content.clone();
    for build in withdrawn
        .builds
        .iter_mut()
        .filter(|b| b.train == "MHI2_ER_SKG11" && b.code() == "P2104")
    {
        for edge in &mut build.firmware.as_mut().unwrap().transitions {
            if edge.to == "P3260" {
                edge.status = TransitionStatus::Blocked;
            }
        }
    }
    assert!(
        withdrawn
            .builds
            .iter()
            .any(|b| b.train == "MHI2_ER_SKG11" && b.code() == "P3260")
    );
    assert!(job.validate_recipe(&withdrawn, &car).is_err());
    for (index, release) in route.route.iter().enumerate() {
        let store = JobStore::new(root.path());
        let mu = release.mu.as_deref().unwrap();
        store.save(&mut job).unwrap();
        let id = job.id.clone();
        let submit = |t: &str, m: &str| confirm(&store, &garage, &content, &id, &car.id, t, m);
        assert!(submit(&release.train, mu).is_err());
        let (mut cache, _) = super::Cache::open(root.path().join("cache")).unwrap();
        let (package, name) = job.wanted_files().next().unwrap();
        let name = job.cache_name(package, name);
        let (files, missing) = super::check_cache(
            &job,
            &content,
            &cache,
            &super::FailureLog::default(),
            &super::AtomicBool::new(false),
        )
        .unwrap();
        assert!(files.is_empty());
        assert_eq!(missing.len(), 1);
        let meta = format!(
            "[common]\nrelease={}\nMUVersion={}\nSupportedTrains=MHI2_ER_SKG11_*\n[File]\nFileName=app.bin\nFileSize=3\nCheckSum=a9993e364706816aba3e25717850c26c9cd0d89d\n",
            release.train,
            mu.trim_start_matches("MU")
        );
        let bytes = super::zip_of(&[("metainfo2.txt", meta.as_bytes()), ("app.bin", b"abc")]);
        let path = root.path().join("stage.zip");
        std::fs::write(&path, &bytes).unwrap();
        cache
            .insert(package, &name, &path, &super::sha(&bytes))
            .unwrap();
        let (files, missing) = super::check_cache(
            &job,
            &content,
            &cache,
            &super::FailureLog::default(),
            &super::AtomicBool::new(false),
        )
        .unwrap();
        assert!(missing.is_empty());
        job.files = files;
        job.stage = PrepareStage::Drives;
        let planned = &job.plan.media.drives[0];
        let staged = super::stage_drive(
            planned,
            &job,
            &content,
            &cache,
            &root.path().join(&id),
            &super::AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap();
        let image = root.path().join(format!("{index}.img"));
        let size = 2304 * super::MIB;
        super::ImageFile::create(&image, size, 512).unwrap();
        let writer = super::drive_job(super::JobInput {
            planned,
            drive: &super::drive(&image, size),
            staged: &staged,
            confirm: &super::Confirm::default(),
            backup_markers: vec![],
            saved_backup: None,
            volume_id: 7,
        })
        .unwrap();
        let report = super::run_on_device(
            &writer,
            super::ImageFile::open(&image, 512).unwrap(),
            &mut |_, _, _| {},
        )
        .unwrap();
        assert!(report.verify.is_clean());
        assert!(super::files_on(&image).contains(&"metainfo2.txt".to_owned()));
        for language in [super::GuideLanguage::En, super::GuideLanguage::Uk] {
            assert!(!super::steps(&job, &content, language).unwrap().is_empty());
        }
        // Nothing is confirmed while the drive is not recorded.
        store.save(&mut job).unwrap();
        assert!(submit(&release.train, mu).is_err());
        assert!(super::written_cleanly(&report));
        let plan = job.plan.clone();
        job.accept_drive(
            &plan,
            DriveRecord {
                index: 0,
                label: None,
                size: Some(size),
                manual: false,
                verified: true,
                at: now(),
            },
        )
        .unwrap();
        assert_eq!(job.stage, PrepareStage::Steps);
        // A rewrite drops the earlier card until the new one verifies.
        let mut rewrite = job.clone();
        rewrite.forget_drive(&plan, 0).unwrap();
        assert!(rewrite.drives.is_empty());
        assert_eq!(rewrite.stage, PrepareStage::Drives);
        store.save(&mut rewrite).unwrap();
        assert!(submit(&release.train, mu).is_err());
        job.finish(PrepareOutcome::Failed, &now());
        vagflash_app::prepare::journey::retry(&mut job, &content, &garage.get(&car.id).unwrap())
            .unwrap();
        assert_eq!(job.stage, PrepareStage::Steps);
        assert!(
            vagflash_app::prepare::journey::retry(
                &mut job,
                &content,
                &garage.get(&car.id).unwrap()
            )
            .is_err()
        );
        store.save(&mut job).unwrap();
        assert!(submit(&job.train_before, mu).is_err());
        assert!(submit(&release.train, "9999").is_err());
        if index < 2 {
            assert!(submit("MHI2_ER_SKG11_K3343", "1433").is_err());
        }
        assert_eq!(garage.get(&car.id).unwrap().train, job.train_before);
        let parent = id.clone();
        job = submit(&release.train, mu).unwrap();
        if index == 0 {
            // A crash after the child was saved and before the parent was
            // finished; the parent then picked up another failure.
            let child = job.id.clone();
            let mut stuck = store.get(&parent).unwrap();
            stuck.outcome = None;
            stuck.finished = None;
            stuck.stage = PrepareStage::Steps;
            stuck
                .journey
                .as_mut()
                .unwrap()
                .failures
                .push("job_save_failed".into());
            store.save(&mut stuck).unwrap();
            // The Garage was edited meanwhile; the recorded step still closes.
            let edited = |hardware: Option<&str>| {
                let now = garage.get(&car.id).unwrap();
                garage
                    .update(
                        &car.id,
                        CarInput {
                            name: now.name,
                            train: now.train,
                            mu_version: now.mu_version,
                            brand: now.brand,
                            model: now.model,
                            year: now.year,
                            hardware_part_number: now.hardware_part_number,
                            hardware_version: hardware.map(Into::into),
                            navigation: now.navigation,
                            nav_button: now.nav_button,
                            notes: now.notes,
                            component_versions: now.component_versions,
                        },
                    )
                    .unwrap();
            };
            edited(Some("H22"));
            job = submit(&release.train, mu).unwrap();
            assert_eq!(job.id, child);
            edited(None);
        }
        assert_eq!(
            Garage::new(root.path()).get(&car.id).unwrap().train,
            release.train
        );
        assert_eq!(
            store.get(&id).unwrap().outcome,
            Some(PrepareOutcome::Success)
        );
        assert!(submit(&release.train, mu).is_err());
        job = JobStore::new(root.path()).get(&job.id).unwrap();
        if index < 2 {
            assert_eq!(job.stage, PrepareStage::Download);
            let journey = job.journey.as_ref().unwrap();
            assert_eq!(journey.completed.len(), index + 1);
            // The failed attempt belongs to the parent stage only.
            assert!(journey.attempts.is_empty() && journey.failures.is_empty());
            let parent = store.get(&parent).unwrap();
            assert_eq!(parent.journey.unwrap().attempts.len(), 1);
        }
    }
    assert_eq!(job.stage, PrepareStage::Done);
    assert_eq!(JobStore::new(root.path()).list().len(), 3);
}
