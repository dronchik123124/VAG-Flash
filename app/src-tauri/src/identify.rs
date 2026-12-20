//! Live decoding of what the user types on the identification screen.

use serde::Serialize;
use vagflash_catalog::{engine, types::Brand};
use vagflash_core::status::matches_brand;
use vagflash_core::{HardwarePartNumber, MuVersion, ParseError, Train, TrainPart};

use crate::error::{CommandError, CommandResult};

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
    })
}

#[tauri::command]
#[specta::specta]
pub fn decode_train(input: String) -> CommandResult<DecodedTrain> {
    decode(&input)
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
