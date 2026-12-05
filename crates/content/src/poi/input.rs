use serde_json::Value;

use super::error::PoiError;
use super::model::Point;

#[derive(Debug, Default)]
pub struct Parsed {
    pub points: Vec<Point>,
    /// Features that were not points (lines, polygons) or had no geometry.
    pub skipped: usize,
}

/// Reads a GeoJSON `FeatureCollection`, a single `Feature` or a bare `Point`.
/// Properties use the plain keys below or their OSM `addr:` forms. A feature
/// without a name gets `default_name`, which is how speed cameras work.
pub fn parse_geojson(text: &str, default_name: Option<&str>) -> Result<Parsed, PoiError> {
    let root: Value = serde_json::from_str(text).map_err(|e| PoiError::Input {
        line: e.line(),
        reason: e.to_string(),
    })?;
    let bad = |reason: &str| PoiError::Input {
        line: 0,
        reason: reason.to_owned(),
    };
    let features: Vec<&Value> = match root.get("type").and_then(Value::as_str) {
        Some("FeatureCollection") => root
            .get("features")
            .and_then(Value::as_array)
            .ok_or_else(|| bad("FeatureCollection without features"))?
            .iter()
            .collect(),
        Some("Feature" | "Point") => vec![&root],
        _ => return Err(bad("not a GeoJSON Feature, FeatureCollection or Point")),
    };
    let mut parsed = Parsed::default();
    for (i, feature) in features.iter().enumerate() {
        let geometry = if feature.get("type").and_then(Value::as_str) == Some("Point") {
            Some(*feature)
        } else {
            feature.get("geometry").filter(|g| !g.is_null())
        };
        let Some(geometry) = geometry else {
            parsed.skipped += 1;
            continue;
        };
        if geometry.get("type").and_then(Value::as_str) != Some("Point") {
            parsed.skipped += 1;
            continue;
        }
        let coords = geometry
            .get("coordinates")
            .and_then(Value::as_array)
            .filter(|c| c.len() >= 2);
        let (Some(lon), Some(lat)) = (
            coords.and_then(|c| c[0].as_f64()),
            coords.and_then(|c| c[1].as_f64()),
        ) else {
            return Err(PoiError::Input {
                line: i + 1,
                reason: "feature has no numeric coordinates".into(),
            });
        };
        let props = feature.get("properties");
        let prop = |keys: &[&str]| -> Option<String> {
            keys.iter()
                .find_map(|k| props?.get(*k))
                .and_then(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .and_then(|s| clean(&s))
        };
        let name = prop(&["name"]).or_else(|| default_name.and_then(clean));
        let Some(name) = name else {
            return Err(PoiError::Input {
                line: i + 1,
                reason: "feature has no name and no default name was given".into(),
            });
        };
        parsed.points.push(Point {
            lat,
            lon,
            name,
            zip: prop(&["zip", "postcode", "addr:postcode"]),
            city: prop(&["city", "addr:city"]),
            street: prop(&["street", "addr:street"]),
            house_number: prop(&["house_number", "housenumber", "addr:housenumber"]),
            phone: prop(&["phone", "contact:phone"]),
        });
    }
    Ok(parsed)
}

/// Reads CSV with a header row. Columns: `lat`, `lon`, and optionally `name`,
/// `zip`, `city`, `street`, `house_number`, `phone`.
pub fn parse_csv(text: &str, default_name: Option<&str>) -> Result<Parsed, PoiError> {
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers = reader
        .headers()
        .map_err(|e| PoiError::Input {
            line: 1,
            reason: e.to_string(),
        })?
        .clone();
    let column = |name: &str| {
        headers
            .iter()
            .position(|h| h.trim().eq_ignore_ascii_case(name))
    };
    let (Some(lat_col), Some(lon_col)) = (column("lat"), column("lon")) else {
        return Err(PoiError::Input {
            line: 1,
            reason: "header needs lat and lon columns".into(),
        });
    };
    let (name_col, zip_col, city_col, street_col, house_col, phone_col) = (
        column("name"),
        column("zip"),
        column("city"),
        column("street"),
        column("house_number"),
        column("phone"),
    );
    let mut parsed = Parsed::default();
    for record in reader.records() {
        let record = record.map_err(|e| PoiError::Input {
            line: e.position().map_or(0, |p| p.line() as usize),
            reason: e.to_string(),
        })?;
        let line = record.position().map_or(0, |p| p.line() as usize);
        let field = |col: Option<usize>| col.and_then(|c| record.get(c)).and_then(clean);
        let number = |col: usize, what: &str| -> Result<f64, PoiError> {
            record
                .get(col)
                .and_then(|v| v.trim().parse::<f64>().ok())
                .ok_or_else(|| PoiError::Input {
                    line,
                    reason: format!("{what} is not a number"),
                })
        };
        let name = field(name_col).or_else(|| default_name.and_then(clean));
        let Some(name) = name else {
            return Err(PoiError::Input {
                line,
                reason: "row has no name and no default name was given".into(),
            });
        };
        parsed.points.push(Point {
            lat: number(lat_col, "lat")?,
            lon: number(lon_col, "lon")?,
            name,
            zip: field(zip_col),
            city: field(city_col),
            street: field(street_col),
            house_number: field(house_col),
            phone: field(phone_col),
        });
    }
    Ok(parsed)
}

/// Trims, drops control characters and turns an empty result into `None`.
fn clean(s: &str) -> Option<String> {
    let s: String = s.chars().filter(|c| !c.is_control()).collect();
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const COLLECTION: &str = r#"{
      "type": "FeatureCollection",
      "features": [
        {"type": "Feature", "geometry": {"type": "Point", "coordinates": [30.5234, 50.4501]},
         "properties": {"name": " WOG ", "addr:city": "Kyiv", "addr:street": "Khreshchatyk",
                        "addr:housenumber": 22, "phone": "+380441234567"}},
        {"type": "Feature", "geometry": {"type": "Point", "coordinates": [24.0, 49.8]}, "properties": {}},
        {"type": "Feature", "geometry": {"type": "LineString", "coordinates": [[1, 2], [3, 4]]}, "properties": {"name": "road"}},
        {"type": "Feature", "geometry": null, "properties": {"name": "nowhere"}}
      ]
    }"#;

    #[test]
    fn geojson_points_use_lon_lat_order_and_addr_keys() {
        let parsed = parse_geojson(COLLECTION, Some("Speed camera")).unwrap();
        assert_eq!(parsed.skipped, 2);
        assert_eq!(parsed.points.len(), 2);
        let first = &parsed.points[0];
        assert_eq!((first.lat, first.lon), (50.4501, 30.5234));
        assert_eq!(first.name, "WOG");
        assert_eq!(first.city.as_deref(), Some("Kyiv"));
        assert_eq!(first.house_number.as_deref(), Some("22"));
        assert_eq!(parsed.points[1].name, "Speed camera");
    }

    #[test]
    fn geojson_without_a_name_or_default_is_an_error() {
        let err = parse_geojson(COLLECTION, None).unwrap_err();
        assert!(matches!(err, PoiError::Input { line: 2, .. }), "{err}");
    }

    #[test]
    fn geojson_rejects_other_documents() {
        assert!(parse_geojson("[]", None).is_err());
        assert!(parse_geojson("{\"type\": \"Polygon\"}", None).is_err());
        assert!(parse_geojson("not json", None).is_err());
        let no_coords = r#"{"type":"Feature","geometry":{"type":"Point","coordinates":[]},"properties":{"name":"x"}}"#;
        assert!(parse_geojson(no_coords, None).is_err());
    }

    #[test]
    fn a_single_feature_and_control_characters() {
        let one = "{\"type\":\"Feature\",\"geometry\":{\"type\":\"Point\",\"coordinates\":[1.5,2.5]},\"properties\":{\"name\":\"a\\u0007b\\n\"}}";
        let parsed = parse_geojson(one, None).unwrap();
        assert_eq!(parsed.points[0].name, "ab");
    }

    #[test]
    fn csv_reads_quoted_fields_and_any_column_order() {
        let text = "name,lon,lat,city,phone\n\"Shop, big\",30.5,50.4,Kyiv,\n,24.0,49.8,,\n";
        let parsed = parse_csv(text, Some("Camera")).unwrap();
        assert_eq!(parsed.points.len(), 2);
        assert_eq!(parsed.points[0].name, "Shop, big");
        assert_eq!(parsed.points[0].lat, 50.4);
        assert_eq!(parsed.points[0].phone, None);
        assert_eq!(parsed.points[1].name, "Camera");
    }

    #[test]
    fn csv_errors_name_the_line() {
        assert!(parse_csv("name,city\na,b\n", None).is_err());
        let err = parse_csv("lat,lon,name\n50,30,a\nabc,30,b\n", None).unwrap_err();
        assert!(matches!(err, PoiError::Input { line: 3, .. }), "{err}");
        let err = parse_csv("lat,lon\n50,30\n", None).unwrap_err();
        assert!(matches!(err, PoiError::Input { line: 2, .. }), "{err}");
    }
}
