#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use sha1::{Digest, Sha1};
use vagflash_content::poi::{
    Category, Date, Family, Glyph, HIGH_SCHEMA, Icon, Language, PoiError, PoiSet, Point, Rgb,
    TSD_SCHEMA, build,
};
use vagflash_verify::metainfo::{FileStatus, Metainfo};

const PKG: &str = "PersonalPOI/Package/0/default";
const TSD_PKG: &str = "personalpoi/ppoidb/1/default";

fn lang(code: &str) -> Language {
    Language::new(code).unwrap()
}

fn point(lat: f64, lon: f64, name: &str) -> Point {
    Point {
        lat,
        lon,
        name: name.to_owned(),
        ..Point::default()
    }
}

fn category(key: &str, en: &str, uk: Option<&str>, warnable: bool, points: Vec<Point>) -> Category {
    let mut names = BTreeMap::new();
    names.insert(lang("en_GB"), en.to_owned());
    if let Some(uk) = uk {
        names.insert(lang("uk_UA"), uk.to_owned());
    }
    Category {
        key: key.to_owned(),
        names,
        icon: Icon {
            glyph: Glyph::Fuel,
            color: Rgb(0x15, 0x65, 0xc0),
        },
        warnable,
        zoom_max: 9,
        points,
    }
}

fn sample_set() -> PoiSet {
    let mut station = point(50.4501, 30.5234, "WOG, Khreshchatyk");
    station.zip = Some("01001".into());
    station.city = Some("Kyiv".into());
    station.street = Some("Khreshchatyk".into());
    station.house_number = Some("22".into());
    station.phone = Some("+380441234567".into());
    PoiSet {
        date: Date::new(2026, 12, 6).unwrap(),
        categories: vec![
            category(
                "camera",
                "Speed cameras",
                Some("Камери швидкості"),
                true,
                vec![
                    point(49.8397, 24.0297, "Speed camera"),
                    point(46.4825, 30.7233, "Speed camera"),
                ],
            ),
            category(
                "fuel",
                "Fuel & gas <24h>",
                Some("АЗС \"Цілодобово\""),
                false,
                vec![station],
            ),
            category(
                "charger",
                "EV chargers",
                None,
                false,
                vec![point(50.0, 36.0, "Charger")],
            ),
        ],
    }
}

fn built(set: &PoiSet) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    build(set, &Family::High, &dir.path().join("out")).unwrap();
    dir
}

fn files(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out.sort();
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn package_passes_the_metainfo_verifier() {
    let dir = built(&sample_set());
    let root = dir.path().join("out");
    let info = Metainfo::read(&root.join("metainfo2.txt")).unwrap();
    assert_eq!(info.release(), Some("POI 06.12.2026"));
    assert_eq!(info.vendor(), Some("ESO"));
    assert!(info.odd_lines().is_empty());
    let report = info.verify(&root);
    let failures: Vec<_> = report.failures().collect();
    assert!(failures.is_empty(), "{failures:?}");
    assert!(report.is_ok());
    // Everything except metainfo2.txt itself is checked.
    assert_eq!(report.files.len(), files(&root).len() - 1);
}

#[test]
fn metafile_checksum_matches_the_file_without_that_line() {
    let dir = built(&sample_set());
    let text = fs::read_to_string(dir.path().join("out/metainfo2.txt")).unwrap();
    let line = text
        .lines()
        .find(|l| l.starts_with("MetafileChecksum"))
        .unwrap();
    let claimed = line.split('"').nth(1).unwrap();
    let without: String = text
        .split_inclusive("\r\n")
        .filter(|l| !l.starts_with("MetafileChecksum"))
        .collect();
    assert_eq!(hex(&Sha1::digest(without.as_bytes())), claimed);
    assert!(text.contains("\r\n") && !text.replace("\r\n", "").contains('\n'));
}

#[test]
fn a_database_over_one_block_gets_one_checksum_per_block() {
    let mut set = sample_set();
    set.categories[0].points = (0..20_000u32)
        .map(|i| {
            point(
                44.0 + f64::from(i % 1000) * 0.005,
                22.0 + f64::from(i / 1000) * 0.2,
                &format!("Camera number {i}"),
            )
        })
        .collect();
    let dir = built(&set);
    let root = dir.path().join("out");
    let db = fs::metadata(root.join(PKG).join("poidata.db"))
        .unwrap()
        .len();
    assert!(db > 524_288 * 2, "database is only {db} bytes");
    let hashes = fs::read_to_string(root.join(PKG).join("hashes.txt")).unwrap();
    assert!(hashes.contains("CheckSum1 = "));
    let report = Metainfo::read(&root.join("metainfo2.txt"))
        .unwrap()
        .verify(&root);
    assert!(
        report.is_ok(),
        "{:?}",
        report.failures().collect::<Vec<_>>()
    );
}

#[test]
fn a_changed_file_is_caught() {
    let dir = built(&sample_set());
    let root = dir.path().join("out");
    fs::write(root.join(PKG).join("strings_en-GB.xml"), "changed").unwrap();
    let report = Metainfo::read(&root.join("metainfo2.txt"))
        .unwrap()
        .verify(&root);
    assert!(
        report
            .failures()
            .any(|f| f.path.ends_with("strings_en-GB.xml") && f.status != FileStatus::Ok)
    );
}

#[test]
fn database_has_the_expected_schema_and_content() {
    let dir = built(&sample_set());
    let path = dir.path().join("out").join(PKG).join("poidata.db");
    let db = Connection::open(&path).unwrap();
    let check: String = db
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    let page: i64 = db.query_row("PRAGMA page_size", [], |r| r.get(0)).unwrap();
    assert_eq!(page, 1024);
    // Header bytes 18 and 19: rollback journal, not WAL.
    let header = fs::read(&path).unwrap();
    assert_eq!((header[18], header[19]), (1, 1));

    for ddl in HIGH_SCHEMA {
        let name = ddl
            .split_whitespace()
            .nth(if ddl.contains("VIRTUAL") { 3 } else { 2 })
            .unwrap();
        let sql: String = db
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = ?1",
                [name],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sql, ddl);
    }
    let shadows: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name IN ('poicoord_node','poicoord_rowid','poicoord_parent','poiname_content','poiname_segments','poiname_segdir')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(shadows, 6);

    type Row = (i64, i64, Option<String>, Option<String>, i64);
    let rows: Vec<Row> = db
        .prepare("SELECT poiid, type, zipcode, housenr, ccode FROM poidata ORDER BY poiid")
        .unwrap()
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows.iter().map(|r| (r.0, r.1)).collect::<Vec<_>>(),
        [(1, 0), (2, 0), (3, 1), (4, 2)]
    );
    assert_eq!(rows[0].2, None);
    assert_eq!(rows[2].2.as_deref(), Some("01001"));
    assert_eq!(rows[2].3.as_deref(), Some("22"));
    assert!(rows.iter().all(|r| r.4 == 0));

    // Lviv is inside this box and Odesa is not.
    let in_box: Vec<i64> = db
        .prepare("SELECT poiid FROM poicoord WHERE latmin >= 49.0 AND latmax <= 50.0 AND lonmin >= 23.0 AND lonmax <= 25.0")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(in_box, [1]);

    let found: Vec<i64> = db
        .prepare("SELECT docid FROM poiname WHERE poiname MATCH 'Khreshchatyk'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(found, [3]);
}

#[test]
fn every_type_in_the_database_has_a_category_and_icons() {
    let set = sample_set();
    let dir = built(&set);
    let pkg = dir.path().join("out").join(PKG);
    let db = Connection::open(pkg.join("poidata.db")).unwrap();
    let types: Vec<i64> = db
        .prepare("SELECT DISTINCT type FROM poidata ORDER BY type")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();

    let pc = fs::read_to_string(pkg.join("categories.pc")).unwrap();
    for ty in &types {
        assert!(
            pc.contains(&format!("<type id=\"{ty}\">")),
            "type {ty} not described"
        );
        assert!(
            pc.contains(&format!("id=\"{}\">\n\t\t\t<bitmap", 1000 + ty)),
            "no category for type {ty}"
        );
    }
    assert!(pc.contains("warnable=\"true\" name=\"0\" id=\"1000\""));
    assert!(pc.contains("warnable=\"false\" name=\"1\" id=\"1001\""));
    for key in ["camera", "fuel", "charger"] {
        for (suffix, size) in [("", 39u32), ("_s2", 41), ("_s3", 43)] {
            let png = fs::read(pkg.join(format!("bitmaps/{key}{suffix}.png"))).unwrap();
            assert_eq!(&png[1..4], b"PNG");
            let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
            let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
            assert_eq!((width, height), (size, size));
            // Colour type 6 is RGBA.
            assert_eq!((png[24], png[25]), (8, 6));
        }
    }
    let bitmaps = fs::read_to_string(pkg.join("bitmaps.xml")).unwrap();
    assert!(bitmaps.contains("<bitmaps count=\"9\">"));
    assert!(
        bitmaps
            .contains("<resource id=\"60002\" name=\"bitmaps/charger_s2.png,0,0,41,41,-19,-39\"/>")
    );
    assert!(
        bitmaps.contains("<resource id=\"70001\" name=\"bitmaps/fuel_s3.png,0,0,43,43,-19,-39\"/>")
    );
}

#[test]
fn icons_are_not_blank() {
    let png = vagflash_content::poi::render_png(
        &Icon {
            glyph: Glyph::Camera,
            color: Rgb(200, 0, 0),
        },
        39,
        "camera",
    )
    .unwrap();
    assert!(png.len() > 300);
    for glyph in Glyph::ALL {
        let icon = Icon {
            glyph,
            color: Rgb(0, 100, 200),
        };
        assert!(vagflash_content::poi::render_png(&icon, 43, glyph.name()).is_ok());
    }
}

#[test]
fn xml_files_are_well_formed_and_escape_names() {
    let dir = built(&sample_set());
    let pkg = dir.path().join("out").join(PKG);
    for name in [
        "bitmaps.xml",
        "categories.pc",
        "lang_map.xml",
        "versions.xml",
        "strings_en-GB.xml",
        "strings_uk-UA.xml",
    ] {
        let text = fs::read_to_string(pkg.join(name)).unwrap();
        let mut reader = quick_xml::Reader::from_str(&text);
        while reader
            .read_event()
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            != quick_xml::events::Event::Eof
        {}
    }
    let en = fs::read_to_string(pkg.join("strings_en-GB.xml")).unwrap();
    assert!(en.contains("<text>Fuel &amp; gas &lt;24h&gt;</text>"));
    let uk = fs::read_to_string(pkg.join("strings_uk-UA.xml")).unwrap();
    assert!(uk.contains("АЗС &quot;Цілодобово&quot;"));
    // The charger category has no Ukrainian name, so that file skips it and the unit falls back to English.
    assert!(uk.contains("id=\"1\"") && !uk.contains("id=\"2\""));
    let map = fs::read_to_string(pkg.join("lang_map.xml")).unwrap();
    assert!(map.contains("langCode=\"default\" file=\"strings_en-GB.xml\""));
    assert!(map.contains("langCode=\"uk_UA\" file=\"strings_uk-UA.xml\""));
}

#[test]
fn building_twice_gives_identical_files() {
    let set = sample_set();
    let (a, b) = (built(&set), built(&set));
    let (fa, fb) = (files(&a.path().join("out")), files(&b.path().join("out")));
    assert_eq!(fa.len(), fb.len());
    for (x, y) in fa.iter().zip(&fb) {
        assert_eq!(
            fs::read(x).unwrap(),
            fs::read(y).unwrap(),
            "{}",
            x.display()
        );
    }
}

#[test]
fn bad_input_is_refused_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");

    let mut set = sample_set();
    set.categories[0].names.remove(&lang("en_GB"));
    assert!(matches!(
        build(&set, &Family::High, &out),
        Err(PoiError::BadCategory { .. })
    ));

    let mut set = sample_set();
    set.categories[0].points[0].lat = 91.0;
    assert!(matches!(
        build(&set, &Family::High, &out),
        Err(PoiError::BadPoint { .. })
    ));

    let mut set = sample_set();
    set.categories[0].points[1].lon = f64::NAN;
    assert!(matches!(
        build(&set, &Family::High, &out),
        Err(PoiError::BadPoint { .. })
    ));

    let mut set = sample_set();
    set.categories[1].key = "camera".into();
    assert!(matches!(
        build(&set, &Family::High, &out),
        Err(PoiError::BadCategory { .. })
    ));

    let mut set = sample_set();
    set.categories[1].key = "Fuel Station".into();
    assert!(matches!(
        build(&set, &Family::High, &out),
        Err(PoiError::BadCategory { .. })
    ));

    let mut set = sample_set();
    set.categories.clear();
    assert!(matches!(
        build(&set, &Family::High, &out),
        Err(PoiError::NoCategories)
    ));

    assert!(!out.exists());
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("keep.txt"), "x").unwrap();
    assert!(matches!(
        build(&sample_set(), &Family::High, &out),
        Err(PoiError::OutputNotEmpty(_))
    ));
    assert_eq!(fs::read_to_string(out.join("keep.txt")).unwrap(), "x");
}

#[test]
fn language_codes_and_dates_are_checked() {
    assert!(Language::new("uk_UA").is_ok());
    for bad in ["uk-UA", "UK_ua", "ukr", "", "uk_UAA"] {
        assert!(Language::new(bad).is_err(), "{bad}");
    }
    assert_eq!(lang("uk_UA").file_tag(), "uk-UA");
    let d = Date::new(2026, 10, 29).unwrap();
    assert_eq!(
        (d.display().as_str(), d.compact().as_str()),
        ("29.10.2026", "20261029")
    );
    assert!(Date::new(2026, 13, 1).is_none());
}

fn tsd() -> Family {
    Family::Tsd {
        language: lang("uk_UA"),
    }
}

fn tsd_set() -> PoiSet {
    let mut set = sample_set();
    // The Technisat file keeps one name per category, so each needs one in uk_UA.
    set.categories[2]
        .names
        .insert(lang("uk_UA"), "Зарядні станції".to_owned());
    set
}

fn built_tsd(set: &PoiSet) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    build(set, &tsd(), &dir.path().join("out")).unwrap();
    dir
}

#[test]
fn tsd_package_passes_the_metainfo_verifier() {
    let dir = built_tsd(&tsd_set());
    let root = dir.path().join("out");
    let info = Metainfo::read(&root.join("metainfo2.txt")).unwrap();
    assert_eq!(info.release(), Some("POI 06.12.2026"));
    assert_eq!(info.vendor(), Some("TechniSat"));
    assert_eq!(info.variants().len(), 25);
    assert!(info.odd_lines().is_empty());
    let report = info.verify(&root);
    assert!(
        report.is_ok(),
        "{:?}",
        report.failures().collect::<Vec<_>>()
    );
    assert_eq!(report.files.len(), files(&root).len() - 1);
    for p in [
        "poidata.db3",
        "icon/camera.png",
        "icon/fuel.png",
        "icon/charger.png",
    ] {
        assert!(root.join(TSD_PKG).join(p).is_file(), "{p}");
    }
    assert!(
        root.join("personalpoi/InfoFile/1/default/Update.txt")
            .is_file()
    );
    let text = fs::read_to_string(root.join("metainfo2.txt")).unwrap();
    let line = text
        .lines()
        .find(|l| l.starts_with("MetafileChecksum"))
        .unwrap();
    let without: String = text
        .split_inclusive("\r\n")
        .filter(|l| !l.starts_with("MetafileChecksum"))
        .collect();
    assert_eq!(
        hex(&Sha1::digest(without.as_bytes())),
        line.split('"').nth(1).unwrap()
    );
}

#[test]
fn tsd_database_has_the_expected_schema_and_content() {
    let dir = built_tsd(&tsd_set());
    let path = dir.path().join("out").join(TSD_PKG).join("poidata.db3");
    let db = Connection::open(&path).unwrap();
    let check: String = db
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    let page: i64 = db.query_row("PRAGMA page_size", [], |r| r.get(0)).unwrap();
    assert_eq!(page, 4096);
    for ddl in TSD_SCHEMA {
        let name = ddl
            .split_whitespace()
            .nth(if ddl.contains("VIRTUAL") { 3 } else { 2 })
            .unwrap()
            .trim_end_matches('(');
        let sql: String = db
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = ?1",
                [name],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sql, ddl);
    }
    let cats: Vec<(i64, String, i64)> = db
        .prepare("SELECT catId, categoryDefaultName, warning FROM pPoiCategoryTable ORDER BY catId")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        cats,
        [
            (2001, "Камери швидкості".to_owned(), 1),
            (2002, "АЗС \"Цілодобово\"".to_owned(), 0),
            (2003, "Зарядні станції".to_owned(), 0)
        ]
    );
    let icons: i64 = db.query_row("SELECT count(*) FROM pPoiIconTable WHERE iconName IN ('camera.png','fuel.png','charger.png')", [], |r| r.get(0)).unwrap();
    assert_eq!(icons, 6);
    let (cat, name, country, city, street, number, zip, phone): (i64, String, String, String, String, String, String, String) = db
        .query_row(
            "SELECT catId, name, country, city, street, streetnumber, zipCode, telephone FROM pPoiAddressTable WHERE pPoiId = 3",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
        )
        .unwrap();
    assert_eq!(
        (cat, name.as_str(), country.as_str()),
        (2002, "WOG, Khreshchatyk", "UA")
    );
    assert_eq!(
        (
            city.as_str(),
            street.as_str(),
            number.as_str(),
            zip.as_str(),
            phone.as_str()
        ),
        ("Kyiv", "Khreshchatyk", "22", "01001", "+380441234567")
    );
    let n: i64 = db
        .query_row("SELECT count(*) FROM pPoiSystemTable", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 4);

    let code: i64 = db
        .query_row(
            "SELECT mortonCode FROM pPoiAddressTable WHERE pPoiId = 3",
            [],
            |r| r.get(0),
        )
        .unwrap();
    // Longitude in the even bits and latitude in the odd bits, 360 / 2^32 degrees per unit.
    let unit = |deg: f64| (deg * 4_294_967_296.0 / 360.0).round() as u64;
    let (lon, lat) = (unit(30.5234), unit(50.4501));
    let mut expected = 0u64;
    for bit in 0..32 {
        expected |= ((lon >> bit) & 1) << (2 * bit);
        expected |= ((lat >> bit) & 1) << (2 * bit + 1);
    }
    assert_eq!(code as u64, expected);
}
