use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime};
use tauri_specta::Event;
use vagflash_catalog::store::{self, Store};
use vagflash_catalog::types::{Brand, Family, Procedure};
use vagflash_catalog::{BundleError, Catalog, update};

use crate::settings;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded_catalog.rs"));
}

pub const BASE_URL_SETTING: &str = "catalog_base_url";
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// After a failed check, which is mostly a laptop that is not online yet.
const RETRY_INTERVAL: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum CatalogOrigin {
    /// Shipped with the app and signed.
    Embedded,
    /// Compiled from catalog/data for a debug build; not signed.
    Development,
    /// A verified update from the catalog host.
    Downloaded,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct CatalogInfo {
    pub version: String,
    pub origin: CatalogOrigin,
    /// How the last check for a newer catalog in this run ended.
    pub check: CatalogCheck,
    /// When it ended, RFC 3339; `None` before the first one.
    pub checked_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum CatalogCheck {
    /// No check has ended yet.
    Pending,
    /// This is the newest catalog there is.
    Current,
    /// No connection, or the answer could not be trusted.
    Failed,
    /// The published catalog needs a newer version of the app.
    AppTooOld,
    /// This build cannot check, because it has no catalog key.
    Off,
}

/// Sent after a newer catalog was verified and stored.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
pub struct CatalogUpdated {
    pub version: String,
}

pub struct CatalogState {
    active: RwLock<(Arc<Catalog>, CatalogOrigin)>,
    check: RwLock<(CatalogCheck, Option<String>)>,
}

impl CatalogState {
    #[cfg(test)]
    pub(crate) fn of(content: vagflash_catalog::Content) -> Self {
        let version = vagflash_catalog::CatalogVersion::parse("2026-12-26.1").unwrap();
        Self {
            active: RwLock::new((
                Arc::new(Catalog::new(version, content)),
                CatalogOrigin::Development,
            )),
            check: RwLock::new((CatalogCheck::Pending, None)),
        }
    }

    pub fn catalog(&self) -> Arc<Catalog> {
        match self.active.read() {
            Ok(guard) => guard.0.clone(),
            Err(poisoned) => poisoned.into_inner().0.clone(),
        }
    }

    fn info(&self) -> CatalogInfo {
        let guard = match self.active.read() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let (check, checked_at) = self.check.read().unwrap_or_else(|p| p.into_inner()).clone();
        CatalogInfo {
            version: guard.0.version.to_string(),
            origin: guard.1,
            check,
            checked_at,
        }
    }

    fn checked(&self, outcome: CatalogCheck) {
        *self.check.write().unwrap_or_else(|p| p.into_inner()) =
            (outcome, Some(crate::prepare::record::now()));
    }

    fn replace(&self, catalog: Catalog, origin: CatalogOrigin) {
        let mut guard = match self.active.write() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = (Arc::new(catalog), origin);
    }
}

fn embedded_catalog() -> Result<(Catalog, CatalogOrigin), store::LoadError> {
    let origin = if embedded::SIGNATURE.is_some() {
        CatalogOrigin::Embedded
    } else {
        CatalogOrigin::Development
    };
    // build.rs only embeds an unsigned catalog in debug builds.
    let catalog = store::verify_bundle(
        embedded::CATALOG,
        embedded::SIGNATURE,
        embedded::PUBLIC_KEY,
        cfg!(debug_assertions),
    )?;
    Ok((catalog, origin))
}

fn catalog_store<R: Runtime>(app: &AppHandle<R>) -> Option<Store> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|dir| Store::new(dir.join("catalog")))
}

fn load_cached<R: Runtime>(app: &AppHandle<R>) -> Option<Catalog> {
    let key = embedded::PUBLIC_KEY?;
    let store = catalog_store(app)?;
    match store.load(key) {
        Ok(catalog) => Some(catalog),
        Err(store::LoadError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => {
            tracing::warn!("ignoring the stored catalog: {err}");
            None
        }
    }
}

/// Picks the newer of the embedded and stored catalogs and starts the update loop.
pub fn init<R: Runtime>(app: &AppHandle<R>) -> Result<(), store::LoadError> {
    let (embedded, origin) = embedded_catalog()?;
    let (catalog, from_cache) = store::newest(embedded, load_cached(app));
    let origin = if from_cache {
        CatalogOrigin::Downloaded
    } else {
        origin
    };
    tracing::info!("catalog {} ({origin:?})", catalog.version);
    app.manage(CatalogState {
        active: RwLock::new((Arc::new(catalog), origin)),
        check: RwLock::new((CatalogCheck::Pending, None)),
    });

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let wait = match check_for_update(&app).await {
                CatalogCheck::Failed => RETRY_INTERVAL,
                _ => CHECK_INTERVAL,
            };
            tokio::time::sleep(wait).await;
        }
    });
    Ok(())
}

pub fn base_url<R: Runtime>(app: &AppHandle<R>) -> String {
    let url: String = settings::get(app, BASE_URL_SETTING);
    if url.trim().is_empty() {
        update::DEFAULT_BASE_URL.to_owned()
    } else {
        url
    }
}

async fn check_for_update<R: Runtime>(app: &AppHandle<R>) -> CatalogCheck {
    let outcome = run_check(app).await;
    if let Some(state) = app.try_state::<CatalogState>() {
        state.checked(outcome);
    }
    outcome
}

async fn run_check<R: Runtime>(app: &AppHandle<R>) -> CatalogCheck {
    let Some(key) = embedded::PUBLIC_KEY else {
        tracing::info!("no catalog public key in this build; updates are off");
        return CatalogCheck::Off;
    };
    let (Some(state), Some(store)) = (app.try_state::<CatalogState>(), catalog_store(app)) else {
        return CatalogCheck::Off;
    };
    let client = match update::client() {
        Ok(client) => client,
        Err(err) => {
            tracing::warn!("catalog update client: {err}");
            return CatalogCheck::Failed;
        }
    };
    let current = state.catalog().version.clone();
    match update::check(&client, &base_url(app), key, &current).await {
        Ok(Some(found)) => {
            if let Err(err) = store.save(&found.bytes, &found.signature) {
                tracing::warn!("cannot store catalog {}: {err}", found.catalog.version);
            }
            let version = found.catalog.version.to_string();
            state.replace(found.catalog, CatalogOrigin::Downloaded);
            tracing::info!("catalog updated to {version}");
            let _ = CatalogUpdated { version }.emit(app);
            CatalogCheck::Current
        }
        Ok(None) => {
            tracing::debug!("catalog {current} is current");
            CatalogCheck::Current
        }
        Err(update::UpdateError::Rejected(store::LoadError::Bundle(BundleError::Format(_)))) => {
            tracing::warn!("the published catalog needs a newer app");
            CatalogCheck::AppTooOld
        }
        // Offline or rejected: keep the catalog we have.
        Err(err) => {
            tracing::warn!("catalog update failed: {err}");
            CatalogCheck::Failed
        }
    }
}

/// Looks for a newer catalog now instead of at the next daily check.
#[tauri::command]
#[specta::specta]
pub async fn catalog_check<R: Runtime>(app: AppHandle<R>) -> Option<CatalogInfo> {
    check_for_update(&app).await;
    catalog_info(app)
}

pub(crate) fn state<R: Runtime>(app: &AppHandle<R>) -> Option<Arc<Catalog>> {
    app.try_state::<CatalogState>().map(|s| s.catalog())
}

#[tauri::command]
#[specta::specta]
pub fn catalog_info<R: Runtime>(app: AppHandle<R>) -> Option<CatalogInfo> {
    app.try_state::<CatalogState>().map(|s| s.info())
}

#[tauri::command]
#[specta::specta]
pub fn catalog_families<R: Runtime>(app: AppHandle<R>) -> Vec<Family> {
    state(&app)
        .map(|c| c.content.families.clone())
        .unwrap_or_default()
}

#[tauri::command]
#[specta::specta]
pub fn catalog_guides<R: Runtime>(app: AppHandle<R>) -> Vec<Procedure> {
    let expert = crate::settings::expert(&app);
    let Some(c) = state(&app) else {
        return Vec::new();
    };
    c.content
        .procedures
        .iter()
        .filter(|p| {
            expert
                || (!p.expert_only
                    && !c
                        .content
                        .packages
                        .iter()
                        .any(|pkg| pkg.expert_only && pkg.procedure.as_ref() == Some(&p.id)))
        })
        .cloned()
        .collect()
}

#[derive(Serialize, specta::Type)]
pub struct GuideQr {
    url: String,
    image: String,
}

const GUIDES_URL: &str = "https://dronchik123124.github.io/VAG-Flash/";

fn guide_qr(base: &str, procedure: &str, locale: crate::locale::Locale) -> Option<GuideQr> {
    use base64::Engine;
    let mut url = tauri::Url::parse(base.trim()).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || procedure
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return None;
    }
    url.path_segments_mut()
        .ok()?
        .pop_if_empty()
        .push(locale.as_str())
        .extend(procedure.split('/'))
        .push("");
    let qr = qrcode::QrCode::new(url.as_str()).ok()?;
    let svg = qr
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(192, 192)
        .build();
    let data = base64::engine::general_purpose::STANDARD.encode(svg);
    Some(GuideQr {
        url: url.into(),
        image: format!("data:image/svg+xml;base64,{data}"),
    })
}

#[tauri::command]
#[specta::specta]
pub fn catalog_guide_qr<R: Runtime>(
    app: AppHandle<R>,
    procedure: String,
    locale: crate::locale::Locale,
) -> Option<GuideQr> {
    let base = option_env!("VAGFLASH_GUIDES_URL")
        .filter(|url| !url.trim().is_empty())
        .unwrap_or(GUIDES_URL);
    if !catalog_guides(app).iter().any(|p| p.id == procedure) {
        return None;
    }
    guide_qr(base, &procedure, locale)
}

/// The brand's "find the train" procedure, or the generic one.
#[tauri::command]
#[specta::specta]
pub fn find_train_procedure<R: Runtime>(
    app: AppHandle<R>,
    brand: Option<Brand>,
) -> Option<Procedure> {
    state(&app).and_then(|c| find_train(&c, brand))
}

fn brand_id(brand: Brand) -> String {
    serde_json::to_value(brand)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub fn find_train(catalog: &Catalog, brand: Option<Brand>) -> Option<Procedure> {
    let by_id = |id: &str| {
        catalog
            .content
            .procedures
            .iter()
            .find(|p| p.id == id)
            .cloned()
    };
    brand
        .and_then(|b| by_id(&format!("find-train/{}", brand_id(b))))
        .or_else(|| by_id("find-train/generic"))
}

/// What the garage card says about a car's firmware.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FirmwareStatus {
    UpToDate,
    NewerKnown { build: String },
    Unconfirmed,
    Conflict,
    NoData,
}

pub fn firmware_status(
    catalog: &Catalog,
    train: &str,
    mu: Option<&str>,
    brand: Option<Brand>,
) -> FirmwareStatus {
    use vagflash_catalog::engine;
    use vagflash_core::{MuVersion, TrainStatus};
    let Ok(train) = vagflash_core::Train::parse(train) else {
        return FirmwareStatus::NoData;
    };
    let Ok(observed) = mu.map(MuVersion::parse).transpose() else {
        return FirmwareStatus::Conflict;
    };
    let graph = engine::firmware(&catalog.content);
    match engine::installed_status(
        &catalog.content,
        &graph,
        &train,
        observed,
        brand.map(engine::brand),
    ) {
        TrainStatus::UpToDate => FirmwareStatus::UpToDate,
        TrainStatus::Update(path) => FirmwareStatus::NewerKnown {
            build: path
                .iter()
                .map(|b| {
                    let key = format!("{}_{b}", train.base()).to_ascii_uppercase();
                    match graph.0.get(&key).and_then(|r| r.mu) {
                        Some(m) => format!("{b} ({m})"),
                        None => b.to_string(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" → "),
        },
        TrainStatus::NoData => FirmwareStatus::NoData,
        TrainStatus::Conflict => FirmwareStatus::Conflict,
        TrainStatus::Unconfirmed => FirmwareStatus::Unconfirmed,
    }
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct FirmwareView {
    status: FirmwareStatus,
    mu: Option<String>,
    series: Option<String>,
    notice: Option<vagflash_catalog::types::Text>,
}

#[tauri::command]
#[specta::specta]
pub fn train_firmware_status<R: Runtime>(
    app: AppHandle<R>,
    train: String,
    mu: Option<String>,
    brand: Option<Brand>,
) -> FirmwareView {
    let catalog = state(&app);
    let status = catalog.as_ref().map_or(FirmwareStatus::NoData, |c| {
        firmware_status(c, &train, mu.as_deref(), brand)
    });
    let release = catalog
        .as_ref()
        .and_then(|c| vagflash_catalog::engine::listed_build(&c.content, &train));
    let info = release.and_then(|b| b.firmware.as_ref());
    FirmwareView {
        status,
        mu: release
            .filter(|_| !info.is_some_and(|i| i.conflict))
            .and_then(|b| b.mu_version.clone()),
        series: info.and_then(|i| i.series.clone()),
        notice: info.and_then(|i| i.notice.clone()),
    }
}

#[cfg(test)]
mod tests {
    use vagflash_catalog::types::{AppliesTo, Citation, Date, Step, StepType, Text};
    use vagflash_catalog::{CatalogVersion, Content};

    use super::*;

    fn procedure(id: &str) -> Procedure {
        let text = Text {
            en: "x".into(),
            uk: "x".into(),
        };
        Procedure {
            id: id.into(),
            title: text.clone(),
            applies_to: AppliesTo::default(),
            goal: None,
            expert_only: false,
            before: vec![],
            steps: vec![Step {
                id: "s".into(),
                kind: StepType::Check,
                text,
                detail: None,
                menu: vec![],
                duration: None,
                image: None,
                when: None,
                sources: vec!["https://example.org".into()],
            }],
            if_it_fails: None,
            after_update: None,
            shares_drive_with: vec![],
            sources: vec![Citation {
                source: None,
                url: "https://example.org".into(),
            }],
            checked: Date::parse("2026-11-30").unwrap(),
            verified: false,
            todo: None,
        }
    }

    #[test]
    fn firmware_status_uses_catalog_builds() {
        let loaded = vagflash_catalog::compile::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/data"),
        );
        let catalog = Catalog::new(
            CatalogVersion::parse("2026-12-16.1").unwrap(),
            loaded.content,
        );
        let status = |s| firmware_status(&catalog, s, None, None);
        assert_eq!(
            status("MST2_EU_VW_ZR_P0478T"),
            FirmwareStatus::NewerKnown {
                build: "P0480T (MU0480)".into()
            }
        );
        assert_eq!(status("MST2_EU_VW_ZR_P0369T"), FirmwareStatus::UpToDate);
        for id in [
            "MOI3_EU_VW_R9690L",
            "CNS2_CN_VW_P0101D",
            "MST2_US_VW_P0216D",
            "MST2_US_VW_PQ_P0241T",
        ] {
            assert_eq!(status(id), FirmwareStatus::Unconfirmed, "{id}");
        }
        assert_eq!(
            firmware_status(&catalog, "MOI3_EU_VW_R9690L", Some("0969"), None),
            FirmwareStatus::Conflict
        );
        assert_eq!(status("MHI2Q_ER_AUG22_P5092"), FirmwareStatus::Unconfirmed);
        assert_eq!(status("MHI2_ER_AUG22_K2161"), FirmwareStatus::Unconfirmed);
        assert_eq!(status("MHI2_ER_AUG22_K3346"), FirmwareStatus::Conflict);
        assert_eq!(status("MHI2_ER_VWG11_P2125"), FirmwareStatus::Unconfirmed);
        assert_eq!(
            status("MHI2_ER_AU57x_P3634"),
            FirmwareStatus::NewerKnown {
                build: "K3663 (MU1425)".into()
            }
        );
        assert_eq!(status("MHI2_ER_XXX00_P0200"), FirmwareStatus::NoData);
        assert_eq!(status("garbage"), FirmwareStatus::NoData);
        assert_eq!(
            firmware_status(&catalog, "MST2_EU_VW_ZR_P0478T", Some("0481"), None),
            FirmwareStatus::Conflict
        );
        assert_eq!(
            firmware_status(&catalog, "MST2_EU_VW_ZR_P0478T", None, Some(Brand::Seat)),
            FirmwareStatus::Conflict
        );
    }

    #[test]
    fn guide_qr_contains_only_the_localized_procedure_url() {
        use crate::locale::Locale;
        let base = "https://example.org/app";
        let qr = guide_qr(base, "maps/mhi2-install", Locale::Uk).unwrap();
        assert_eq!(qr.url, "https://example.org/app/uk/maps/mhi2-install/");
        assert!(qr.image.starts_with("data:image/svg+xml;base64,"));
        assert!(guide_qr("http://example.org", "maps/mhi2-install", Locale::En).is_none());
        assert!(guide_qr(base, "../other", Locale::En).is_none());
    }

    #[test]
    fn every_embedded_guide_has_a_localized_pages_qr() {
        use crate::locale::Locale;
        use base64::Engine;
        let (catalog, _) = embedded_catalog().unwrap();
        for guide in catalog.content.procedures {
            for locale in [Locale::En, Locale::Uk] {
                let code = guide_qr(GUIDES_URL, &guide.id, locale).unwrap();
                assert_eq!(
                    code.url,
                    format!("{GUIDES_URL}{}/{}/", locale.as_str(), guide.id)
                );
                let svg = base64::engine::general_purpose::STANDARD
                    .decode(
                        code.image
                            .strip_prefix("data:image/svg+xml;base64,")
                            .unwrap(),
                    )
                    .unwrap();
                assert!(String::from_utf8(svg).unwrap().contains("<svg"));
            }
        }
    }

    #[test]
    fn embedded_catalog_loads() {
        let (catalog, origin) = embedded_catalog().unwrap();
        assert!(!catalog.content.families.is_empty());
        if embedded::SIGNATURE.is_none() {
            assert_eq!(origin, CatalogOrigin::Development);
        }
    }

    #[test]
    fn find_train_prefers_the_brand() {
        let content = Content {
            procedures: vec![
                procedure("find-train/generic"),
                procedure("find-train/skoda"),
            ],
            ..Content::default()
        };
        let catalog = Catalog::new(CatalogVersion::parse("2026-11-30.1").unwrap(), content);
        let id = |b| find_train(&catalog, b).map(|p| p.id);
        assert_eq!(id(Some(Brand::Skoda)).as_deref(), Some("find-train/skoda"));
        assert_eq!(id(Some(Brand::Audi)).as_deref(), Some("find-train/generic"));
        assert_eq!(id(None).as_deref(), Some("find-train/generic"));
        let empty = Catalog::new(
            CatalogVersion::parse("2026-11-30.1").unwrap(),
            Content::default(),
        );
        assert!(find_train(&empty, Some(Brand::Skoda)).is_none());
    }
}
