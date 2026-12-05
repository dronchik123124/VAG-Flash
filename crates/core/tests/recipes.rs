//! Golden tests for the compatibility engine. Each case in `recipes/cases`
//! gives a unit, goals and options, and uses `recipes/catalog.yaml` unless it
//! brings its own catalog. The result is compared with `recipes/snapshots`.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use vagflash_core::compat::{Catalog, Options, PackageKind, Unit, plan};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    #[serde(default)]
    catalog: Option<Catalog>,
    unit: Unit,
    goals: Vec<PackageKind>,
    #[serde(default)]
    options: Options,
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> T {
    // Through JSON values, like the catalog compiler, so enums read as
    // `{ min_build: P0100 }` rather than YAML tags.
    let text = fs::read_to_string(path).unwrap();
    let value: serde_json::Value = serde_yaml_ng::from_str(&text).unwrap();
    serde_json::from_value(value).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn recipes() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recipes");
    let shared: Catalog = read(&dir.join("catalog.yaml"));
    let mut cases: Vec<PathBuf> = fs::read_dir(dir.join("cases"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "yaml"))
        .collect();
    cases.sort();
    assert!(!cases.is_empty());
    for path in cases {
        let case: Case = read(&path);
        let catalog = case.catalog.as_ref().unwrap_or(&shared);
        let result = plan(&case.unit, &case.goals, catalog, case.options);
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        insta::with_settings!({
            snapshot_path => dir.join("snapshots"),
            prepend_module_to_snapshot => false,
            omit_expression => true,
            info => &format!("{}", path.file_name().unwrap().to_string_lossy()),
        }, {
            insta::assert_yaml_snapshot!(name, result);
        });
    }
}
