#![allow(clippy::unwrap_used)]

use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::{ImageFormat, Rgba, RgbaImage};
use rusqlite::Connection;
use vagflash_content::poi::Date;
use vagflash_content::station::{
    Country, DabEntry, DatabaseOptions, LogoImage, LogoSize, LogoTarget, StationError,
    StationTable, Transmitter, build_database, parse_dab_csv, parse_mhz, parse_transmitters_csv,
    prepare_logo,
};

const UA: Country = Country { id: 40, ecc: 0xE4 };

fn tx(pi: Option<u16>, mhz: &str, ps: &str) -> Transmitter {
    Transmitter {
        pi,
        frequency_khz: parse_mhz(mhz).unwrap(),
        ps: ps.to_owned(),
    }
}

fn png(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    RgbaImage::from_pixel(w, h, Rgba(color))
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

// Tables and columns as shown in the MIB wiki guide (docs/SOURCES.md).
const SCHEMA: &str = "
CREATE TABLE CountryRegionData (countryId INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE Stations (
  stationId INTEGER PRIMARY KEY, country INTEGER, ecc INTEGER, piSid INTEGER,
  linkedPi INTEGER, ensembleId INTEGER, scidi INTEGER, subChannelId INTEGER,
  frequency INTEGER, longName TEXT, shortName TEXT, type TEXT, logoId INTEGER,
  regionalScope INTEGER, networkStatus INTEGER, gpsPosition TEXT, power INTEGER, height INTEGER);
CREATE TABLE StationLogos (
  logoId INTEGER PRIMARY KEY, country INTEGER, isOnPreset INTEGER,
  fileName INTEGER, stationLogo BLOB);
CREATE TABLE DatabaseVersion (versionRevision INTEGER, creationDate TEXT);
INSERT INTO DatabaseVersion VALUES (7, '2022-04-02 10:11:12');
INSERT INTO CountryRegionData VALUES (14, 'Italy'), (40, 'Ukraine');
";

// Ukraine already has one station with a logo of its own, one without a logo and one
// whose logo row Italy's station uses as well.
fn base_db(path: &Path) {
    let c = Connection::open(path).unwrap();
    c.execute_batch(SCHEMA).unwrap();
    c.execute_batch(
        "INSERT INTO StationLogos (logoId, country, fileName, stationLogo) VALUES
            (21500, -1, -1, x'00'), (21700, -1, -1, x'00');
         INSERT INTO Stations (stationId, country, ecc, piSid, linkedPi, ensembleId, scidi, subChannelId, frequency, shortName, type, logoId) VALUES
            (30001, 40, 228, 49152, -1, -1, -1, -1, 100500, 'ERA', 'FM', 21500),
            (30002, 40, 228, 49153, -1, -1, -1, -1, 101000, 'KISS', 'FM', NULL),
            (30003, 40, 228, 49154, -1, -1, -1, -1, 102000, 'SHARED', 'FM', 21700),
            (21001, 14, 224, 21092, -1, -1, -1, -1, 99800, 'ITALY', 'FM', 21700);",
    )
    .unwrap();
}

fn options(replace: bool) -> DatabaseOptions {
    DatabaseOptions {
        country: UA,
        logo_size: LogoSize::Mib2,
        replace_existing: replace,
        today: Date::new(2026, 12, 7).unwrap(),
    }
}

fn table() -> StationTable {
    StationTable::build(
        &[
            tx(Some(0xC000), "100.5", "ERA"),
            tx(Some(0xC001), "101.0", "KISS"),
            tx(Some(0xC001), "88.1", "KISS"),
            tx(Some(0xC002), "102.0", "SHARED"),
            tx(Some(0xC010), "90.0", "NEW FM"),
            tx(Some(0xC010), "95.5", "NEW FM"),
        ],
        &[DabEntry {
            sid: 0x6001,
            ensemble_id: 0x6FFF,
            label: "Dab One".into(),
        }],
    )
}

fn fm(pi: u16, name: &str) -> LogoTarget {
    LogoTarget::Fm {
        pi,
        name: name.into(),
    }
}

fn logo(target: LogoTarget, color: [u8; 4]) -> LogoImage {
    LogoImage {
        target,
        png: png(320, 240, color),
    }
}

#[test]
fn reused_pi_is_split_by_name_and_matched_by_frequency() {
    let t = StationTable::build(
        &[
            tx(Some(0xC123), "99.8", "Radio A"),
            tx(Some(0xC123), "104.2", "Radio A"),
            tx(Some(0xC123), "91.5", "Radio B"),
            tx(Some(0xC123), "99.8", "RADIO A "),
        ],
        &[],
    );
    assert_eq!(t.fm.len(), 2);
    assert_eq!(t.report.reused_pi, 1);
    assert_eq!(t.report.duplicates, 1);
    let a = t.find_fm(0xC123, 99_800, None).unwrap();
    assert_eq!(a.name, "Radio A");
    assert_eq!(a.frequencies_khz, [99_800, 104_200]);
    assert_eq!(
        t.find_fm(0xC123, 91_500, Some("radio b")).unwrap().name,
        "Radio B"
    );
    assert!(
        t.find_fm(0xC123, 91_500, Some("Radio A")).is_none(),
        "the name must agree with the frequency's owner"
    );
    assert!(t.find_fm(0xC123, 100_000, None).is_none());
}

#[test]
fn two_names_on_one_pi_and_frequency_are_dropped() {
    let t = StationTable::build(
        &[
            tx(Some(0xC200), "98.0", "First"),
            tx(Some(0xC200), "98.0", "Second"),
            tx(Some(0xC200), "99.0", "First"),
        ],
        &[],
    );
    assert_eq!(t.report.conflicts.len(), 1);
    assert_eq!(t.report.conflicts[0].frequency_khz, 98_000);
    assert!(t.find_fm(0xC200, 98_000, None).is_none());
    assert_eq!(t.fm.len(), 1);
    assert_eq!(t.fm[0].frequencies_khz, [99_000]);
}

#[test]
fn russian_and_unusable_pi_codes_are_filtered() {
    let t = StationTable::build(
        &[
            tx(Some(0x7001), "100.0", "RU ONE"),
            tx(Some(0x7FFF), "101.0", "RU TWO"),
            tx(Some(0x6FFF), "102.0", "UA six"),
            tx(Some(0x8000), "103.0", "UA eight"),
            tx(None, "104.0", "NO PI"),
            tx(Some(0), "105.0", "ZERO"),
            tx(Some(0xFFFF), "106.0", "ALL ONES"),
            tx(Some(0xC000), "107.0", "   "),
        ],
        &[],
    );
    assert_eq!(t.report.filtered_7xxx, 2);
    assert_eq!(t.report.no_pi, 3);
    assert_eq!(t.report.no_name, 1);
    let pis: Vec<u16> = t.fm.iter().map(|s| s.pi).collect();
    assert_eq!(pis, [0x6FFF, 0x8000]);
}

#[test]
fn dab_keeps_ukrainian_service_ids_only() {
    let dab = |sid: u32, label: &str| DabEntry {
        sid,
        ensemble_id: 0x6FFF,
        label: label.into(),
    };
    let t = StationTable::build(
        &[],
        &[
            dab(0x6002, "Two"),
            dab(0x6001, "One"),
            dab(0x6001, "One"),
            dab(0x5001, "Foreign"),
            dab(0xE400_0001, "Data"),
            dab(0x6003, "Same"),
            dab(0x6003, "Other"),
        ],
    );
    let sids: Vec<u16> = t.dab.iter().map(|s| s.sid).collect();
    assert_eq!(sids, [0x6001, 0x6002]);
    assert_eq!(t.report.dab_foreign, 2);
    assert_eq!(t.report.dab_conflicts, [(0x6003, 0x6FFF)]);
    assert_eq!(t.find_dab(0x6002).unwrap().name, "Two");
}

#[test]
fn out_of_band_frequencies_are_counted_not_kept() {
    let t = StationTable::build(
        &[Transmitter {
            pi: Some(0xC000),
            frequency_khz: 70_000,
            ps: "OIRT".into(),
        }],
        &[],
    );
    assert_eq!(t.report.out_of_band, 1);
    assert!(t.fm.is_empty());
}

#[test]
fn csv_input_is_parsed_and_checked() {
    let fm = parse_transmitters_csv("ps,PI,frequency\nERA,c000,100.5\nNo PI,,99.8\n").unwrap();
    assert_eq!(fm[0].pi, Some(0xC000));
    assert_eq!(fm[0].frequency_khz, 100_500);
    assert_eq!(fm[1].pi, None);
    let err = parse_transmitters_csv("pi,frequency,ps\nC000,100.51,X\n").unwrap_err();
    assert!(matches!(err, StationError::Input { line: 2, .. }));
    assert!(parse_transmitters_csv("pi,frequency\nC000,100.5\n").is_err());
    assert!(parse_transmitters_csv("pi,frequency,ps\nZZ,100.5,X\n").is_err());

    let dab = parse_dab_csv("sid,ensemble_id,label\n6001,6FFF,One\n").unwrap();
    assert_eq!((dab[0].sid, dab[0].ensemble_id), (0x6001, 0x6FFF));
    assert_eq!(parse_mhz("99,8"), Some(99_800));
    assert_eq!(parse_mhz("109.0"), None);
}

#[test]
fn logos_are_fitted_to_the_unit_size_without_stretching() {
    let wide = prepare_logo(&png(400, 100, [255, 0, 0, 255]), LogoSize::Mib2, "t").unwrap();
    let img = image::load_from_memory(&wide).unwrap().into_rgba8();
    assert_eq!(img.dimensions(), (160, 120));
    assert_eq!(img.get_pixel(80, 60).0, [255, 0, 0, 255]);
    assert_eq!(img.get_pixel(80, 5).0[3], 0, "letterbox is transparent");

    let big = prepare_logo(&png(100, 100, [0, 0, 255, 255]), LogoSize::Mh2p, "t").unwrap();
    let img = image::load_from_memory(&big).unwrap().into_rgba8();
    assert_eq!(img.dimensions(), (320, 240));

    let exact = png(160, 120, [1, 2, 3, 255]);
    let kept = prepare_logo(&exact, LogoSize::Mib2, "t").unwrap();
    let img = image::load_from_memory(&kept).unwrap().into_rgba8();
    assert_eq!(img.get_pixel(0, 0).0, [1, 2, 3, 255]);

    assert!(matches!(
        prepare_logo(b"not a png", LogoSize::Mib2, "t"),
        Err(StationError::BadLogo { .. })
    ));
}

#[test]
fn transparent_edges_do_not_pick_up_colour() {
    let mut src = RgbaImage::from_pixel(80, 60, Rgba([0, 0, 0, 0]));
    for x in 20..60 {
        for y in 15..45 {
            src.put_pixel(x, y, Rgba([255, 255, 255, 255]));
        }
    }
    let mut buf = Cursor::new(Vec::new());
    src.write_to(&mut buf, ImageFormat::Png).unwrap();
    let out = prepare_logo(buf.get_ref(), LogoSize::Mib2, "t").unwrap();
    let img = image::load_from_memory(&out).unwrap().into_rgba8();
    for p in img.pixels().filter(|p| p.0[3] > 0) {
        assert!(p.0[..3].iter().all(|c| *c >= 250), "fringe {:?}", p.0);
    }
}

struct Built {
    _dir: tempfile::TempDir,
    base: PathBuf,
    out: PathBuf,
}

fn setup() -> Built {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base.sqlite");
    base_db(&base);
    let out = dir.path().join("out.sqlite");
    Built {
        _dir: dir,
        base,
        out,
    }
}

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn new_stations_and_logos_are_added_and_the_base_is_untouched() {
    let b = setup();
    let before = std::fs::read(&b.base).unwrap();
    let report = build_database(
        &b.base,
        &b.out,
        &table(),
        &[
            logo(fm(0xC010, "New FM"), [10, 20, 30, 255]),
            logo(LogoTarget::Dab { sid: 0x6001 }, [40, 50, 60, 255]),
            logo(fm(0xDEAD, "Nobody"), [0, 0, 0, 255]),
        ],
        &options(false),
    )
    .unwrap();
    assert_eq!(std::fs::read(&b.base).unwrap(), before);
    assert_eq!(
        report.stations_added, 3,
        "two frequencies and one DAB service"
    );
    assert_eq!(report.logos_added, 2);
    assert_eq!(report.unmatched, [fm(0xDEAD, "Nobody")]);

    let c = Connection::open(&b.out).unwrap();
    type Row = (i64, i64, i64, i64, i64, String, String, i64, i64);
    let rows: Vec<Row> = c
        .prepare(
            "SELECT stationId, country, ecc, piSid, frequency, shortName, type, logoId, \
             ensembleId FROM Stations WHERE stationId > 30003 ORDER BY stationId",
        )
        .unwrap()
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(rows.len(), 3);
    // Numbering continues after the country's last station (30003) and last logo (21700).
    assert_eq!(
        rows[0],
        (
            30004,
            40,
            228,
            0xC010,
            90_000,
            "NEW FM".into(),
            "FM".into(),
            21701,
            -1
        )
    );
    assert_eq!(rows[1].0, 30005);
    assert_eq!(
        (rows[1].4, rows[1].7),
        (95_500, 21701),
        "one logo for both frequencies"
    );
    assert_eq!(
        rows[2],
        (
            30006,
            40,
            228,
            0x6001,
            -1,
            "Dab One".into(),
            "DAB".into(),
            21702,
            0x6FFF
        )
    );
    let (file_name, country, blob): (i64, i64, Vec<u8>) = c
        .query_row(
            "SELECT fileName, country, stationLogo FROM StationLogos WHERE logoId = 21701",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((file_name, country), (-1, -1));
    let img = image::load_from_memory(&blob).unwrap().into_rgba8();
    assert_eq!(img.dimensions(), (160, 120));
    assert_eq!(img.get_pixel(80, 60).0, [10, 20, 30, 255]);
}

#[test]
fn version_revision_and_date_are_bumped() {
    let b = setup();
    let report = build_database(
        &b.base,
        &b.out,
        &table(),
        &[logo(fm(0xC010, "New FM"), [1, 1, 1, 255])],
        &options(false),
    )
    .unwrap();
    let v = report.version.unwrap();
    assert_eq!(
        (v.revision_from, v.revision_to, v.date_updated),
        (7, 8, true)
    );
    let c = Connection::open(&b.out).unwrap();
    let (rev, date): (i64, String) = c
        .query_row(
            "SELECT versionRevision, creationDate FROM DatabaseVersion",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((rev, date.as_str()), (8, "2026-12-07 10:11:12"));
}

#[test]
fn nothing_changed_means_no_version_bump() {
    let b = setup();
    let report = build_database(&b.base, &b.out, &table(), &[], &options(false)).unwrap();
    assert!(report.version.is_none());
    let c = Connection::open(&b.out).unwrap();
    assert_eq!(count(&c, "SELECT versionRevision FROM DatabaseVersion"), 7);
}

#[test]
fn existing_logos_stay_unless_replacing_is_asked_for() {
    let b = setup();
    let report = build_database(
        &b.base,
        &b.out,
        &table(),
        &[
            logo(fm(0xC000, "ERA"), [9, 9, 9, 255]),
            logo(fm(0xC001, "KISS"), [8, 8, 8, 255]),
        ],
        &options(false),
    )
    .unwrap();
    assert_eq!(report.skipped_has_logo, 1, "ERA has a logo");
    assert_eq!(report.logos_added, 1, "KISS had none");
    let c = Connection::open(&b.out).unwrap();
    // ERA keeps its placeholder blob. KISS got a logo on its existing row and a new row
    // for the 88.1 MHz transmitter it did not have.
    assert_eq!(
        count(
            &c,
            "SELECT length(stationLogo) FROM StationLogos WHERE logoId = 21500"
        ),
        1
    );
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM Stations WHERE piSid = 49153 AND logoId = 21701"
        ),
        2
    );
    assert_eq!(
        count(&c, "SELECT COUNT(*) FROM Stations WHERE piSid = 49153"),
        2
    );
}

#[test]
fn replacing_changes_the_logo_in_place_when_only_this_station_uses_it() {
    let b = setup();
    let report = build_database(
        &b.base,
        &b.out,
        &table(),
        &[logo(fm(0xC000, "ERA"), [9, 9, 9, 255])],
        &options(true),
    )
    .unwrap();
    assert_eq!((report.logos_replaced, report.logos_added), (1, 0));
    assert_eq!(report.stations_added, 0);
    let c = Connection::open(&b.out).unwrap();
    assert!(
        count(
            &c,
            "SELECT length(stationLogo) FROM StationLogos WHERE logoId = 21500"
        ) > 100
    );
    assert_eq!(
        count(&c, "SELECT logoId FROM Stations WHERE stationId = 30001"),
        21500
    );
}

#[test]
fn a_logo_shared_with_another_station_is_not_overwritten() {
    let b = setup();
    let report = build_database(
        &b.base,
        &b.out,
        &table(),
        &[logo(fm(0xC002, "SHARED"), [7, 7, 7, 255])],
        &options(true),
    )
    .unwrap();
    assert_eq!((report.logos_replaced, report.logos_added), (0, 1));
    let c = Connection::open(&b.out).unwrap();
    assert_eq!(
        count(
            &c,
            "SELECT length(stationLogo) FROM StationLogos WHERE logoId = 21700"
        ),
        1
    );
    assert_eq!(
        count(&c, "SELECT logoId FROM Stations WHERE stationId = 21001"),
        21700
    );
    assert_eq!(
        count(&c, "SELECT logoId FROM Stations WHERE stationId = 30003"),
        21701
    );
}

#[test]
fn unknown_country_and_missing_schema_are_refused_and_leave_no_file() {
    let b = setup();
    let mut o = options(false);
    o.country.id = 99;
    let e = build_database(&b.base, &b.out, &table(), &[], &o).unwrap_err();
    assert!(matches!(e, StationError::UnknownCountry(99)));
    assert!(!b.out.exists());
    assert!(!b.out.with_file_name("out.sqlite.partial").exists());

    let bare = b.base.with_file_name("bare.sqlite");
    let c = Connection::open(&bare).unwrap();
    c.execute_batch("CREATE TABLE Stations (stationId INTEGER, country INTEGER);")
        .unwrap();
    drop(c);
    let e = build_database(&bare, &b.out, &table(), &[], &options(false)).unwrap_err();
    match e {
        StationError::MissingColumns { table, columns } => {
            assert_eq!(table, "Stations");
            assert!(columns.contains(&"piSid"));
        }
        other => panic!("{other:?}"),
    }
    assert!(!b.out.exists());
}

#[test]
fn a_bad_image_stops_the_build_before_anything_is_written() {
    let b = setup();
    let bad = LogoImage {
        target: fm(0xC010, "New FM"),
        png: b"nope".to_vec(),
    };
    assert!(matches!(
        build_database(&b.base, &b.out, &table(), &[bad], &options(false)),
        Err(StationError::BadLogo { .. })
    ));
    assert!(!b.out.exists());
}

#[test]
fn an_existing_output_is_never_overwritten() {
    let b = setup();
    std::fs::write(&b.out, b"keep").unwrap();
    let e = build_database(&b.base, &b.out, &table(), &[], &options(false)).unwrap_err();
    assert!(matches!(e, StationError::OutputExists(_)));
    assert_eq!(std::fs::read(&b.out).unwrap(), b"keep");
}

#[test]
fn an_unrecognised_date_shape_is_left_alone() {
    let b = setup();
    Connection::open(&b.base)
        .unwrap()
        .execute("UPDATE DatabaseVersion SET creationDate = 'April 2022'", [])
        .unwrap();
    let report = build_database(
        &b.base,
        &b.out,
        &table(),
        &[logo(fm(0xC010, "New FM"), [1, 1, 1, 255])],
        &options(false),
    )
    .unwrap();
    let v = report.version.unwrap();
    assert!(!v.date_updated);
    let c = Connection::open(&b.out).unwrap();
    let d: String = c
        .query_row("SELECT creationDate FROM DatabaseVersion", [], |r| r.get(0))
        .unwrap();
    assert_eq!(d, "April 2022");
}

fn row(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|c| (*c).to_owned()).collect()
}

fn nrada_rows() -> Vec<Vec<String>> {
    let head = [
        "Ідентифікатор медіа",
        "Позивні",
        "Населений пункт",
        "Область",
        "Вид медіа/Технологія",
        "Частота",
    ];
    vec![
        row(&["Перелік суб'єктів у сфері медіа"]),
        row(&head),
        row(&[
            "L11-1",
            "Перше Конотопське",
            "м. Конотоп",
            "Сумська обл.",
            "МГц",
            "103,9",
        ]),
        row(&[
            "L11-1",
            "Перше Конотопське",
            "м. Конотоп",
            "Сумська обл.",
            "МГц",
            "103,9",
        ]),
        row(&[
            "L11-2",
            "РАДІО \"КРАЇНА ФМ\" (комбіноване)",
            "м. Вінниця",
            "Вінницька обл.",
            "МГц",
            "90,5",
        ]),
        row(&[
            "L11-3",
            "Радіо Крим",
            "м. Ялта",
            "Автономна Республіка Крим",
            "МГц",
            "100,0",
        ]),
        row(&[
            "L11-4",
            "Луганськ FM",
            "м. Луганськ",
            "Луганська обл.",
            "МГц",
            "101,0",
        ]),
        row(&[
            "L11-5",
            "Помилка",
            "м. Чернівці",
            "Чернівецька обл.",
            "МГц",
            "0,657",
        ]),
        row(&[
            "L11-6",
            "Українське радіо",
            "м. Київ",
            "Київська обл.",
            "7 програма T-DAB",
            "11D (222.064 МГц)",
        ]),
        row(&[
            "R30-1",
            "Журнал",
            "м. Берегове",
            "Закарпатська обл.",
            "Науковий журнал",
            "",
        ]),
        row(&["L11-7", "", "м. Львів", "Львівська обл.", "МГц", "99,8"]),
    ]
}

#[test]
fn nrada_rows_are_cleaned_deduplicated_and_filtered() {
    let r = vagflash_content::station::parse_nrada_rows(&nrada_rows(), true).unwrap();
    let names: Vec<(&str, u32)> = r
        .entries
        .iter()
        .map(|e| (e.programme.as_str(), e.frequency_khz))
        .collect();
    assert_eq!(
        names,
        [("Перше Конотопське", 103_900), ("РАДІО КРАЇНА ФМ", 90_500)]
    );
    assert_eq!(r.report.duplicates, 1);
    assert_eq!(r.report.occupied, 2);
    assert_eq!(r.report.bad_frequency, 1);
    assert_eq!(r.report.dab, 1);
    assert_eq!(r.report.no_programme, 1);

    let all = vagflash_content::station::parse_nrada_rows(&nrada_rows(), false).unwrap();
    assert_eq!(all.entries.len(), 4);
    assert_eq!(all.entries[0].oblast, "Сумська обл.");
}

#[test]
fn nrada_header_is_required() {
    let rows = vec![row(&["a", "b"])];
    assert!(vagflash_content::station::parse_nrada_rows(&rows, true).is_err());
    let partial = vec![row(&["Позивні", "Частота"])];
    assert!(vagflash_content::station::parse_nrada_rows(&partial, true).is_err());
}

#[test]
fn audi_europe_schema_accepts_ukrainian_rows_and_text_logo_names() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("base.sqlite");
    let out = dir.path().join("new.sqlite");
    Connection::open(&src).unwrap().execute_batch("
    CREATE TABLE CountryRegionData(countryId INTEGER PRIMARY KEY);
    INSERT INTO CountryRegionData VALUES(38);
    CREATE TABLE Stations(stationId INTEGER PRIMARY KEY NOT NULL, country INTEGER NOT NULL, ecc INTEGER NOT NULL, piSid INTEGER NOT NULL, linkedPi INTEGER NOT NULL, ensembleId INTEGER NOT NULL, scidi INTEGER NOT NULL, subChannelId INTEGER NOT NULL, frequency INTEGER NOT NULL, longName TEXT, shortName TEXT NOT NULL, type TEXT NOT NULL, logoId INTEGER NOT NULL, regionalScope TEXT, networkStatus TEXT, gpsPosition TEXT, power INTEGER, height INTEGER, radiationMode TEXT, descriptor TEXT, textToSpeech TEXT, asr TEXT, language TEXT);
    INSERT INTO Stations(stationId,country,ecc,piSid,linkedPi,ensembleId,scidi,subChannelId,frequency,shortName,type,logoId) VALUES(85000,38,228,-1,-1,-1,-1,-1,107400,'Demo','FM',85000);
    CREATE TABLE StationLogos(logoId INTEGER PRIMARY KEY NOT NULL,country INTEGER,isOnPreset INTEGER,fileName TEXT,stationLogo BLOB);
    CREATE TABLE DatabaseVersion(versionMajor INTEGER,versionMinor INTEGER,versionRevision INTEGER,creationDate TEXT,regionCode TEXT);
    INSERT INTO DatabaseVersion VALUES(1,26,1,'2026-08-23','Europe');
    ").unwrap();
    let mut opts = options(false);
    opts.country.id = 38;
    build_database(
        &src,
        &out,
        &table(),
        &[logo(fm(0xC010, "New FM"), [10, 20, 30, 255])],
        &opts,
    )
    .unwrap();
    let db = Connection::open(out).unwrap();
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM Stations WHERE country=38 AND linkedPi=-1 AND scidi=-1 AND subChannelId=-1 AND ensembleId=-1"
        ),
        3
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM StationLogos WHERE country=-1 AND fileName='-1' AND typeof(fileName)='text'"
        ),
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT versionRevision FROM DatabaseVersion WHERE regionCode='Europe'"
        ),
        2
    );
}
