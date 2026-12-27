//! Saved cars in `garage.json` in the app data dir.
//!
//! Kept in the app crate: nothing else reads the garage, and the file location
//! comes from Tauri. The storage itself only needs a path, so it is tested
//! without a running app.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager, Runtime};
use vagflash_catalog::types::Brand;
use vagflash_core::{HardwarePartNumber, MuVersion, Train};

use crate::error::{CommandError, CommandResult};

pub const FILE_NAME: &str = "garage.json";
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Car {
    /// UUID v4.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub brand: Option<Brand>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub year: Option<u16>,
    /// Canonical train as printed by vagflash-core.
    pub train: String,
    #[serde(default)]
    pub mu_version: Option<String>,
    #[serde(default)]
    pub hardware_part_number: Option<String>,
    pub hardware_version: Option<String>,
    pub navigation: Option<bool>,
    pub nav_button: Option<bool>,
    #[serde(default)]
    pub component_versions: BTreeMap<String, String>,
    #[serde(default)]
    pub notes: String,
    /// RFC 3339, UTC.
    pub created: String,
    /// RFC 3339, UTC.
    pub updated: String,
}

/// What the UI sends to create or edit a car. Values are validated and normalised.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct CarInput {
    pub name: String,
    pub brand: Option<Brand>,
    pub model: Option<String>,
    pub year: Option<u16>,
    pub train: String,
    pub mu_version: Option<String>,
    pub hardware_part_number: Option<String>,
    pub hardware_version: Option<String>,
    pub navigation: Option<bool>,
    pub nav_button: Option<bool>,
    #[serde(default)]
    pub component_versions: BTreeMap<String, String>,
    pub notes: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GarageFile {
    pub schema_version: u32,
    pub cars: Vec<Car>,
}

pub const MIN_YEAR: u16 = 1990;
pub const MAX_YEAR: u16 = 2100;

fn optional(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

struct Valid {
    name: String,
    brand: Option<Brand>,
    model: Option<String>,
    year: Option<u16>,
    train: String,
    mu_version: Option<String>,
    hardware_part_number: Option<String>,
    hardware_version: Option<String>,
    navigation: Option<bool>,
    nav_button: Option<bool>,
    component_versions: BTreeMap<String, String>,
    notes: String,
}

fn validate(input: CarInput) -> CommandResult<Valid> {
    let name = input.name.trim().to_owned();
    if name.is_empty() {
        return Err(CommandError::new("garage_name_required"));
    }
    let train = Train::parse(&input.train)
        .map_err(|e| CommandError::new("garage_invalid_train").with("reason", e.code()))?
        .to_string();
    if let Some(year) = input.year
        && !(MIN_YEAR..=MAX_YEAR).contains(&year)
    {
        return Err(CommandError::new("garage_invalid_year")
            .with("min", MIN_YEAR)
            .with("max", MAX_YEAR));
    }
    let mu_version = optional(input.mu_version)
        .map(|v| {
            MuVersion::parse(&v)
                .map(|mu| mu.to_string())
                .map_err(|_| CommandError::new("garage_invalid_mu_version"))
        })
        .transpose()?;
    let hardware_part_number = optional(input.hardware_part_number)
        .map(|v| {
            HardwarePartNumber::parse(&v)
                .map(|pn| pn.to_string())
                .map_err(|_| CommandError::new("garage_invalid_hardware_part_number"))
        })
        .transpose()?;
    Ok(Valid {
        name,
        brand: input.brand,
        model: optional(input.model),
        year: input.year,
        train,
        mu_version,
        hardware_part_number,
        hardware_version: optional(input.hardware_version),
        navigation: input.navigation,
        nav_button: input.nav_button,
        component_versions: input
            .component_versions
            .into_iter()
            .filter(|(key, _)| {
                matches!(
                    key.as_str(),
                    "maps" | "logos" | "station_database" | "toolbox" | "poi" | "gracenote"
                )
            })
            .filter_map(|(key, value)| optional(Some(value)).map(|value| (key, value)))
            .collect(),
        notes: input.notes.trim().to_owned(),
    })
}

/// Whether [`Garage::create`] or [`Garage::update`] would take these values.
pub fn check(input: &CarInput) -> CommandResult<()> {
    validate(input.clone()).map(|_| ())
}

fn now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

/// Brings any older file up to the current layout. Files from a newer app are
/// refused so they are never overwritten with less data.
pub fn migrate(mut value: Value) -> CommandResult<GarageFile> {
    let version = value
        .get("schema_version")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if version > u64::from(SCHEMA_VERSION) {
        return Err(CommandError::new("garage_newer_version").with("version", version));
    }
    // Version 0 is the unversioned layout from before release: the same cars, no field.
    if version == 0
        && let Some(map) = value.as_object_mut()
    {
        map.insert("schema_version".into(), Value::from(SCHEMA_VERSION));
    }
    serde_json::from_value(value)
        .map_err(|e| CommandError::new("garage_read_failed").with("reason", e))
}

pub struct Garage {
    path: PathBuf,
    // Commands run concurrently; read-modify-write must not interleave.
    lock: Mutex<()>,
}

impl Garage {
    pub fn new(dir: &Path) -> Self {
        Self {
            path: dir.join(FILE_NAME),
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> CommandResult<GarageFile> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(GarageFile {
                    schema_version: SCHEMA_VERSION,
                    cars: Vec::new(),
                });
            }
            Err(e) => return Err(CommandError::new("garage_read_failed").with("reason", e)),
        };
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| CommandError::new("garage_read_failed").with("reason", e))?;
        migrate(value)
    }

    /// Puts a damaged file aside, never deletes it, and starts an empty
    /// garage. Refused while the file can still be read.
    pub fn start_over(&self) -> CommandResult<String> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        match self.read() {
            Ok(_) => return Err(CommandError::new("garage_not_damaged")),
            // A newer app wrote it, so nothing is damaged.
            Err(e) if e.code != "garage_read_failed" => return Err(e),
            Err(_) => {}
        }
        let stamp = now().replace([':', '.'], "-");
        let aside = self
            .path
            .with_file_name(format!("garage-damaged-{stamp}.json"));
        std::fs::rename(&self.path, &aside)
            .map_err(|e| CommandError::new("garage_save_failed").with("reason", e))?;
        Ok(aside.to_string_lossy().into_owned())
    }

    fn write(&self, file: &GarageFile) -> CommandResult<()> {
        let mut bytes = serde_json::to_vec_pretty(file)
            .map_err(|e| CommandError::new("garage_save_failed").with("reason", e))?;
        bytes.push(b'\n');
        write_atomic(&self.path, &bytes)
            .map_err(|e| CommandError::new("garage_save_failed").with("reason", e))
    }

    fn with_file<T>(
        &self,
        f: impl FnOnce(&mut GarageFile) -> CommandResult<(T, bool)>,
    ) -> CommandResult<T> {
        let _guard = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut file = self.read()?;
        let (result, changed) = f(&mut file)?;
        if changed {
            file.schema_version = SCHEMA_VERSION;
            self.write(&file)?;
        }
        Ok(result)
    }

    pub fn list(&self) -> CommandResult<Vec<Car>> {
        self.with_file(|file| Ok((file.cars.clone(), false)))
    }

    pub fn get(&self, id: &str) -> CommandResult<Car> {
        self.with_file(|file| {
            let car = file
                .cars
                .iter()
                .find(|c| c.id == id)
                .cloned()
                .ok_or_else(|| CommandError::new("garage_not_found"))?;
            Ok((car, false))
        })
    }

    pub fn create(&self, input: CarInput) -> CommandResult<Car> {
        let valid = validate(input)?;
        self.with_file(|file| {
            let stamp = now();
            let car = Car {
                id: uuid::Uuid::new_v4().to_string(),
                name: valid.name,
                brand: valid.brand,
                model: valid.model,
                year: valid.year,
                train: valid.train,
                mu_version: valid.mu_version,
                hardware_part_number: valid.hardware_part_number,
                hardware_version: valid.hardware_version,
                navigation: valid.navigation,
                nav_button: valid.nav_button,
                component_versions: valid.component_versions,
                notes: valid.notes,
                created: stamp.clone(),
                updated: stamp,
            };
            file.cars.push(car.clone());
            Ok((car, true))
        })
    }

    pub fn update(&self, id: &str, input: CarInput) -> CommandResult<Car> {
        let valid = validate(input)?;
        self.with_file(|file| {
            let car = file
                .cars
                .iter_mut()
                .find(|c| c.id == id)
                .ok_or_else(|| CommandError::new("garage_not_found"))?;
            car.name = valid.name;
            car.brand = valid.brand;
            car.model = valid.model;
            car.year = valid.year;
            car.train = valid.train;
            car.mu_version = valid.mu_version;
            car.hardware_part_number = valid.hardware_part_number;
            car.hardware_version = valid.hardware_version;
            car.navigation = valid.navigation;
            car.nav_button = valid.nav_button;
            car.component_versions = valid.component_versions;
            car.notes = valid.notes;
            car.updated = now();
            Ok((car.clone(), true))
        })
    }

    pub(crate) fn record_installation(
        &self,
        expected: &Car,
        train: String,
        mu: String,
    ) -> CommandResult<Car> {
        self.with_file(|file| {
            let car = file
                .cars
                .iter_mut()
                .find(|c| c.id == expected.id)
                .ok_or_else(|| CommandError::new("garage_not_found"))?;
            if car != expected {
                return Err(CommandError::new("firmware_job_changed"));
            }
            car.train = train;
            car.mu_version = Some(mu);
            car.updated = now();
            Ok((car.clone(), true))
        })
    }

    pub fn delete(&self, id: &str) -> CommandResult<()> {
        self.with_file(|file| {
            let before = file.cars.len();
            file.cars.retain(|c| c.id != id);
            if file.cars.len() == before {
                return Err(CommandError::new("garage_not_found"));
            }
            Ok(((), true))
        })
    }
}

/// Writes a temporary file next to the target and renames it over, so a crash
/// leaves either the old or the new garage, never half of one.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map_or_else(|| FILE_NAME.into(), |n| n.to_string_lossy());
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn garage<R: Runtime>(app: &AppHandle<R>) -> CommandResult<tauri::State<'_, Garage>> {
    app.try_state::<Garage>()
        .ok_or_else(|| CommandError::new("garage_read_failed"))
}

pub fn init<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let dir = app.path().app_data_dir()?;
    app.manage(Garage::new(&dir));
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn garage_list<R: Runtime>(app: AppHandle<R>) -> CommandResult<Vec<Car>> {
    garage(&app)?.list()
}

/// For a damaged garage file: returns where the old one was put.
#[tauri::command]
#[specta::specta]
pub fn garage_start_over<R: Runtime>(app: AppHandle<R>) -> CommandResult<String> {
    garage(&app)?.start_over()
}

#[tauri::command]
#[specta::specta]
pub fn garage_get<R: Runtime>(app: AppHandle<R>, id: String) -> CommandResult<Car> {
    garage(&app)?.get(&id)
}

#[tauri::command]
#[specta::specta]
pub fn garage_create<R: Runtime>(app: AppHandle<R>, car: CarInput) -> CommandResult<Car> {
    garage(&app)?.create(car)
}

#[tauri::command]
#[specta::specta]
pub fn garage_update<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    car: CarInput,
) -> CommandResult<Car> {
    garage(&app)?.update(&id, car)
}

#[tauri::command]
#[specta::specta]
pub fn garage_delete<R: Runtime>(app: AppHandle<R>, id: String) -> CommandResult<()> {
    garage(&app)?.delete(&id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str, train: &str) -> CarInput {
        CarInput {
            name: name.into(),
            train: train.into(),
            ..CarInput::default()
        }
    }

    #[test]
    fn crud() {
        let dir = tempfile::tempdir().unwrap();
        let garage = Garage::new(dir.path());
        assert!(garage.list().unwrap().is_empty());

        let car = garage
            .create(CarInput {
                name: "  Golf ".into(),
                brand: Some(Brand::Volkswagen),
                model: Some(" ".into()),
                year: Some(2017),
                train: "mhi2_er_vwg11_p3301".into(),
                mu_version: Some("1329".into()),
                hardware_part_number: Some("3Q0 035 846 A".into()),
                hardware_version: None,
                navigation: None,
                nav_button: None,
                component_versions: BTreeMap::new(),
                notes: String::new(),
            })
            .unwrap();
        assert_eq!(car.name, "Golf");
        assert_eq!(car.model, None);
        assert_eq!(car.train, "MHI2_ER_VWG11_P3301");
        assert_eq!(car.mu_version.as_deref(), Some("MU1329"));
        assert_eq!(car.hardware_part_number.as_deref(), Some("3Q0035846A"));
        assert!(uuid::Uuid::parse_str(&car.id).unwrap().get_version_num() == 4);
        assert_eq!(car.created, car.updated);

        assert_eq!(garage.get(&car.id).unwrap(), car);
        let other = garage
            .create(input("Octavia", "MST2_EU_SK_ZR_P0478T"))
            .unwrap();
        assert_ne!(other.id, car.id);
        assert_eq!(garage.list().unwrap().len(), 2);

        let edited = garage
            .update(&car.id, input("Golf 7", "MHI2_ER_VWG11_P3301"))
            .unwrap();
        assert_eq!(edited.name, "Golf 7");
        assert_eq!(edited.created, car.created);
        assert_eq!(edited.brand, None);

        // A fresh instance reads what the first one wrote.
        let reopened = Garage::new(dir.path());
        assert_eq!(reopened.get(&car.id).unwrap().name, "Golf 7");

        garage.delete(&car.id).unwrap();
        assert_eq!(garage.list().unwrap(), vec![other]);
        assert_eq!(garage.delete(&car.id).unwrap_err().code, "garage_not_found");
        assert_eq!(garage.get("nope").unwrap_err().code, "garage_not_found");
        assert_eq!(
            garage
                .update("nope", input("x", "MHI2_ER_VWG11_P3301"))
                .unwrap_err()
                .code,
            "garage_not_found"
        );
    }

    #[test]
    fn touran_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        for mu in ["0624", "MU0624"] {
            let garage = Garage::new(dir.path());
            let car = garage
                .create(CarInput {
                    name: "Touran".into(),
                    train: "MST2_EU_VW_E0220D".into(),
                    mu_version: Some(mu.into()),
                    hardware_part_number: Some("3Q0035846".into()),
                    navigation: Some(true),
                    nav_button: Some(true),
                    component_versions: BTreeMap::from([("maps".into(), " 123 ".into())]),
                    ..Default::default()
                })
                .unwrap();
            let saved = Garage::new(dir.path()).get(&car.id).unwrap();
            assert_eq!(saved, car);
            assert_eq!(saved.component_versions["maps"], "123");
            assert_eq!(saved.hardware_part_number.as_deref(), Some("3Q0035846"));
            assert_eq!(saved.mu_version.as_deref(), Some("MU0624"));
            assert_eq!(saved.hardware_version, None);
        }
    }

    #[test]
    fn validation() {
        let dir = tempfile::tempdir().unwrap();
        let garage = Garage::new(dir.path());
        let code = |input| garage.create(input).unwrap_err().code;
        assert_eq!(
            code(input(" ", "MHI2_ER_VWG11_P3301")),
            "garage_name_required"
        );
        let err = garage.create(input("Car", "MHI2_ER")).unwrap_err();
        assert_eq!(err.code, "garage_invalid_train");
        assert_eq!(err.params["reason"], "missing_part");
        let mut bad_mu = input("Car", "MHI2_ER_VWG11_P3301");
        bad_mu.mu_version = Some("MU12".into());
        assert_eq!(code(bad_mu), "garage_invalid_mu_version");
        let mut bad_pn = input("Car", "MHI2_ER_VWG11_P3301");
        bad_pn.hardware_part_number = Some("3Q0919360A".into());
        assert_eq!(code(bad_pn), "garage_invalid_hardware_part_number");
        let mut bad_year = input("Car", "MHI2_ER_VWG11_P3301");
        bad_year.year = Some(1900);
        assert_eq!(code(bad_year), "garage_invalid_year");
        assert!(!dir.path().join(FILE_NAME).exists(), "nothing written");
    }

    #[test]
    fn writes_are_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let garage = Garage::new(dir.path());
        garage.create(input("Golf", "MHI2_ER_VWG11_P3301")).unwrap();
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, [FILE_NAME], "no temporary file left behind");

        // A rename onto a directory fails; the old file must survive untouched.
        let before = std::fs::read(dir.path().join(FILE_NAME)).unwrap();
        let blocked = dir.path().join("blocked");
        std::fs::create_dir_all(blocked.join(FILE_NAME).join("inner")).unwrap();
        assert!(write_atomic(&blocked.join(FILE_NAME), b"new").is_err());
        let leftovers = std::fs::read_dir(&blocked).unwrap().count();
        assert_eq!(leftovers, 1, "temporary file removed after a failed write");
        assert_eq!(std::fs::read(dir.path().join(FILE_NAME)).unwrap(), before);

        let text = String::from_utf8(before).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["schema_version"], SCHEMA_VERSION);
    }

    #[test]
    fn older_schema_is_migrated() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            r#"{"cars":[{"id":"6f1c1a2e-6a51-4a3e-9d6e-2f0c7b7a8f11","name":"Golf","train":"MHI2_ER_VWG11_P3301","created":"2026-11-30T10:00:00Z","updated":"2026-11-30T10:00:00Z"}]}"#,
        )
        .unwrap();
        let garage = Garage::new(dir.path());
        let cars = garage.list().unwrap();
        assert_eq!(cars.len(), 1);
        assert_eq!(cars[0].notes, "");
        assert_eq!(
            (
                cars[0].navigation,
                cars[0].nav_button,
                cars[0].hardware_version.as_ref()
            ),
            (None, None, None)
        );

        let migrated = migrate(serde_json::json!({"schema_version": 0, "cars": []})).unwrap();
        assert_eq!(migrated.schema_version, SCHEMA_VERSION);

        garage.delete(&cars[0].id).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(text.contains("\"schema_version\": 1"));
    }

    #[test]
    fn newer_schema_is_refused_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let original = r#"{"schema_version": 99, "cars": [], "future": true}"#;
        std::fs::write(dir.path().join(FILE_NAME), original).unwrap();
        let garage = Garage::new(dir.path());
        assert_eq!(garage.list().unwrap_err().code, "garage_newer_version");
        assert!(garage.create(input("Golf", "MHI2_ER_VWG11_P3301")).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap(),
            original
        );
    }

    #[test]
    fn corrupt_file_is_an_error_not_a_reset() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), "{ not json").unwrap();
        let garage = Garage::new(dir.path());
        assert_eq!(garage.list().unwrap_err().code, "garage_read_failed");
        assert!(garage.create(input("Golf", "MHI2_ER_VWG11_P3301")).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap(),
            "{ not json"
        );
    }

    #[test]
    fn a_damaged_file_is_put_aside_only_when_it_is_damaged() {
        let dir = tempfile::tempdir().unwrap();
        let garage = Garage::new(dir.path());
        garage.create(input("Golf", "MHI2_ER_VWG11_P3301")).unwrap();
        assert_eq!(garage.start_over().unwrap_err().code, "garage_not_damaged");
        std::fs::write(dir.path().join(FILE_NAME), "{ not json").unwrap();
        let aside = garage.start_over().unwrap();
        assert_eq!(std::fs::read_to_string(aside).unwrap(), "{ not json");
        assert!(garage.list().unwrap().is_empty());
    }
}
