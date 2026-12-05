//! Personal POI packages: the points, their icons and the files a unit reads
//! from an SD card.
//!
//! The layout comes from a package that is known to work on MIB2 High units
//! (see `docs/SOURCES.md`), not from any published specification.

mod dataset;
mod db;
mod error;
mod icons;
mod input;
mod model;
mod morton;
mod package;
mod text;

pub use dataset::{
    CameraClass, DUPLICATE_RADIUS_M, Element, MAPATLAS_UA_URL, MapAtlasCamera, OCM_URL,
    QUERY_CAMERAS, QUERY_CHARGERS, QUERY_FUEL, Sources, attribution, dedupe, fuel_brand,
    parse_mapatlas, parse_ocm, parse_overpass, ukraine_set,
};
pub use db::{HIGH_SCHEMA, TSD_SCHEMA};
pub use error::PoiError;
pub use icons::{Glyph, render_png};
pub use input::{Parsed, parse_csv, parse_geojson};
pub use model::{Category, Date, Family, Icon, Language, MAX_CATEGORIES, PoiSet, Point, Rgb};
pub use package::{BuildReport, FILE_NAME, build};
pub use text::SCALES;
