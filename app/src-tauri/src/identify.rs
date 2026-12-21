//! Live decoding of what the user types on the identification screen.

use serde::Serialize;
use tauri::{AppHandle, Runtime};
use vagflash_catalog::{
    Content, engine,
    types::{Brand, Build},
};
use vagflash_core::status::matches_brand;
use vagflash_core::{HardwarePartNumber, MuVersion, ParseError, Train, TrainPart};

use crate::error::{CommandError, CommandResult};
use crate::prepare::plan::{Evidence, evidence_kind};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct CatalogBuild {
    pub mu: Option<String>,
    pub conflict: bool,
    pub sources: Vec<Evidence>,
    pub archive_preview: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct DecodedTrain {
    pub canonical: String,
    pub prefix: String,
    /// Catalog family id.
    pub family: String,
    /// Supplier id, `unknown` when the train does not tell.
    pub supplier: String,
    pub region: Option<String>,
    pub brand: Option<String>,
    pub suggested_brand: Option<Brand>,
    pub platform: Option<String>,
    pub build: Option<String>,
    /// Parts kept as written because the layout of this family is not confirmed.
    pub raw_parts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catalog_build: Option<CatalogBuild>,
}

fn part_name(part: TrainPart) -> &'static str {
    match part {
        TrainPart::Whole => "whole",
        TrainPart::Prefix => "prefix",
        TrainPart::Region => "region",
        TrainPart::Brand => "brand",
        TrainPart::Platform => "platform",
        TrainPart::Build => "build",
    }
}

fn train_error(error: &ParseError) -> CommandError {
    let code = match error {
        ParseError::Missing(part) => format!("train_missing_{}", part_name(*part)),
        other => format!("train_{}", other.code()),
    };
    let err = CommandError::new(code).with("part", part_name(error.part()));
    match error {
        ParseError::EmptyPart(position) => err.with("position", position),
        ParseError::UnknownPrefix(value)
        | ParseError::InvalidRegion(value)
        | ParseError::InvalidBrand(value)
        | ParseError::InvalidPlatform(value)
        | ParseError::InvalidBuild(value) => err.with("value", value),
        ParseError::Empty | ParseError::Missing(_) | ParseError::TooManyParts => err,
    }
}

fn suggested_brand(train: &Train) -> Option<Brand> {
    use Brand::{Audi, Cupra, Seat, Skoda, Volkswagen};

    let mut brands = [Volkswagen, Skoda, Seat, Cupra, Audi]
        .into_iter()
        .filter(|&brand| matches_brand(train, engine::brand(brand)));
    let first = brands.next()?;
    // SE trains can belong to either SEAT or CUPRA.
    brands.next().is_none().then_some(first)
}

pub fn decode(input: &str) -> CommandResult<DecodedTrain> {
    let train = Train::parse(input).map_err(|e| train_error(&e))?;
    let supplier = serde_json::to_value(train.supplier())
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned());
    Ok(DecodedTrain {
        canonical: train.to_string(),
        prefix: train.prefix().as_str().to_owned(),
        family: train.family().id().to_owned(),
        supplier,
        region: train.region().map(|r| r.as_str().to_owned()),
        brand: train.brand().map(|b| b.as_str().to_owned()),
        suggested_brand: suggested_brand(&train),
        platform: train.platform().map(|p| p.as_str().to_owned()),
        build: train.build().map(ToString::to_string),
        raw_parts: train.raw_parts().to_vec(),
        catalog_build: None,
    })
}

// Keep filename lookup out of Train::parse. An archive is never an installed version.
fn archive_stem(input: &str) -> Option<&str> {
    let (stem, ext) = input.trim().rsplit_once('.')?;
    if !["7z", "zip", "rar"]
        .iter()
        .any(|e| ext.eq_ignore_ascii_case(e))
    {
        return None;
    }
    if let Some((base, copy)) = stem.strip_suffix(')').and_then(|s| s.rsplit_once(" ("))
        && !copy.is_empty()
        && copy.bytes().all(|b| b.is_ascii_digit())
    {
        return Some(base);
    }
    Some(stem)
}

fn archive_matches(stem: &str, build: &Build, id: &str) -> bool {
    if !id.starts_with("MST2_") || !stem.starts_with(id) {
        return false;
    }
    let Some(info) = &build.firmware else {
        return false;
    };
    if info
        .archive_name
        .as_deref()
        .and_then(archive_stem)
        .is_some_and(|s| stem.eq_ignore_ascii_case(s))
    {
        return true;
    }
    let suffix = &stem[id.len()..];
    if suffix.is_empty() {
        return true;
    }
    // https://mibvault.com/files/MST2%20-TechniSat%20Preh/Firmware/VW_PQ/EU
    if let Some(digits) = suffix.strip_prefix('-')
        && build
            .mu_version
            .as_deref()
            .and_then(|m| m.strip_prefix("MU"))
            == Some(digits)
    {
        return true;
    }
    let Some(labels) = suffix.strip_prefix(['_', '-', ' ']) else {
        return false;
    };
    labels.split(['_', '-', ' ']).all(|label| {
        build.mu_version.as_deref() == Some(label)
            || vagflash_core::SoftwarePartNumber::parse(label).is_ok()
    })
}

fn lookup(input: &str, content: &Content) -> CommandResult<DecodedTrain> {
    let stem = archive_stem(input).map(str::to_ascii_uppercase);
    let mut decoded = if let Some(name) = &stem {
        let Some(build) = content
            .builds
            .iter()
            .find(|b| archive_matches(name, b, &format!("{}_{}", b.train, b.code())))
        else {
            return decode(input);
        };
        decode(&format!("{}_{}", build.train, build.code()))?
    } else {
        decode(input)?
    };
    if let Some(build) = engine::listed_build(content, &decoded.canonical) {
        let conflict = build.firmware.as_ref().is_some_and(|f| f.conflict);
        decoded.catalog_build = Some(CatalogBuild {
            mu: if conflict {
                None
            } else {
                build.mu_version.clone()
            },
            conflict,
            sources: build
                .sources
                .iter()
                .map(|s| Evidence {
                    url: s.url.clone(),
                    kind: evidence_kind(content, s),
                })
                .collect(),
            archive_preview: stem.is_some(),
            variants: build
                .firmware
                .as_ref()
                .map(|f| f.variants.clone())
                .unwrap_or_default(),
        });
    }
    Ok(decoded)
}

#[tauri::command]
#[specta::specta]
pub fn decode_train<R: Runtime>(app: AppHandle<R>, input: String) -> CommandResult<DecodedTrain> {
    match crate::catalog::state(&app) {
        Some(catalog) => lookup(&input, &catalog.content),
        None => decode(&input),
    }
}

/// Returns the canonical form, such as `MU1329`.
#[tauri::command]
#[specta::specta]
pub fn check_mu_version(input: String) -> CommandResult<String> {
    MuVersion::parse(&input)
        .map(|v| v.to_string())
        .map_err(|_| CommandError::new("mu_version_invalid"))
}

/// Returns the part number without separators.
#[tauri::command]
#[specta::specta]
pub fn check_hardware_part_number(input: String) -> CommandResult<String> {
    HardwarePartNumber::parse(&input)
        .map(|v| v.to_string())
        .map_err(|_| CommandError::new("hardware_part_number_invalid"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> Content {
        vagflash_catalog::compile::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
        )
        .content
    }

    #[test]
    fn every_vw_listing_decodes_and_reference_only_builds_have_no_route() {
        let content = content();
        let graph = engine::firmware(&content);
        for b in content.builds.iter().filter(|b| b.train.contains("_VW")) {
            let id = format!("{}_{}", b.train, b.code());
            let unit = lookup(&id.to_ascii_lowercase(), &content).unwrap();
            assert_eq!(unit.suggested_brand, Some(Brand::Volkswagen), "{id}");
            let record = unit.catalog_build.unwrap();
            assert!(
                !record.sources.is_empty() && !record.archive_preview,
                "{id}"
            );
            let parsed = Train::parse(&id).unwrap();
            assert_eq!(graph.get(&parsed).is_some(), b.firmware.is_some(), "{id}");
            if record.conflict {
                assert!(record.mu.is_none());
            } else {
                assert_eq!(record.mu, b.mu_version, "{id}");
            }
            if let Some(name) = b.firmware.as_ref().and_then(|f| f.archive_name.as_ref())
                && id.starts_with("MST2_")
            {
                let file = lookup(name, &content).unwrap();
                assert!(file.canonical.eq_ignore_ascii_case(&id), "{name}");
                assert!(file.catalog_build.unwrap().archive_preview, "{name}");
            }
        }
    }

    #[test]
    fn exact_build_lookup_keeps_markets_and_suppliers_separate() {
        let content = content();
        for (id, mu) in [
            ("MST2_US_VW_P0216D", Some("MU0597")),
            ("MST2_EU_VW_P0216D", Some("MU0617")),
            ("MST2_US_VW_PQ_P0241T", Some("MU0241")),
            ("MST2_US_VW_ZR_P0241T", None),
            ("MST2_US_VW_K0642D", None),
            ("CNS2_CN_VW_P0101D", Some("MU0436")),
            ("MEN2_WW_VWPQM_P2210L", None),
            ("MOI3_EU_VW_R9690L", Some("MU1969")),
        ] {
            let record = lookup(id, &content).unwrap().catalog_build.unwrap();
            assert_eq!(record.mu.as_deref(), mu, "{id}");
        }
        assert!(
            lookup("MST2_EU_VW_P9999D", &content)
                .unwrap()
                .catalog_build
                .is_none()
        );
        assert!(
            lookup("MST2_US_VW_ZR_P0253T", &content)
                .unwrap()
                .catalog_build
                .unwrap()
                .conflict
        );
    }

    #[test]
    fn archive_names_are_preview_only_and_require_one_known_train() {
        let content = content();
        for (name, id) in [
            ("MST2_EU_VW_PQ_P0245T-0245.7z", "MST2_EU_VW_PQ_P0245T"),
            (
                "mst2_eu_vw_pq_p0255t 3G8919360FD (1).RAR",
                "MST2_EU_VW_PQ_P0255T",
            ),
            (
                "MST2_EU_VW_ZR_P0480T-3G0919360QQ.7z",
                "MST2_EU_VW_ZR_P0480T",
            ),
            ("MST2_EU_VW_P0227D_MU0629.zip", "MST2_EU_VW_P0227D"),
        ] {
            let unit = lookup(name, &content).unwrap();
            assert_eq!(unit.canonical, id);
            assert!(unit.catalog_build.unwrap().archive_preview);
            assert!(Train::parse(name).is_err());
        }
        for name in [
            "MST2_EU_VW_P9999D.7z",
            "MST2_EU_VW_P0227D_MU0633.zip",
            "MST2_EU_VW_PQ_P0245T-0255.7z",
            "MST2_EU_VW_P0227D_MST2_US_VW_P0216D.zip",
            "MST2_EU_VW_ZR_P0480_MU0480.zip",
            "MST2_EU_VW_ZR_P0480T_FEC_ALL.7z",
            "MST2_EU_VW_ZR_P0480T.zip.part",
        ] {
            assert!(lookup(name, &content).is_err(), "{name}");
        }
    }

    #[test]
    fn decodes_parts() {
        let t = decode(" mst2_eu_vw_zr_p0480t ").unwrap();
        assert_eq!(t.canonical, "MST2_EU_vw_ZR_P0480T");
        assert_eq!(t.family, "mib2_standard");
        assert_eq!(t.supplier, "technisat_preh");
        assert_eq!(t.region.as_deref(), Some("EU"));
        assert_eq!(t.suggested_brand, Some(Brand::Volkswagen));
        assert_eq!(t.platform.as_deref(), Some("ZR"));
        assert_eq!(t.build.as_deref(), Some("P0480T"));
    }

    #[test]
    fn suggests_only_a_unique_brand_and_keeps_the_variant() {
        let vw = decode("MHI2_ER_VWG11_K4526").unwrap();
        assert_eq!(vw.brand.as_deref(), Some("VWG11"));
        assert_eq!(vw.suggested_brand, Some(Brand::Volkswagen));
        for (input, expected) in [
            ("MST2_EU_SK_ZR_P0478T", Some(Brand::Skoda)),
            ("MHI2_ER_AUG22_S2116", Some(Brand::Audi)),
            ("MHI2_ER_SEG11_P4709", None),
            ("MST2_EU_SE_ZR_P0478T", None),
            ("MHI2_ER_XX_K4526", None),
            ("HNav_EU_K0257_6_D1", None),
        ] {
            assert_eq!(decode(input).unwrap().suggested_brand, expected, "{input}");
        }
    }

    #[test]
    fn errors_carry_code_and_value() {
        let err = decode("MHI2_ER_VWG11_X1").unwrap_err();
        assert_eq!(err.code, "train_invalid_build");
        assert_eq!(err.params["value"], "X1");
        assert_eq!(err.params["part"], "build");
        assert_eq!(decode("MHI2_ER").unwrap_err().code, "train_missing_brand");
        assert_eq!(decode("").unwrap_err().code, "train_empty");
        let err = decode("MHI2__X_P1").unwrap_err();
        assert_eq!(err.code, "train_empty_part");
        assert_eq!(err.params["position"], "2");
    }

    #[test]
    fn identifiers() {
        assert_eq!(check_mu_version("1329".into()).unwrap(), "MU1329");
        assert_eq!(
            check_mu_version("x".into()).unwrap_err().code,
            "mu_version_invalid"
        );
        assert_eq!(
            check_hardware_part_number("3q0 035 846 a".into()).unwrap(),
            "3Q0035846A"
        );
        assert_eq!(
            check_hardware_part_number("123".into()).unwrap_err().code,
            "hardware_part_number_invalid"
        );
    }
}
