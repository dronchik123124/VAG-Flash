//! Skins known to the catalog, sorted by how well they fit a unit. Nothing
//! here downloads or writes a skin.

use serde::Serialize;
use tauri::{AppHandle, Runtime};
use vagflash_catalog::Content;
use vagflash_catalog::types::Skin;
use vagflash_core::{pattern, train::Train};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum SkinFit {
    SameRelease,
    /// For this kind of unit, but the page names no firmware release.
    UnknownRelease,
    OtherRelease,
    OtherUnit,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct SkinView {
    pub skin: Skin,
    pub fit: SkinFit,
}

fn fit(skin: &Skin, train: Option<&Train>) -> SkinFit {
    let Some(train) = train else {
        return SkinFit::OtherUnit;
    };
    let full = train.to_string();
    if !skin.trains.iter().any(|p| pattern::matches(p, &full)) {
        return SkinFit::OtherUnit;
    }
    if skin.builds.is_empty() {
        return SkinFit::UnknownRelease;
    }
    let same = skin.builds.iter().any(|build| {
        full.to_ascii_uppercase()
            .ends_with(&format!("_{}", build.to_ascii_uppercase()))
    });
    if same {
        SkinFit::SameRelease
    } else {
        SkinFit::OtherRelease
    }
}

pub fn skins_for(content: &Content, train: Option<&str>) -> Vec<SkinView> {
    let train = train.and_then(|t| Train::parse(t).ok());
    let mut views: Vec<SkinView> = content
        .skins
        .iter()
        .map(|skin| SkinView {
            fit: fit(skin, train.as_ref()),
            skin: skin.clone(),
        })
        .collect();
    views.sort_by_key(|v| v.fit);
    views
}

#[tauri::command]
#[specta::specta]
pub fn catalog_skins<R: Runtime>(app: AppHandle<R>, train: Option<String>) -> Vec<SkinView> {
    crate::catalog::state(&app)
        .map(|c| skins_for(&c.content, train.as_deref()))
        .unwrap_or_default()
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

    fn fits(train: &str) -> Vec<(String, SkinFit)> {
        let content = content();
        skins_for(&content, Some(train))
            .into_iter()
            .filter(|v| v.fit != SkinFit::OtherUnit)
            .map(|v| (v.skin.id, v.fit))
            .collect()
    }

    #[test]
    fn delphi_sees_only_the_delphi_archive() {
        assert_eq!(
            fits("MST2_EU_VW_E0220D"),
            [("delphi_skins".to_owned(), SkinFit::UnknownRelease)]
        );
    }

    #[test]
    fn a_skin_from_another_release_is_told_apart() {
        let pq = fits("MST2_EU_VW_PQ_P0480T");
        assert!(pq.contains(&("vw_pq_six".to_owned(), SkinFit::SameRelease)));
        assert!(pq.contains(&("vw_pq_audi".to_owned(), SkinFit::OtherRelease)));
        assert!(
            !pq.iter()
                .any(|(id, _)| id == "delphi_skins" || id == "zr_alpine")
        );
        assert_eq!(
            fits("MHI2_ER_SEG11_P4709").first().map(|(_, fit)| *fit),
            Some(SkinFit::SameRelease)
        );
    }

    #[test]
    fn without_a_car_everything_is_listed() {
        let content = content();
        assert_eq!(skins_for(&content, None).len(), content.skins.len());
        assert!(!content.skins.is_empty());
    }
}
