#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::Cursor;
use std::path::Path;

use image::{ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use vagflash_content::logopack::{
    ATTRIBUTION_FILE, LogoPackError, PROVENANCE_FILE, build_card, validate_card, validate_source,
};
use vagflash_content::station::LogoSize;

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    RgbaImage::from_pixel(w, h, Rgba([200, 30, 30, 255]))
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

const ENTRIES: &str = "schema_version: 1
images:
  - file: alpha.png
    station: Alpha FM
    source_url: https://example.test/alpha
    basis: permission
    terms: Allowed by the station, stated by the repository owner on 2026-12-07
    date: 2026-12-07
  - file: beta.png
    station: Beta Radio
    source_url: https://example.test/beta
    basis: license
    terms: CC BY 4.0
    attribution: Example Author, via Example Commons
    date: 2026-12-07
";

fn repo(dir: &Path, yaml: &str, files: &[(&str, Vec<u8>)]) {
    fs::create_dir_all(dir.join("logos")).unwrap();
    fs::write(dir.join(PROVENANCE_FILE), yaml).unwrap();
    for (name, bytes) in files {
        fs::write(dir.join("logos").join(name), bytes).unwrap();
    }
}

fn good_repo(dir: &Path) {
    repo(
        dir,
        ENTRIES,
        &[("alpha.png", png(400, 300)), ("beta.png", png(160, 120))],
    );
}

fn problems(error: LogoPackError) -> Vec<String> {
    assert_eq!(error.code(), "logopack_invalid", "{error}");
    error.problems().to_vec()
}

#[test]
fn a_complete_pack_validates_and_builds_a_card_tree() {
    let dir = tempfile::tempdir().unwrap();
    let (src, out) = (dir.path().join("repo"), dir.path().join("card"));
    good_repo(&src);
    assert_eq!(validate_source(&src).unwrap().images.len(), 2);

    let report = build_card(&src, &out, LogoSize::Mib2).unwrap();
    assert_eq!(report.images, 2);
    for name in ["alpha.png", "beta.png"] {
        let img = image::open(out.join("logos").join(name)).unwrap();
        assert_eq!((img.width(), img.height()), (160, 120), "{name}");
    }
    assert!(out.join("logos").join(PROVENANCE_FILE).is_file());
    let credits = fs::read_to_string(out.join("logos").join(ATTRIBUTION_FILE)).unwrap();
    assert!(credits.contains("Alpha FM") && credits.contains("Credit: Example Author"));
    assert!(!credits.contains("Credit: \n"));

    assert_eq!(validate_card(&out, LogoSize::Mib2).unwrap().images.len(), 2);
}

#[test]
fn an_image_without_provenance_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    repo(
        dir.path(),
        ENTRIES,
        &[
            ("alpha.png", png(160, 120)),
            ("beta.png", png(160, 120)),
            ("gamma.png", png(160, 120)),
        ],
    );
    let list = problems(validate_source(dir.path()).unwrap_err());
    assert_eq!(list, ["gamma.png: no provenance entry"]);

    let out = dir.path().join("card");
    assert!(build_card(dir.path(), &out, LogoSize::Mib2).is_err());
    assert!(!out.exists(), "nothing is written for a refused pack");
}

#[test]
fn an_entry_without_an_image_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    repo(dir.path(), ENTRIES, &[("alpha.png", png(160, 120))]);
    assert_eq!(
        problems(validate_source(dir.path()).unwrap_err()),
        ["beta.png: listed but there is no such image"]
    );
}

#[test]
fn entries_must_be_complete() {
    let yaml = "schema_version: 1
images:
  - file: alpha.png
    station: ' '
    source_url: ftp://example.test/a
    basis: license
    terms: CC BY 4.0
    date: 2026-02-31
  - file: ALPHA.png
    station: Again
    source_url: https://example.test/a
    basis: public_domain
    terms: Published before copyright existed
    date: 2026-12-07
  - file: ../up.png
    station: Up
    source_url: https://example.test/a
    basis: license
    terms: CC0 1.0
    date: 2026-12-07
";
    let dir = tempfile::tempdir().unwrap();
    repo(dir.path(), yaml, &[("alpha.png", png(160, 120))]);
    let list = problems(validate_source(dir.path()).unwrap_err());
    let has = |needle: &str| list.iter().any(|p| p.contains(needle));
    assert!(has("alpha.png: station is empty"), "{list:?}");
    assert!(
        has("alpha.png: source_url must be an http(s) address"),
        "{list:?}"
    );
    assert!(
        has("alpha.png: date \"2026-02-31\" is not YYYY-MM-DD"),
        "{list:?}"
    );
    assert!(
        has("alpha.png: a licence needs an attribution line"),
        "{list:?}"
    );
    assert!(
        has("ALPHA.png: listed but there is no such image") || has("ALPHA.png: listed twice"),
        "{list:?}"
    );
    assert!(has("\"../up.png\": file must be a plain name"), "{list:?}");
    // CC0 needs no credit.
    assert!(
        !list
            .iter()
            .any(|p| p.starts_with("\"../up.png\": a licence")),
        "{list:?}"
    );
}

#[test]
fn unknown_fields_and_bad_yaml_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    for yaml in [
        "schema_version: 1\nimages: []\nextra: 1\n",
        "images: [",
        "schema_version: 1\nimages:\n  - file: a.png\n",
    ] {
        repo(dir.path(), yaml, &[]);
        let error = validate_source(dir.path()).unwrap_err();
        assert_eq!(error.code(), "logopack_parse", "{yaml}");
    }
    fs::remove_file(dir.path().join(PROVENANCE_FILE)).unwrap();
    assert_eq!(
        validate_source(dir.path()).unwrap_err().code(),
        "logopack_missing_file"
    );
}

#[test]
fn other_files_in_the_logos_folder_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    good_repo(dir.path());
    fs::write(dir.path().join("logos/notes.txt"), b"x").unwrap();
    fs::create_dir(dir.path().join("logos/sub")).unwrap();
    let list = problems(validate_source(dir.path()).unwrap_err());
    assert!(list.iter().any(|p| p.starts_with("notes.txt")), "{list:?}");
    assert!(list.iter().any(|p| p.starts_with("sub")), "{list:?}");
}

#[test]
fn a_card_tree_is_checked_again_after_download() {
    let dir = tempfile::tempdir().unwrap();
    let (src, out) = (dir.path().join("repo"), dir.path().join("card"));
    good_repo(&src);
    build_card(&src, &out, LogoSize::Mib2).unwrap();
    let logos = out.join("logos");

    // A wrong size, a picture without alpha, an image added after the build.
    fs::write(logos.join("alpha.png"), png(320, 240)).unwrap();
    let mut rgb = Cursor::new(Vec::new());
    RgbImage::from_pixel(160, 120, Rgb([1, 2, 3]))
        .write_to(&mut rgb, ImageFormat::Png)
        .unwrap();
    fs::write(logos.join("beta.png"), rgb.into_inner()).unwrap();
    fs::write(logos.join("extra.png"), png(160, 120)).unwrap();
    let list = problems(validate_card(&out, LogoSize::Mib2).unwrap_err());
    assert!(
        list.contains(&"alpha.png: is 320x240, expected 160x120".to_owned()),
        "{list:?}"
    );
    assert!(
        list.contains(&"beta.png: is not 8-bit RGBA".to_owned()),
        "{list:?}"
    );
    assert!(
        list.contains(&"extra.png: no provenance entry".to_owned()),
        "{list:?}"
    );

    assert_eq!(
        validate_card(dir.path(), LogoSize::Mib2)
            .unwrap_err()
            .code(),
        "logopack_missing_file"
    );
}

#[test]
fn building_never_writes_into_a_used_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (src, out) = (dir.path().join("repo"), dir.path().join("card"));
    good_repo(&src);
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("keep"), b"x").unwrap();
    assert_eq!(
        build_card(&src, &out, LogoSize::Mib2).unwrap_err().code(),
        "logopack_output_not_empty"
    );
}

#[test]
fn an_undecodable_image_is_refused_with_its_name() {
    let dir = tempfile::tempdir().unwrap();
    repo(
        dir.path(),
        ENTRIES,
        &[
            ("alpha.png", b"not a png".to_vec()),
            ("beta.png", png(160, 120)),
        ],
    );
    let error = build_card(dir.path(), &dir.path().join("card"), LogoSize::Mib2).unwrap_err();
    assert_eq!(error.code(), "logopack_bad_image");
    assert!(error.to_string().contains("alpha.png"), "{error}");
}

#[test]
fn only_selected_stations_reach_the_card_and_credits() {
    use vagflash_content::logopack::build_selection;
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("pack");
    let out = dir.path().join("card");
    good_repo(&src);
    for bad in [
        vec![],
        vec!["absent.png".into()],
        vec!["alpha.png".into(), "alpha.png".into()],
    ] {
        assert!(build_selection(&src, &out, LogoSize::Mib2, Some(&bad)).is_err());
    }
    build_selection(&src, &out, LogoSize::Mib2, Some(&["beta.png".into()])).unwrap();
    let p = validate_card(&out, LogoSize::Mib2).unwrap();
    assert_eq!(p.images.len(), 1);
    assert_eq!(p.images[0].file, "beta.png");
    assert!(
        !fs::read_to_string(out.join("logos").join(ATTRIBUTION_FILE))
            .unwrap()
            .contains("Alpha FM")
    );
}
