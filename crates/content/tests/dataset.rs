#![allow(clippy::unwrap_used)]

use vagflash_content::poi::{
    CameraClass, Date, Element, Family, Language, Point, QUERY_CAMERAS, QUERY_CHARGERS, QUERY_FUEL,
    Sources, attribution, build, dedupe, fuel_brand, parse_mapatlas, parse_ocm, parse_overpass,
    ukraine_set,
};
use vagflash_verify::metainfo::Metainfo;

const OVERPASS_FUEL: &str = r#"{
  "version": 0.6, "generator": "Overpass API", "elements": [
    {"type": "node", "id": 1, "lat": 50.45, "lon": 30.52, "tags": {"amenity": "fuel", "brand": "WOG", "name": "WOG Khreshchatyk", "addr:city": "Kyiv", "addr:street": "Khreshchatyk", "addr:housenumber": "22", "phone": "+380441234567"}},
    {"type": "way", "id": 2, "center": {"lat": 49.84, "lon": 24.03}, "tags": {"amenity": "fuel", "name": "ОККО", "operator": "ТОВ Окко"}},
    {"type": "node", "id": 3, "lat": 48.46, "lon": 35.04, "tags": {"amenity": "fuel", "name": "Kloster Garage"}},
    {"type": "node", "id": 4, "lat": 46.48, "lon": 30.72, "tags": {"amenity": "fuel"}},
    {"type": "way", "id": 5, "tags": {"amenity": "fuel", "name": "no position"}},
    {"type": "node", "id": 6, "lat": 50.4501, "lon": 30.5201, "tags": {"amenity": "fuel", "brand": "WOG"}}
  ]}"#;

const OVERPASS_CAMERAS: &str = r#"{"elements": [
    {"type": "node", "id": 10, "lat": 50.5, "lon": 30.6, "tags": {"highway": "speed_camera", "maxspeed": "50"}},
    {"type": "node", "id": 11, "lat": 49.0, "lon": 28.0, "tags": {"highway": "speed_camera", "maxspeed": "50 mph"}},
    {"type": "node", "id": 12, "lat": 48.0, "lon": 27.0, "tags": {"highway": "speed_camera"}}
]}"#;

const MAPATLAS: &str = r#"{"type": "FeatureCollection", "features": [
  {"type": "Feature", "geometry": {"type": "Point", "coordinates": [30.6, 50.5]}, "properties": {"ref": "a", "class": "spot", "limitKph": 50}},
  {"type": "Feature", "geometry": {"type": "Point", "coordinates": [31.0, 51.0]}, "properties": {"ref": "b", "class": "spot", "limitKph": 60}},
  {"type": "Feature", "geometry": {"type": "Point", "coordinates": [32.0, 52.0]}, "properties": {"ref": "c", "class": "signal"}},
  {"type": "Feature", "geometry": {"type": "Point", "coordinates": [33.0, 49.0]}, "properties": {"ref": "d", "class": "corridor", "limitKph": 500}},
  {"type": "Feature", "geometry": {"type": "Point", "coordinates": [34.0, 49.0]}, "properties": {"ref": "e", "class": "spot", "reportedInactive": true}},
  {"type": "Feature", "geometry": {"type": "Point", "coordinates": [35.0, 49.0]}, "properties": {"ref": "f", "class": "unknown"}}
]}"#;

const OCM: &str = r#"[
  {"ID": 1, "AddressInfo": {"Title": "Charger A", "AddressLine1": "Main st 1", "Town": "Lviv", "Postcode": "79000", "Latitude": 49.84, "Longitude": 24.03, "ContactTelephone1": "+380320000000"}},
  {"ID": 2, "AddressInfo": {"Title": "Charger B", "Latitude": 50.0, "Longitude": 36.0}},
  {"ID": 3, "AddressInfo": {"Title": "No position"}}
]"#;

fn date() -> Date {
    Date::new(2026, 12, 1).unwrap()
}

fn sources() -> Sources {
    Sources {
        osm_cameras: parse_overpass(OVERPASS_CAMERAS).unwrap(),
        osm_fuel: parse_overpass(OVERPASS_FUEL).unwrap(),
        osm_chargers: parse_overpass(r#"{"elements":[{"type":"node","id":20,"lat":49.84,"lon":24.0301,"tags":{"amenity":"charging_station","operator":"Some Network"}}]}"#).unwrap(),
        mapatlas: parse_mapatlas(MAPATLAS).unwrap(),
        ocm: parse_ocm(OCM).unwrap(),
    }
}

#[test]
fn overpass_nodes_and_way_centres_are_read() {
    let elements = parse_overpass(OVERPASS_FUEL).unwrap();
    assert_eq!(elements.len(), 5, "the way without a position is skipped");
    assert_eq!((elements[1].lat, elements[1].lon), (49.84, 24.03));
    assert_eq!(elements[0].tags["addr:city"], "Kyiv");
    assert!(parse_overpass("{}").is_err());
    let timed_out = r#"{"elements": [{"type":"node","id":1,"lat":1.0,"lon":2.0}], "remark": "runtime error: Query timed out"}"#;
    assert!(parse_overpass(timed_out).is_err());
    assert!(parse_overpass("nope").is_err());
}

#[test]
fn fuel_brands_match_whole_words_in_either_script() {
    let elements = parse_overpass(OVERPASS_FUEL).unwrap();
    let brands: Vec<Option<usize>> = elements.iter().map(fuel_brand).collect();
    assert_eq!(brands[0], Some(0), "WOG");
    assert_eq!(brands[1], Some(1), "ОККО");
    assert_eq!(brands[2], None, "Kloster is not KLO");
    assert_eq!(brands[3], None);
    let from_operator = Element {
        lat: 0.0,
        lon: 0.0,
        tags: [("operator".to_owned(), "KLO Group".to_owned())].into(),
    };
    assert_eq!(fuel_brand(&from_operator), Some(6));
}

#[test]
fn mapatlas_keeps_working_cameras_with_sane_limits() {
    let cameras = parse_mapatlas(MAPATLAS).unwrap();
    assert_eq!(cameras.len(), 4);
    assert_eq!(cameras[0].class, CameraClass::Spot);
    assert_eq!(cameras[0].limit_kph, Some(50));
    assert_eq!(cameras[2].class, CameraClass::Signal);
    assert_eq!(cameras[3].class, CameraClass::Corridor);
    assert_eq!(cameras[3].limit_kph, None, "500 km/h is not a limit");
    assert!(parse_mapatlas("{}").is_err());
}

#[test]
fn open_charge_map_sites_become_points() {
    let points = parse_ocm(OCM).unwrap();
    assert_eq!(points.len(), 2);
    assert_eq!(points[0].name, "Charger A");
    assert_eq!(points[0].city.as_deref(), Some("Lviv"));
    assert_eq!(points[0].zip.as_deref(), Some("79000"));
    assert_eq!(points[1].street, None);
    assert!(parse_ocm("{}").is_err());
}

#[test]
fn dedupe_drops_points_within_thirty_metres_only() {
    let p = |lat, lon| Point {
        lat,
        lon,
        name: "x".into(),
        ..Point::default()
    };
    // 0.0001 degrees of latitude is about 11 m; 0.0005 is about 56 m.
    let kept = dedupe(vec![
        p(50.0, 30.0),
        p(50.0001, 30.0),
        p(50.0005, 30.0),
        p(50.0, 30.0001),
        p(-10.0, 120.0),
    ]);
    assert_eq!(kept.len(), 3);
    assert_eq!((kept[0].lat, kept[1].lat), (50.0, 50.0005));
    // Across a grid cell border.
    assert_eq!(
        dedupe(vec![p(50.000_99, 30.0), p(50.001_01, 30.0)]).len(),
        1
    );
}

#[test]
fn the_set_has_the_expected_categories_names_and_dedup() {
    let set = ukraine_set(&sources(), date());
    let by_key = |key: &str| set.categories.iter().find(|c| c.key == key).unwrap();
    let keys: Vec<&str> = set.categories.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "speed-camera",
            "red-light-camera",
            "wog",
            "okko",
            "fuel",
            "ev-charger"
        ],
        "empty categories are dropped"
    );

    let cams = by_key("speed-camera");
    let names: Vec<&str> = cams.points.iter().map(|p| p.name.as_str()).collect();
    // OSM first; the MapAtlas camera at the same spot as the first OSM one is dropped.
    assert_eq!(
        names,
        [
            "Камера швидкості 50 км/год",
            "Камера швидкості",
            "Камера швидкості",
            "Камера швидкості 60 км/год",
            "Камера швидкості"
        ]
    );
    assert!(cams.warnable && by_key("red-light-camera").warnable && !by_key("wog").warnable);

    assert_eq!(
        by_key("wog").points.len(),
        1,
        "the two WOG points 14 m apart are one"
    );
    assert_eq!(by_key("wog").points[0].name, "WOG Khreshchatyk");
    assert_eq!(by_key("wog").points[0].city.as_deref(), Some("Kyiv"));
    assert_eq!(by_key("fuel").points.len(), 2);
    assert_eq!(by_key("fuel").points[1].name, "АЗС");

    let chargers = by_key("ev-charger");
    assert_eq!(
        chargers.points.len(),
        2,
        "OSM charger at 8 m from the Open Charge Map one wins"
    );
    assert_eq!(chargers.points[0].name, "Some Network");
}

#[test]
fn the_set_builds_for_both_families_and_verifies() {
    let set = ukraine_set(&sources(), date());
    for family in [
        Family::High,
        Family::Tsd {
            language: Language::new("uk_UA").unwrap(),
        },
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("out");
        let report = build(&set, &family, &root).unwrap();
        assert_eq!(report.points, set.point_count());
        let result = Metainfo::read(&root.join("metainfo2.txt"))
            .unwrap()
            .verify(&root);
        assert!(
            result.is_ok(),
            "{family:?}: {:?}",
            result.failures().collect::<Vec<_>>()
        );
    }
}

#[test]
fn attribution_names_every_source_in_use() {
    let all = sources();
    let set = ukraine_set(&all, date());
    let text = attribution(&set, &all);
    for needle in [
        "OpenStreetMap contributors",
        "ODbL 1.0",
        "MapAtlas",
        "CC BY 4.0",
        "Open Charge Map",
        "Lucide",
        "01.12.2026",
    ] {
        assert!(text.contains(needle), "{needle}");
    }
    assert!(text.contains(&format!("{} points", set.point_count())));

    let osm_only = Sources {
        osm_cameras: all.osm_cameras,
        ..Sources::default()
    };
    let set = ukraine_set(&osm_only, date());
    let text = attribution(&set, &osm_only);
    assert!(
        text.contains("OpenStreetMap")
            && !text.contains("MapAtlas")
            && !text.contains("Open Charge Map")
    );
}

#[test]
fn queries_ask_for_ukraine_only() {
    for q in [QUERY_CAMERAS, QUERY_FUEL, QUERY_CHARGERS] {
        assert!(
            q.contains("\"ISO3166-1\"=\"UA\"") && q.starts_with("[out:json][timeout:"),
            "{q}"
        );
    }
}
