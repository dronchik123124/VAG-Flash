//! The monthly Ukrainian set: speed cameras, fuel stations by brand and EV chargers,
//! from OpenStreetMap (Overpass), the MapAtlas camera index and Open Charge Map.
//! Everything here is pure; downloading lives in `cargo xtask poi`.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use super::error::PoiError;
use super::icons::Glyph;
use super::model::{Category, Date, Icon, Language, PoiSet, Point, Rgb};

/// Two points of one category closer than this are the same place.
pub const DUPLICATE_RADIUS_M: f64 = 30.0;

// One query per dataset. The area is Ukraine as OSM defines it.
pub const QUERY_CAMERAS: &str = "[out:json][timeout:180];\narea[\"ISO3166-1\"=\"UA\"][admin_level=2]->.ua;\nnode[\"highway\"=\"speed_camera\"](area.ua);\nout;\n";
pub const QUERY_FUEL: &str = "[out:json][timeout:180];\narea[\"ISO3166-1\"=\"UA\"][admin_level=2]->.ua;\nnwr[\"amenity\"=\"fuel\"](area.ua);\nout center tags;\n";
pub const QUERY_CHARGERS: &str = "[out:json][timeout:180];\narea[\"ISO3166-1\"=\"UA\"][admin_level=2]->.ua;\nnwr[\"amenity\"=\"charging_station\"](area.ua);\nout center tags;\n";

pub const MAPATLAS_UA_URL: &str = "https://mapatlas.eu/data/camera-index/UA.geojson";
pub const OCM_URL: &str = "https://api.openchargemap.io/v3/poi";

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub lat: f64,
    pub lon: f64,
    pub tags: BTreeMap<String, String>,
}

impl Element {
    fn tag(&self, key: &str) -> Option<&str> {
        self.tags
            .get(key)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
    }
}

/// Elements of an Overpass JSON answer. Ways and relations carry a `center`.
pub fn parse_overpass(text: &str) -> Result<Vec<Element>, PoiError> {
    let root: Value = serde_json::from_str(text).map_err(|e| PoiError::Input {
        line: e.line(),
        reason: e.to_string(),
    })?;
    // A timed-out or overloaded query still answers with JSON, carrying a remark and
    // whatever it had found; publishing that would drop stations silently.
    if let Some(remark) = root.get("remark").and_then(Value::as_str) {
        return Err(PoiError::Input {
            line: 0,
            reason: format!("Overpass remark: {remark}"),
        });
    }
    let elements = root
        .get("elements")
        .and_then(Value::as_array)
        .ok_or_else(|| PoiError::Input {
            line: 0,
            reason: "no elements array in the Overpass answer".into(),
        })?;
    let mut out = Vec::with_capacity(elements.len());
    for e in elements {
        let place = e.get("center").unwrap_or(e);
        let (Some(lat), Some(lon)) = (
            place.get("lat").and_then(Value::as_f64),
            place.get("lon").and_then(Value::as_f64),
        ) else {
            continue;
        };
        let tags = e
            .get("tags")
            .and_then(Value::as_object)
            .map(|t| {
                t.iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                    .collect()
            })
            .unwrap_or_default();
        out.push(Element { lat, lon, tags });
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraClass {
    /// Fixed point speed camera.
    Spot,
    /// Red light camera.
    Signal,
    /// Average speed section.
    Corridor,
    Adaptive,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapAtlasCamera {
    pub lat: f64,
    pub lon: f64,
    pub class: CameraClass,
    pub limit_kph: Option<u32>,
}

/// The per-country GeoJSON of the MapAtlas camera index. Cameras a reporter marked as
/// not operating are left out.
pub fn parse_mapatlas(text: &str) -> Result<Vec<MapAtlasCamera>, PoiError> {
    let root: Value = serde_json::from_str(text).map_err(|e| PoiError::Input {
        line: e.line(),
        reason: e.to_string(),
    })?;
    let features = root
        .get("features")
        .and_then(Value::as_array)
        .ok_or_else(|| PoiError::Input {
            line: 0,
            reason: "no features array in the MapAtlas file".into(),
        })?;
    let mut out = Vec::new();
    for f in features {
        let coords = f.pointer("/geometry/coordinates").and_then(Value::as_array);
        let (Some(lon), Some(lat)) = (
            coords.and_then(|c| c.first()).and_then(Value::as_f64),
            coords.and_then(|c| c.get(1)).and_then(Value::as_f64),
        ) else {
            continue;
        };
        let props = f.get("properties");
        let class = match props.and_then(|p| p.get("class")).and_then(Value::as_str) {
            Some("spot") => CameraClass::Spot,
            Some("signal") => CameraClass::Signal,
            Some("corridor") => CameraClass::Corridor,
            Some("adaptive") => CameraClass::Adaptive,
            _ => continue,
        };
        if props
            .and_then(|p| p.get("reportedInactive"))
            .and_then(Value::as_bool)
            == Some(true)
        {
            continue;
        }
        let limit_kph = props
            .and_then(|p| p.get("limitKph"))
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| (5..=200).contains(v));
        out.push(MapAtlasCamera {
            lat,
            lon,
            class,
            limit_kph,
        });
    }
    Ok(out)
}

/// Charging sites from the Open Charge Map `poi` answer.
pub fn parse_ocm(text: &str) -> Result<Vec<Point>, PoiError> {
    let root: Value = serde_json::from_str(text).map_err(|e| PoiError::Input {
        line: e.line(),
        reason: e.to_string(),
    })?;
    let sites = root.as_array().ok_or_else(|| PoiError::Input {
        line: 0,
        reason: "the Open Charge Map answer is not a list".into(),
    })?;
    let mut out = Vec::new();
    for site in sites {
        let Some(info) = site.get("AddressInfo") else {
            continue;
        };
        let (Some(lat), Some(lon)) = (
            info.get("Latitude").and_then(Value::as_f64),
            info.get("Longitude").and_then(Value::as_f64),
        ) else {
            continue;
        };
        let text = |key: &str| {
            info.get(key)
                .and_then(Value::as_str)
                .map(clean)
                .filter(|s| !s.is_empty())
        };
        out.push(Point {
            lat,
            lon,
            name: text("Title").unwrap_or_else(|| CHARGER_NAME.to_owned()),
            zip: text("Postcode"),
            city: text("Town"),
            street: text("AddressLine1"),
            house_number: None,
            phone: text("ContactTelephone1"),
        });
    }
    Ok(out)
}

#[derive(Debug, Default)]
pub struct Sources {
    pub osm_cameras: Vec<Element>,
    pub osm_fuel: Vec<Element>,
    pub osm_chargers: Vec<Element>,
    pub mapatlas: Vec<MapAtlasCamera>,
    pub ocm: Vec<Point>,
}

const CAMERA_NAME: &str = "Камера швидкості";
const RED_LIGHT_NAME: &str = "Камера на світлофорі";
const FUEL_NAME: &str = "АЗС";
const CHARGER_NAME: &str = "Зарядна станція";

/// Brands with their own category, as tokens of the lowercase `brand`, `name` or `operator`
/// tag. Tokens, not substrings, so that `klo` does not match `Kloster`.
const FUEL_BRANDS: [(&str, &str, &str, &[&str], Rgb); 8] = [
    ("wog", "WOG", "WOG", &["wog"], Rgb(0x2e, 0x7d, 0x32)),
    (
        "okko",
        "OKKO",
        "OKKO",
        &["okko", "окко"],
        Rgb(0xe6, 0x51, 0x00),
    ),
    ("upg", "UPG", "UPG", &["upg"], Rgb(0x1e, 0x88, 0xe5)),
    (
        "socar",
        "SOCAR",
        "SOCAR",
        &["socar", "сокар"],
        Rgb(0x00, 0x69, 0x9b),
    ),
    (
        "ukrnafta",
        "Ukrnafta",
        "Укрнафта",
        &["ukrnafta", "укрнафта"],
        Rgb(0x1b, 0x5e, 0x20),
    ),
    ("amic", "AMIC", "AMIC", &["amic"], Rgb(0xc6, 0x28, 0x28)),
    ("klo", "KLO", "KLO", &["klo"], Rgb(0x6a, 0x1b, 0x9a)),
    (
        "brsm",
        "BRSM-Nafta",
        "БРСМ-Нафта",
        &["brsm", "брсм"],
        Rgb(0x00, 0x83, 0x8f),
    ),
];

fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Index into `FUEL_BRANDS`, from the first of brand, name and operator that matches.
pub fn fuel_brand(e: &Element) -> Option<usize> {
    ["brand", "name", "operator"].iter().find_map(|key| {
        let toks = tokens(e.tag(key)?);
        FUEL_BRANDS
            .iter()
            .position(|(_, _, _, words, _)| words.iter().any(|w| toks.iter().any(|t| t == w)))
    })
}

/// A plain number of km/h from `maxspeed`; anything with units or lists is ignored.
fn maxspeed_kph(e: &Element) -> Option<u32> {
    e.tag("maxspeed")?
        .parse::<u32>()
        .ok()
        .filter(|v| (5..=200).contains(v))
}

fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn camera_name(base: &str, limit: Option<u32>) -> String {
    match limit {
        Some(kph) => format!("{base} {kph} км/год"),
        None => base.to_owned(),
    }
}

fn address(
    e: &Element,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    let get = |k: &str| e.tag(&format!("addr:{k}")).map(clean);
    (
        get("postcode"),
        get("city"),
        get("street"),
        get("housenumber"),
    )
}

fn element_point(e: &Element, fallback: &str) -> Point {
    let name = e
        .tag("name")
        .or_else(|| e.tag("brand"))
        .or_else(|| e.tag("operator"))
        .map_or_else(|| fallback.to_owned(), clean);
    let (zip, city, street, house_number) = address(e);
    Point {
        lat: e.lat,
        lon: e.lon,
        name: if name.is_empty() {
            fallback.to_owned()
        } else {
            name
        },
        zip,
        city,
        street,
        house_number,
        phone: e.tag("phone").or_else(|| e.tag("contact:phone")).map(clean),
    }
}

fn names(en: &str, uk: &str) -> BTreeMap<Language, String> {
    [(Language::EN_GB, en), ("uk_UA", uk)]
        .into_iter()
        .filter_map(|(code, name)| Some((Language::new(code).ok()?, name.to_owned())))
        .collect()
}

fn category(
    key: &str,
    en: &str,
    uk: &str,
    glyph: Glyph,
    color: Rgb,
    warnable: bool,
    points: Vec<Point>,
) -> Category {
    Category {
        key: key.to_owned(),
        names: names(en, uk),
        icon: Icon { glyph, color },
        warnable,
        zoom_max: if warnable { 200 } else { 9 },
        points,
    }
}

/// Distance in metres between two nearby points; good enough at 30 m.
fn distance_m(a: (f64, f64), b: (f64, f64)) -> f64 {
    const METRES_PER_DEGREE: f64 = 111_320.0;
    let dy = (a.0 - b.0) * METRES_PER_DEGREE;
    let dx = (a.1 - b.1) * METRES_PER_DEGREE * ((a.0 + b.0) / 2.0).to_radians().cos();
    dx.hypot(dy)
}

/// Keeps the first of every group of points within `DUPLICATE_RADIUS_M`. Order is kept.
pub fn dedupe(points: Vec<Point>) -> Vec<Point> {
    // Cells of 0.001 degrees (about 110 m) so that only neighbouring cells are searched.
    let cell = |p: &Point| {
        (
            (p.lat * 1000.0).floor() as i64,
            (p.lon * 1000.0).floor() as i64,
        )
    };
    let mut grid: HashMap<(i64, i64), Vec<(f64, f64)>> = HashMap::new();
    let mut kept = Vec::with_capacity(points.len());
    for p in points {
        let (cy, cx) = cell(&p);
        let near = (cy - 1..=cy + 1).any(|y| {
            (cx - 1..=cx + 1).any(|x| {
                grid.get(&(y, x)).is_some_and(|v| {
                    v.iter()
                        .any(|q| distance_m((p.lat, p.lon), *q) < DUPLICATE_RADIUS_M)
                })
            })
        });
        if !near {
            grid.entry((cy, cx)).or_default().push((p.lat, p.lon));
            kept.push(p);
        }
    }
    kept
}

/// The categories of the monthly package. Empty categories are dropped, so a failed
/// dataset does not leave a category with no points. OSM points come before MapAtlas and
/// Open Charge Map ones, so that on duplicates the fresher OSM point stays.
pub fn ukraine_set(sources: &Sources, date: Date) -> PoiSet {
    let mut cameras: Vec<Point> = sources
        .osm_cameras
        .iter()
        .map(|e| {
            let mut p = element_point(e, CAMERA_NAME);
            p.name = camera_name(CAMERA_NAME, maxspeed_kph(e));
            p
        })
        .collect();
    let mut red_light = Vec::new();
    for c in &sources.mapatlas {
        let point = |base: &str, limit| Point {
            lat: c.lat,
            lon: c.lon,
            name: camera_name(base, limit),
            ..Point::default()
        };
        match c.class {
            CameraClass::Spot | CameraClass::Corridor | CameraClass::Adaptive => {
                cameras.push(point(CAMERA_NAME, c.limit_kph));
            }
            CameraClass::Signal => red_light.push(point(RED_LIGHT_NAME, None)),
        }
    }

    let mut fuel: Vec<Vec<Point>> = vec![Vec::new(); FUEL_BRANDS.len() + 1];
    for e in &sources.osm_fuel {
        let slot = fuel_brand(e).unwrap_or(FUEL_BRANDS.len());
        fuel[slot].push(element_point(e, FUEL_NAME));
    }

    let mut chargers: Vec<Point> = sources
        .osm_chargers
        .iter()
        .map(|e| element_point(e, CHARGER_NAME))
        .collect();
    chargers.extend(sources.ocm.iter().cloned());

    let mut categories = vec![
        category(
            "speed-camera",
            "Speed cameras",
            "Камери швидкості",
            Glyph::Camera,
            Rgb(0xc6, 0x28, 0x28),
            true,
            dedupe(cameras),
        ),
        category(
            "red-light-camera",
            "Red light cameras",
            "Камери на світлофорах",
            Glyph::Construction,
            Rgb(0xef, 0x6c, 0x00),
            true,
            dedupe(red_light),
        ),
    ];
    for ((key, en, uk, _, color), points) in FUEL_BRANDS.iter().zip(fuel.iter_mut()) {
        categories.push(category(
            key,
            en,
            uk,
            Glyph::Fuel,
            *color,
            false,
            dedupe(std::mem::take(points)),
        ));
    }
    categories.push(category(
        "fuel",
        "Fuel stations",
        "Інші АЗС",
        Glyph::Fuel,
        Rgb(0x45, 0x5a, 0x64),
        false,
        dedupe(std::mem::take(&mut fuel[FUEL_BRANDS.len()])),
    ));
    categories.push(category(
        "ev-charger",
        "EV chargers",
        "Зарядні станції",
        Glyph::Zap,
        Rgb(0x2e, 0x7d, 0x32),
        false,
        dedupe(chargers),
    ));
    categories.retain(|c| !c.points.is_empty());
    PoiSet { date, categories }
}

/// `ATTRIBUTION.txt`: the credits the data licenses ask for and what is in this build.
pub fn attribution(set: &PoiSet, sources: &Sources) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "VAG Flash personal POI for Ukraine, {}\n\n",
        set.date.display()
    ));
    out.push_str(&format!(
        "{} points in {} categories:\n",
        set.point_count(),
        set.categories.len()
    ));
    for c in &set.categories {
        let en = c
            .names
            .get(&Language::en_gb())
            .map_or(c.key.as_str(), String::as_str);
        out.push_str(&format!("  {en}: {}\n", c.points.len()));
    }
    out.push_str("\nData sources\n\n");
    out.push_str("OpenStreetMap: speed cameras (highway=speed_camera), fuel stations (amenity=fuel) and charging stations (amenity=charging_station).\n");
    out.push_str("  Contains information from OpenStreetMap, (c) OpenStreetMap contributors, https://www.openstreetmap.org/copyright\n");
    out.push_str("  Available under the Open Database License 1.0, https://opendatacommons.org/licenses/odbl/1-0/\n");
    out.push_str("  The database files in this package are a Derivative Database of OpenStreetMap data and are\n  offered under the same license (ODbL 1.0), with this attribution kept.\n\n");
    if !sources.mapatlas.is_empty() {
        out.push_str("MapAtlas Camera Index, MapMetrics driver reports (Ukraine): speed and red light cameras.\n");
        out.push_str("  MapAtlas, https://mapatlas.eu, licensed under CC BY 4.0, https://creativecommons.org/licenses/by/4.0/\n");
        out.push_str("  Snapshot 2024-05-21; entries within 30 m of an OpenStreetMap camera are left out.\n\n");
    }
    if !sources.ocm.is_empty() {
        out.push_str("Open Charge Map: charging stations.\n");
        out.push_str("  Open Charge Map, https://openchargemap.org, user-contributed data under CC BY 4.0.\n");
        out.push_str("  Data Open Charge Map imported from third parties keeps its own terms.\n\n");
    }
    out.push_str("Icons: Lucide, ISC license, https://lucide.dev\n\n");
    out.push_str("Built by VAG Flash. The data may be wrong or out of date; obey the speed limits and traffic rules.\n");
    out
}
