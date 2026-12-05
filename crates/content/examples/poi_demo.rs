//! Builds a tiny MIB2 High package from made-up points near Kyiv, for trying
//! the format on a real unit:
//!
//! cargo run -p vagflash-content --example poi_demo -- <empty output folder> [high|tsd]

use std::path::PathBuf;
use std::process::ExitCode;

use vagflash_content::poi::{
    Category, Date, Family, Glyph, Icon, Language, PoiSet, Point, Rgb, build,
};

fn category(
    key: &str,
    en: &str,
    uk: &str,
    glyph: Glyph,
    color: Rgb,
    warnable: bool,
    points: Vec<Point>,
) -> Category {
    let names = [(Language::EN_GB, en), ("uk_UA", uk)]
        .into_iter()
        .filter_map(|(code, name)| Some((Language::new(code).ok()?, name.to_owned())))
        .collect();
    Category {
        key: key.to_owned(),
        names,
        icon: Icon { glyph, color },
        warnable,
        zoom_max: if warnable { 200 } else { 9 },
        points,
    }
}

fn point(lat: f64, lon: f64, name: &str) -> Point {
    Point {
        lat,
        lon,
        name: name.to_owned(),
        ..Point::default()
    }
}

fn main() -> ExitCode {
    let Some(out) = std::env::args().nth(1).map(PathBuf::from) else {
        eprintln!("usage: poi_demo <output folder>");
        return ExitCode::FAILURE;
    };
    let Some(date) = Date::new(2026, 12, 6) else {
        return ExitCode::FAILURE;
    };
    let set = PoiSet {
        date,
        categories: vec![
            category(
                "camera",
                "Speed cameras",
                "Камери швидкості",
                Glyph::Camera,
                Rgb(0xc6, 0x28, 0x28),
                true,
                vec![
                    point(50.4501, 30.5234, "Speed camera 1"),
                    point(50.4547, 30.5238, "Speed camera 2"),
                ],
            ),
            category(
                "fuel",
                "Fuel",
                "АЗС",
                Glyph::Fuel,
                Rgb(0x15, 0x65, 0xc0),
                false,
                vec![point(50.4470, 30.5200, "Demo fuel station")],
            ),
            category(
                "charger",
                "EV chargers",
                "Зарядні станції",
                Glyph::Zap,
                Rgb(0x2e, 0x7d, 0x32),
                false,
                vec![point(50.4430, 30.5160, "Demo charger")],
            ),
        ],
    };
    let family = match std::env::args().nth(2).as_deref() {
        None | Some("high") => Family::High,
        Some("tsd") => match Language::new("uk_UA") {
            Ok(language) => Family::Tsd { language },
            Err(_) => return ExitCode::FAILURE,
        },
        Some(other) => {
            eprintln!("unknown family {other:?}");
            return ExitCode::FAILURE;
        }
    };
    match build(&set, &family, &out) {
        Ok(report) => {
            println!(
                "{} points, {} files, {} bytes",
                report.points, report.files, report.bytes
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
