//! Exact firmware transitions. A listing is evidence of a release only.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::compat::Brand;
use crate::{Build, BuildSuffix, MuVersion, Prefix, Supplier, Train};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub mu: Option<MuVersion>,
    #[serde(default)]
    pub conflict: bool,
    #[serde(default)]
    pub latest: bool,
    /// Only documented, directed edges enter the engine.
    #[serde(default)]
    pub next: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Firmware(pub BTreeMap<String, Release>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Branch,
    Series,
    Older,
    Conflict,
    Unknown,
    Unconfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrainStatus {
    UpToDate,
    Update(Vec<Build>),
    Unconfirmed,
    Conflict,
    NoData,
}

pub fn series(build: &Build) -> Option<&str> {
    (build.suffix() == Some(BuildSuffix::T) && build.digits().len() == 4)
        .then(|| &build.digits()[..2])
}

pub fn matches_brand(train: &Train, brand: Brand) -> bool {
    let Some(variant) = train.brand() else {
        return false;
    };
    let codes: &[&str] = match brand {
        Brand::Volkswagen => &["VW"],
        Brand::Skoda => &["SK"],
        Brand::Audi => &["AU"],
        Brand::Seat => &["SE"],
        // Cupra cars on MIB2 run SEAT trains (SE, SEG11); no CU train is known.
        Brand::Cupra => &["CU", "SE"],
    };
    let variant = variant.as_str().to_ascii_uppercase();
    codes.iter().any(|code| variant.starts_with(code))
}

pub fn check_unit(train: &Train, brand: Option<Brand>) -> Result<(), Refusal> {
    if brand.is_some_and(|b| !matches_brand(train, b)) || !train.tail_parts().is_empty() {
        return Err(Refusal::Branch);
    }
    let build = train.build().ok_or(Refusal::Unknown)?;
    match train.prefix() {
        Prefix::Mst2
            if train.supplier() == Supplier::TechnisatPreh && train.platform().is_some() =>
        {
            series(build).ok_or(Refusal::Series)?;
        }
        Prefix::Mst2
            if train.supplier() == Supplier::Delphi
                && train.platform().is_none()
                && train.brand().is_some()
                && train.region().is_some()
                && build.digits().len() == 4 => {}
        Prefix::Mh2p if train.brand().is_some() && build.suffix().is_none() => {}
        Prefix::Mhi2 | Prefix::Mhi2q if build.suffix().is_none() => {}
        _ => return Err(Refusal::Branch),
    }
    Ok(())
}

pub fn check_pair(from: &Train, to: &Train) -> Result<(), Refusal> {
    // Alpine listings have no validated target, media or checksum contract.
    if from.supplier() == Supplier::Alpine {
        return Err(Refusal::Unconfirmed);
    }
    check_unit(from, None)?;
    check_unit(to, None)?;
    if !from.base().eq_ignore_ascii_case(&to.base()) || from.supplier() != to.supplier() {
        return Err(Refusal::Branch);
    }
    let a = from.build().ok_or(Refusal::Unknown)?;
    let b = to.build().ok_or(Refusal::Unknown)?;
    // https://mibvault.com/guides/mib-update-refused-version-jump-intermediate-path
    if from.supplier() == Supplier::Delphi {
        return Err(Refusal::Unconfirmed);
    }
    if series(a) != series(b) {
        return Err(Refusal::Series);
    }
    if b.number() <= a.number() {
        return Err(Refusal::Older);
    }
    Ok(())
}

impl Firmware {
    pub fn get(&self, train: &Train) -> Option<&Release> {
        self.0.get(&train.to_string().to_ascii_uppercase())
    }

    fn known(&self, train: &Train, observed: Option<MuVersion>) -> Result<MuVersion, Refusal> {
        let record = self.get(train).ok_or(Refusal::Unknown)?;
        if record.conflict {
            return Err(Refusal::Conflict);
        }
        let mu = record.mu.ok_or(Refusal::Unknown)?;
        if observed.is_some_and(|m| m != mu) {
            return Err(Refusal::Conflict);
        }
        Ok(mu)
    }

    pub fn step(
        &self,
        from: &Train,
        observed: Option<MuVersion>,
        to: &Train,
    ) -> Result<MuVersion, Refusal> {
        check_pair(from, to)?;
        let before = self.known(from, observed)?;
        let after = self.known(to, None)?;
        if after <= before {
            return Err(Refusal::Older);
        }
        let source = self.get(from).ok_or(Refusal::Unknown)?;
        if source.latest || !source.next.contains(&to.to_string().to_ascii_uppercase()) {
            return Err(Refusal::Unconfirmed);
        }
        Ok(after)
    }

    pub fn status(
        &self,
        train: &Train,
        observed: Option<MuVersion>,
        brand: Option<Brand>,
    ) -> TrainStatus {
        if check_unit(train, brand).is_err() {
            return TrainStatus::Conflict;
        }
        let Some(start) = self.get(train) else {
            return TrainStatus::NoData;
        };
        match self.known(train, observed) {
            Ok(_) if train.supplier() == Supplier::Alpine => return TrainStatus::Unconfirmed,
            Err(Refusal::Conflict) => return TrainStatus::Conflict,
            Err(_) => return TrainStatus::Unconfirmed,
            Ok(_) if start.latest && start.next.is_empty() => return TrainStatus::UpToDate,
            Ok(_) => {}
        }
        let mut queue = VecDeque::from([(train.clone(), Vec::new())]);
        let mut seen = BTreeSet::new();
        let mut best = BTreeMap::new();
        let mut highest_number = 0;
        while let Some((from, path)) = queue.pop_front() {
            let Some(node) = self.get(&from) else {
                continue;
            };
            for id in &node.next {
                let Ok(to) = Train::parse(id) else { continue };
                let Ok(mu) = self.step(&from, None, &to) else {
                    continue;
                };
                if !seen.insert(id) {
                    continue;
                }
                let Some(build) = to.build() else { continue };
                highest_number = highest_number.max(build.number());
                let mut steps = path.clone();
                steps.push(build.clone());
                best.entry(mu)
                    .and_modify(|slot| *slot = None)
                    .or_insert(Some(steps.clone()));
                queue.push_back((to, steps));
            }
        }
        match best.pop_last() {
            Some((_, Some(path))) if path.last().is_some_and(|b| b.number() == highest_number) => {
                TrainStatus::Update(path)
            }
            Some(_) => TrainStatus::Conflict,
            None => TrainStatus::Unconfirmed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn train(s: &str) -> Train {
        Train::parse(s).unwrap()
    }

    #[test]
    fn cupra_runs_seat_trains() {
        for unit in ["MHI2_ER_SEG11_P4709", "MST2_EU_SE_ZR_P0478T"] {
            assert!(matches_brand(&train(unit), Brand::Cupra), "{unit}");
            assert!(matches_brand(&train(unit), Brand::Seat), "{unit}");
        }
        assert!(!matches_brand(&train("MHI2_ER_VWG11_P2125"), Brand::Cupra));
        assert!(!matches_brand(
            &train("MHI2_ER_SEG11_P4709"),
            Brand::Volkswagen
        ));
    }

    #[test]
    fn series_is_independent_of_platform_market_supplier_and_build_kind() {
        let start = train("MST2_EU_VW_ZR_P0369T");
        for target in [
            "MST2_EU_VW_ZR_P0480T",
            "MST2_EU_VW_ZR_K0500T",
            "MST2_EU_VW_ZR_P3690T",
            "MST2_EU_VW_ZR_P370T",
        ] {
            assert_eq!(
                check_pair(&start, &train(target)),
                Err(Refusal::Series),
                "{target}"
            );
        }
        for target in [
            "MST2_EU_VW_PQ_P0370T",
            "MST2_EU_VW_P0370T",
            "MST2_US_VW_ZR_P0370T",
            "MST2_EU_SE_ZR_P0370T",
            "MST2_EU_VW_ZR_P0370D",
            "MST2_EU_VW_ZR_P0370",
            "MHI2_ER_VWG11_P0370",
        ] {
            assert_eq!(
                check_pair(&start, &train(target)),
                Err(Refusal::Branch),
                "{target}"
            );
        }
        assert_eq!(
            check_pair(&start, &train("MST2_EU_VW_ZR_P0369T")),
            Err(Refusal::Older)
        );
        assert!(check_pair(&start, &train("mst2_eu_vw_zr_P0370T")).is_ok());
    }

    fn graph() -> Firmware {
        serde_json::from_str(
            r#"{
            "MHI2_ER_VWX00_P0001":{"mu":"0100","next":["MHI2_ER_VWX00_K0002"]},
            "MHI2_ER_VWX00_K0002":{"mu":"0200","next":["MHI2_ER_VWX00_P0003"]},
            "MHI2_ER_VWX00_P0003":{"mu":"0300","latest":true}
        }"#,
        )
        .unwrap()
    }

    #[test]
    fn intermediate_is_required_and_only_reachable_releases_are_ranked() {
        let mut g = graph();
        let a = train("MHI2_ER_VWX00_P0001");
        let b = train("MHI2_ER_VWX00_K0002");
        let c = train("MHI2_ER_VWX00_P0003");
        assert_eq!(g.step(&a, None, &c), Err(Refusal::Unconfirmed));
        assert_eq!(
            g.status(&a, None, None),
            TrainStatus::Update(vec![b.build().unwrap().clone(), c.build().unwrap().clone()])
        );
        assert_eq!(g.status(&c, None, None), TrainStatus::UpToDate);
        assert_eq!(
            g.status(&a, MuVersion::parse("0101").ok(), None),
            TrainStatus::Conflict
        );
        assert_eq!(g.status(&a, None, Some(Brand::Audi)), TrainStatus::Conflict);
        g.0.remove(&b.to_string());
        assert_eq!(g.status(&a, None, None), TrainStatus::Unconfirmed);
        assert_eq!(g.status(&b, None, None), TrainStatus::NoData);
    }

    #[test]
    fn larger_build_is_insufficient_and_equal_mu_never_breaks_ties() {
        let mut g = graph();
        let a = train("MHI2_ER_VWX00_P0001");
        let b = train("MHI2_ER_VWX00_K0002");
        let c = train("MHI2_ER_VWX00_P0003");
        let mut other = g.get(&c).unwrap().clone();
        g.0.get_mut(&a.to_string())
            .unwrap()
            .next
            .push("MHI2_ER_VWX00_P0004".into());
        g.0.insert("MHI2_ER_VWX00_P0004".into(), other.clone());
        assert_eq!(g.status(&a, None, None), TrainStatus::Conflict);
        other.mu = MuVersion::parse("0250").ok();
        g.0.insert("MHI2_ER_VWX00_P0004".into(), other.clone());
        assert_eq!(g.status(&a, None, None), TrainStatus::Conflict);
        other.conflict = true;
        g.0.insert(b.to_string(), other);
        assert_eq!(g.step(&a, None, &b), Err(Refusal::Conflict));
        for (mu, err) in [
            (Some("0100"), Refusal::Older),
            (Some("0099"), Refusal::Older),
            (None, Refusal::Unknown),
        ] {
            g.0.insert(
                b.to_string(),
                Release {
                    mu: mu.map(|m| MuVersion::parse(m).unwrap()),
                    ..Release::default()
                },
            );
            assert_eq!(g.step(&a, None, &b), Err(err));
        }
        assert_eq!(
            check_pair(&a, &train("MHI2Q_ER_VWX00_P0002")),
            Err(Refusal::Branch)
        );
        assert_eq!(
            check_pair(&a, &train("MHI2_ER_VWX01_P0002")),
            Err(Refusal::Branch)
        );
        assert_eq!(check_pair(&b, &a), Err(Refusal::Older));
    }
}
