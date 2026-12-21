//! Read-only comparison of an MST2 manifest with a saved unit.
use std::collections::BTreeSet;

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Runtime};
use vagflash_catalog::{Content, engine, types::TransitionStatus};
use vagflash_core::{MuVersion, Prefix, Supplier, Train, compat::Unit, status};
use vagflash_verify::Metainfo;

use crate::prepare::{plan::unit_of, stage::lists_train};
use crate::{CommandError, CommandResult};

#[derive(Serialize, specta::Type, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ManifestConflict {
    Branch,
    Restrictions,
    Series,
    Older,
    VariantMismatch,
    InstalledMu,
    TargetMu,
    Changed,
}

#[derive(Serialize, specta::Type, Debug)]
pub struct ManifestView {
    release: String,
    mu: String,
    vendor: Option<String>,
    regions: Vec<String>,
    variants: Vec<String>,
    supported_trains: Vec<String>,
    sha256: String,
    observed: Option<bool>,
    transition: Option<TransitionStatus>,
    conflict: Option<ManifestConflict>,
    listed: bool,
}

fn invalid() -> CommandError {
    CommandError::new("mst2_header")
}

pub(crate) fn validate_header(info: &Metainfo, target: &Train) -> CommandResult<()> {
    let mut headers = info
        .sections()
        .iter()
        .filter(|s| s.name.eq_ignore_ascii_case("common"));
    let common = headers.next().ok_or_else(invalid)?;
    if headers.next().is_some()
        || common.entries.len() > 1024
        || common.get("release").is_none()
        || common.get("MUVersion").is_none()
    {
        return Err(invalid());
    }
    let mut seen = BTreeSet::new();
    for entry in &common.entries {
        let key = entry.key.to_ascii_lowercase();
        if key.starts_with("blockedtrains") {
            return Err(invalid());
        }
        for prefix in [
            "variant",
            "region",
            "supportedtrains",
            "release",
            "muversion",
            "vendor",
        ] {
            let Some(n) = key.strip_prefix(prefix) else {
                continue;
            };
            if !n.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let index = if n.is_empty() {
                0
            } else {
                n.parse::<u32>().map_err(|_| invalid())?
            };
            if entry.value.trim().is_empty() || !seen.insert((prefix, index)) {
                return Err(invalid());
            }
        }
    }
    // A component's variant or train constraint cannot describe the whole package.
    let has = |field| seen.iter().any(|(key, _)| *key == field);
    if has("variant") == info.variants().is_empty()
        || has("region") == info.regions().is_empty()
        || has("supportedtrains") == info.supported_trains().is_empty()
        || info.vendor() != common.get("vendor")
        || info.skips_file_check()
        || common
            .get("SkipFileCopyChecksum")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    {
        return Err(invalid());
    }
    if let Some(vendor) = info.vendor() {
        let fits = match vendor.trim().to_ascii_uppercase().as_str() {
            "DELPHI" => target.supplier() == Supplier::Delphi,
            "TECHNISAT" | "TECHNISAT/PREH" | "PREH" => target.supplier() == Supplier::TechnisatPreh,
            _ => false,
        };
        if !fits {
            return Err(CommandError::new("firmware_conflict"));
        }
    }
    Ok(())
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Serialize, specta::Type, Debug)]
pub struct ManifestIndex {
    sha256: String,
    folders: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, specta::Type, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ManifestReport {
    Index(ManifestIndex),
    Firmware(ManifestView),
}

// P0231D has no Release or MU at the root. The same index could be shared by
// several releases, so only the actual variant manifest identifies a build.
// https://mibvault.com/firmware/MST2_EU_VW_P0231D
fn index(
    content: &Content,
    unit: &Unit,
    bytes: &[u8],
    info: &Metainfo,
    variant: &str,
) -> CommandResult<ManifestIndex> {
    let sha256 = digest(bytes);
    let known = content
        .builds
        .iter()
        .filter(|b| b.train.eq_ignore_ascii_case(&unit.train.base()))
        .filter_map(|b| b.firmware.as_ref())
        .any(|f| {
            !f.variant_manifests.is_empty()
                && f.metainfo_sha256
                    .as_ref()
                    .is_some_and(|h| h.eq_ignore_ascii_case(&sha256))
        });
    if !known
        || !info
            .vendor()
            .is_some_and(|v| v.eq_ignore_ascii_case("Delphi"))
    {
        return Err(invalid());
    }
    if status::check_unit(&unit.train, unit.brand).is_err()
        || unit.train.supplier() != Supplier::Delphi
        || !lists_train(info, &unit.train)
    {
        return Err(CommandError::new("firmware_conflict"));
    }
    let mut folders = std::collections::BTreeMap::new();
    for section in info
        .sections()
        .iter()
        .filter(|s| s.name.to_ascii_lowercase().starts_with("common_release_"))
    {
        let folder = section
            .get("path")
            .and_then(|s| s.strip_prefix("./"))
            .ok_or_else(invalid)?;
        // ALPS_BT_CU is shared by several variants and carries no firmware MU.
        if section.get("Name") != Some(folder) || section.get("Variant2").is_some() {
            continue;
        }
        let id = section.get("Variant").ok_or_else(invalid)?;
        if !folder
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
            || folders.insert(id.to_owned(), folder.to_owned()).is_some()
        {
            return Err(invalid());
        }
    }
    let variants = info.variants();
    if folders.len() != variants.len() || !variants.iter().all(|v| folders.contains_key(v)) {
        return Err(invalid());
    }
    if !variant.is_empty() {
        folders.retain(|id, _| id == variant);
        if folders.is_empty() {
            return Err(CommandError::new("mst2_index_variant"));
        }
    }
    Ok(ManifestIndex { sha256, folders })
}

fn inspect(
    content: &Content,
    unit: &Unit,
    bytes: &[u8],
    variant: &str,
    parent: Option<&str>,
) -> CommandResult<ManifestReport> {
    if bytes.len() > 2 * 1024 * 1024 || bytes.contains(&0) {
        return Err(invalid());
    }
    let info = Metainfo::parse(&String::from_utf8_lossy(bytes));
    if !info.odd_lines().is_empty() {
        return Err(invalid());
    }
    if !info.valid_metafile_checksum(bytes) {
        return Err(CommandError::new("firmware_manifest_hash"));
    }
    let variant = variant.trim();
    if !variant.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CommandError::new("mst2_variant"));
    }
    if info.release().is_none() && info.mu_version().is_none() && parent.is_none() {
        return index(content, unit, bytes, &info, variant).map(ManifestReport::Index);
    }
    let target = Train::parse(info.release().ok_or_else(invalid)?).map_err(|_| invalid())?;
    if *target.prefix() != Prefix::Mst2 || status::check_unit(&target, None).is_err() {
        return Err(invalid());
    }
    validate_header(&info, &target)?;
    let mu = MuVersion::parse(info.mu_version().ok_or_else(invalid)?).map_err(|_| invalid())?;
    let release = target.to_string();
    let sha256 = digest(bytes);
    let graph = engine::firmware(content);
    let from = graph.get(&unit.train);
    let to = graph.get(&target);
    let reference = engine::listed_build(content, &release).and_then(|b| b.firmware.as_ref());
    let variants = info.variants();
    let observed = reference.and_then(|f| {
        if f.variant_manifests.is_empty() {
            return f
                .metainfo_sha256
                .as_ref()
                .map(|h| h.eq_ignore_ascii_case(&sha256));
        }
        Some(
            matches!(variants.as_slice(), [id] if f.variant_manifests.get(id)
            .is_some_and(|h| h.eq_ignore_ascii_case(&sha256))),
        )
    });
    if let Some(root) = parent
        && !reference.is_some_and(|f| {
            !f.variant_manifests.is_empty()
                && f.metainfo_sha256
                    .as_deref()
                    .is_some_and(|h| h.eq_ignore_ascii_case(root))
                && observed == Some(true)
        })
    {
        return Err(CommandError::new("mst2_index_mismatch"));
    }
    let pair = status::check_pair(&unit.train, &target);
    let conflict = if status::check_unit(&unit.train, unit.brand).is_err()
        || !unit.train.base().eq_ignore_ascii_case(&target.base())
        || unit.train.supplier() != target.supplier()
    {
        Some(ManifestConflict::Branch)
    } else if !lists_train(&info, &unit.train) {
        Some(ManifestConflict::Restrictions)
    } else if !variant.is_empty() && !variants.is_empty() && !variants.iter().any(|v| v == variant)
    {
        Some(ManifestConflict::VariantMismatch)
    } else if from.is_some_and(|f| f.conflict || f.mu.zip(unit.mu).is_some_and(|(a, b)| a != b)) {
        Some(ManifestConflict::InstalledMu)
    } else if to.is_some_and(|f| f.conflict || f.mu.is_some_and(|m| m != mu)) {
        Some(ManifestConflict::TargetMu)
    } else if pair == Err(status::Refusal::Series) {
        Some(ManifestConflict::Series)
    } else if pair == Err(status::Refusal::Older) {
        Some(ManifestConflict::Older)
    } else if observed == Some(false) {
        Some(ManifestConflict::Changed)
    } else {
        None
    };
    let code = target.build().ok_or_else(invalid)?.to_string();
    let edge = engine::listed_build(content, &unit.train.to_string())
        .and_then(|b| b.firmware.as_ref())
        .and_then(|f| {
            f.transitions
                .iter()
                .find(|t| t.to.eq_ignore_ascii_case(&code))
        })
        .map(|e| e.status);
    let transition = edge.filter(|status| {
        conflict.is_none()
            && (*status != TransitionStatus::Documented
                || graph.step(&unit.train, unit.mu, &target) == Ok(mu))
    });
    Ok(ManifestReport::Firmware(ManifestView {
        release,
        mu: mu.to_string(),
        vendor: info.vendor().map(str::to_owned),
        regions: info.regions(),
        variants,
        supported_trains: info.supported_trains(),
        sha256,
        observed,
        transition,
        conflict,
        listed: to.is_some(),
    }))
}

#[tauri::command]
#[specta::specta]
pub fn inspect_mst2<R: Runtime>(
    app: AppHandle<R>,
    car_id: String,
    bytes: Vec<u8>,
    variant: String,
    parent: Option<String>,
) -> CommandResult<ManifestReport> {
    let catalog =
        crate::catalog::state(&app).ok_or_else(|| CommandError::new("catalog_invalid"))?;
    let unit = unit_of(&crate::garage::garage_get(app, car_id)?)?;
    inspect(&catalog.content, &unit, &bytes, &variant, parent.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compare(
        content: &Content,
        unit: &Unit,
        bytes: &[u8],
        variant: &str,
    ) -> CommandResult<ManifestView> {
        match inspect(content, unit, bytes, variant, None)? {
            ManifestReport::Firmware(view) => Ok(view),
            ManifestReport::Index(_) => Err(invalid()),
        }
    }

    fn content() -> Content {
        vagflash_catalog::compile::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
        )
        .content
    }

    fn unit(train: &str, mu: &str) -> Unit {
        Unit {
            train: Train::parse(train).unwrap(),
            mu: Some(MuVersion::parse(mu).unwrap()),
            hardware: None,
            hardware_version: None,
            navigation: None,
            brand: None,
        }
    }

    #[test]
    fn manifest_conditions_cannot_create_a_route() {
        let content = content();
        let car = unit("MST2_US_VW_P0216D", "0597");
        let meta = "[common]\nRelease=MST2_US_VW_P0504D\nMUVersion=0613\nVendor=Delphi\nVariant=17250\nRegion=North America\nSupportedTrains=MST2_US_VW_*\n";
        let checked = compare(&content, &car, meta.as_bytes(), "17250").unwrap();
        assert_eq!(checked.transition, Some(TransitionStatus::Service));
        assert!(checked.conflict.is_none());
        for (key, value) in [
            ("0613", "0631"),
            ("North America", "Europe"),
            ("VW_*", "SK_*"),
        ] {
            let check = compare(&content, &car, meta.replace(key, value).as_bytes(), "").unwrap();
            assert!(check.conflict.is_some());
            assert_eq!(check.transition, None);
        }
        assert!(
            compare(&content, &car, meta.as_bytes(), "17214")
                .unwrap()
                .conflict
                .is_some()
        );
        assert!(compare(&content, &car, meta.as_bytes(), "H50").is_err());
        assert!(
            compare(
                &content,
                &car,
                meta.replace("Delphi", "TechniSat").as_bytes(),
                ""
            )
            .is_err()
        );
    }

    #[test]
    fn no_header_fallback_to_a_component_or_ambiguous_values() {
        let c = content();
        let car = unit("MST2_EU_VW_ZR_P0478T", "0478");
        let header = "[common]\nRelease=MST2_EU_VW_ZR_P0480T\nMUVersion=0480\nVendor=TechniSat\n";
        for extra in [
            "[common]",
            "Release=MST2_EU_VW_ZR_P0478T",
            "MUVersion=0478",
            "Variant=1\nvariant0=2",
            "SupportedTrains=",
            "BlockedTrains=*",
            "MetafileChecksum=bad",
            "[cpu]\nVariant=17214",
            "SkipFileCopyChecksum=true",
        ] {
            assert!(
                compare(&c, &car, format!("{header}{extra}").as_bytes(), "").is_err(),
                "{extra}"
            );
        }
        let view = compare(&c, &car, header.as_bytes(), "").unwrap();
        assert!(view.supported_trains.is_empty());
        assert_eq!(view.transition, Some(TransitionStatus::Documented));
        let old = unit("MST2_EU_VW_ZR_P0369T", "0369");
        assert!(matches!(
            compare(&c, &old, header.as_bytes(), "").unwrap().conflict,
            Some(ManifestConflict::Series)
        ));
        let same = unit("MST2_EU_VW_ZR_P0480T", "0480");
        assert!(matches!(
            compare(&c, &same, header.as_bytes(), "").unwrap().conflict,
            Some(ManifestConflict::Older)
        ));
        let other = unit("MST2_EU_VW_PQ_P0478T", "0478");
        assert!(
            compare(&c, &other, header.as_bytes(), "")
                .unwrap()
                .conflict
                .is_some()
        );
    }

    #[test]
    fn a_different_manifest_of_the_same_release_is_flagged() {
        let c = content();
        let car = unit("MST2_EU_VW_PQ_P0253T", "0253");
        let file = b"[common]\nRelease=MST2_EU_VW_PQ_P0255T\nMUVersion=0255\nVendor=TechniSat\nVariant=17214\nVariant2=17215\nRegion=Europe\nRegion2=RoW\n";
        let view = compare(&c, &car, file, "17214").unwrap();
        assert_eq!(view.observed, Some(false));
        assert!(matches!(view.conflict, Some(ManifestConflict::Changed)));
        assert_eq!(view.variants, ["17214", "17215"]);
        assert_eq!(view.regions, ["Europe", "RoW"]);
        assert!(view.transition.is_none());
    }

    #[test]
    fn a_delphi_index_is_not_a_release_and_children_are_bound_to_their_variant() {
        let mut c = content();
        let car = unit("MST2_EU_VW_E0220D", "0624");
        let root = b"[common]\nVendor=Delphi\nVariant=17245\nRegion=Europe\n[common_Release_1]\nName=STD2Nav_EU_VW\npath=./STD2Nav_EU_VW\nVariant=17245\n[common_Release_2]\nName=step1_miniRESTART\npath=./ALPS_BT_CU\nVariant=17245\n";
        let child = b"[common]\nRelease=MST2_EU_VW_P0231D\nMUVersion=0633\nVendor=Delphi\nVariant=17245\nRegion=Europe\n";
        assert!(inspect(&c, &car, root, "", None).is_err());
        let reference = c
            .builds
            .iter_mut()
            .find(|b| b.train == "MST2_EU_VW" && b.code() == "P0231D")
            .unwrap()
            .firmware
            .as_mut()
            .unwrap();
        reference.metainfo_sha256 = Some(digest(root));
        reference.variants = vec!["17245".into()];
        reference.variant_manifests = [("17245".to_owned(), digest(child))].into();
        let ManifestReport::Index(idx) = inspect(&c, &car, root, "17245", None).unwrap() else {
            panic!()
        };
        assert_eq!(idx.folders.len(), 1);
        assert_eq!(idx.folders["17245"], "STD2Nav_EU_VW");
        assert!(inspect(&c, &unit("MST2_US_VW_P0216D", "0597"), root, "", None).is_err());
        assert!(inspect(&c, &unit("MST2_EU_AU_P0630D", "0758"), root, "", None).is_err());
        assert!(inspect(&c, &car, root, "17249", None).is_err());
        assert!(inspect(&c, &car, child, "17245", Some("unknown")).is_err());
        let ManifestReport::Firmware(v) =
            inspect(&c, &car, child, "17245", Some(&idx.sha256)).unwrap()
        else {
            panic!()
        };
        assert_eq!(v.transition, Some(TransitionStatus::Reported));
        assert_eq!(v.observed, Some(true));
        let mismatch = compare(&c, &car, child, "17248").unwrap();
        assert!(matches!(
            mismatch.conflict,
            Some(ManifestConflict::VariantMismatch)
        ));
        assert!(mismatch.transition.is_none());
        assert!(
            inspect(
                &c,
                &car,
                &[&child[..], b"\n"].concat(),
                "17245",
                Some(&idx.sha256)
            )
            .is_err()
        );
    }

    #[test]
    #[ignore = "requires local original package manifests"]
    fn observed_headers() {
        let c = content();
        let dir = std::path::PathBuf::from(std::env::var_os("MST2_HEADERS").unwrap());
        let car = unit("MST2_EU_VW_E0220D", "0624");
        let root = std::fs::read(dir.join("m0.txt")).unwrap();
        let ManifestReport::Index(idx) = inspect(&c, &car, &root, "", None).unwrap() else {
            panic!()
        };
        assert_eq!(idx.folders.len(), 3);
        assert!(inspect(&c, &car, &root, "17250", None).is_err());
        for (file, id, name) in [
            ("m3.txt", "17245", "STD2Nav_EU_VW"),
            ("m2.txt", "17248", "STD2_EU_VW"),
            ("m4.txt", "17249", "STD2Plus_EU_VW"),
        ] {
            assert_eq!(idx.folders[id], name);
            let child = std::fs::read(dir.join(file)).unwrap();
            let ManifestReport::Firmware(result) =
                inspect(&c, &car, &child, id, Some(&idx.sha256)).unwrap()
            else {
                panic!()
            };
            assert_eq!(result.release, "MST2_EU_VW_P0231D");
            assert_eq!(result.mu, "MU0633");
            assert_eq!(result.observed, Some(true));
            assert_eq!(result.transition, Some(TransitionStatus::Reported));
            assert!(result.supported_trains.is_empty());
            assert!(inspect(&c, &car, &child, id, Some("bad")).is_err());
            assert!(
                compare(&c, &car, &child, "17250")
                    .unwrap()
                    .conflict
                    .is_some()
            );
        }
        let bluetooth = std::fs::read(dir.join("m1.txt")).unwrap();
        assert!(
            Metainfo::parse(&String::from_utf8_lossy(&bluetooth))
                .valid_metafile_checksum(&bluetooth)
        );
        assert!(inspect(&c, &car, &bluetooth, "", Some(&idx.sha256)).is_err());
        for (file, from, mu, expected) in [
            ("pq.txt", "MST2_EU_VW_PQ_P0253T", "0253", None),
            (
                "sk.txt",
                "MST2_EU_SK_ZR_P0478T",
                "0478",
                Some(TransitionStatus::Documented),
            ),
        ] {
            let bytes = std::fs::read(dir.join(file)).unwrap();
            let car = unit(from, mu);
            let view = compare(&c, &car, &bytes, "").unwrap();
            let info = engine::listed_build(&c, &view.release)
                .unwrap()
                .firmware
                .as_ref()
                .unwrap();
            assert_eq!(view.observed, Some(true));
            assert_eq!(view.variants, info.variants);
            assert_eq!(view.transition, expected);
            assert!(view.conflict.is_none(), "{view:?}");
            assert!(view.supported_trains.is_empty());
            assert!(
                compare(&c, &car, &bytes, "99999")
                    .unwrap()
                    .conflict
                    .is_some()
            );
        }
    }
}
