//! Whether a unit's build is the newest one the catalog knows.

use crate::pattern;
use crate::train::{Build, Train};

/// A build the catalog lists for a train pattern.
#[derive(Debug, Clone, Copy)]
pub struct KnownBuild<'a> {
    pub train: &'a str,
    pub build: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrainStatus {
    UpToDate,
    NewerKnown(Build),
    /// The catalog has no builds for this train, or the train has no build to compare.
    NoData,
}

/// Compares build numbers only: the letter (P, K, ...) marks the release type,
/// not its order, and the MIB2 Standard supplier letter is not part of the order.
pub fn train_status(train: &Train, known: &[KnownBuild<'_>]) -> TrainStatus {
    let Some(current) = train.build() else {
        return TrainStatus::NoData;
    };
    let base = train.base();
    let newest = known
        .iter()
        .filter(|k| pattern::matches(k.train, &base))
        .filter_map(|k| Build::parse(k.build))
        .max_by_key(Build::number);
    match newest {
        None => TrainStatus::NoData,
        Some(newest) if newest.number() > current.number() => TrainStatus::NewerKnown(newest),
        Some(_) => TrainStatus::UpToDate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn train(s: &str) -> Train {
        Train::parse(s).unwrap()
    }

    const KNOWN: &[KnownBuild<'static>] = &[
        KnownBuild {
            train: "MHI2_ER_XXX00",
            build: "P0100",
        },
        KnownBuild {
            train: "MHI2_ER_XXX00",
            build: "K0200",
        },
        KnownBuild {
            train: "MST2_EU_??_ZR",
            build: "P0400T",
        },
        KnownBuild {
            train: "MHI2_US_*",
            build: "P0900",
        },
    ];

    #[test]
    fn newer_build_is_reported() {
        assert_eq!(
            train_status(&train("MHI2_ER_XXX00_P0100"), KNOWN),
            TrainStatus::NewerKnown(Build::parse("K0200").unwrap())
        );
        assert_eq!(
            train_status(&train("MST2_EU_VW_ZR_P0300T"), KNOWN),
            TrainStatus::NewerKnown(Build::parse("P0400T").unwrap())
        );
    }

    #[test]
    fn same_or_newer_is_up_to_date() {
        assert_eq!(
            train_status(&train("MHI2_ER_XXX00_P0200"), KNOWN),
            TrainStatus::UpToDate
        );
        assert_eq!(
            train_status(&train("MHI2_ER_XXX00_K0300"), KNOWN),
            TrainStatus::UpToDate
        );
        assert_eq!(
            train_status(&train("mhi2_er_xxx00_p0200"), KNOWN),
            TrainStatus::UpToDate
        );
    }

    #[test]
    fn patterns_match_the_train_without_build() {
        assert_eq!(
            train_status(&train("MHI2_US_ANY1_P0100"), KNOWN),
            TrainStatus::NewerKnown(Build::parse("P0900").unwrap())
        );
        assert_eq!(
            train_status(&train("MST2_EU_VW_PQ_P0100T"), KNOWN),
            TrainStatus::NoData
        );
    }

    #[test]
    fn no_data() {
        assert_eq!(
            train_status(&train("MHI2_ER_OTHER_P0100"), KNOWN),
            TrainStatus::NoData
        );
        assert_eq!(
            train_status(&train("MHI2_ER_XXX00_P0100"), &[]),
            TrainStatus::NoData
        );
        assert_eq!(
            train_status(&train("MBA3_SOMETHING"), KNOWN),
            TrainStatus::NoData
        );
        let broken = [KnownBuild {
            train: "MHI2_ER_XXX00",
            build: "not a build",
        }];
        assert_eq!(
            train_status(&train("MHI2_ER_XXX00_P0100"), &broken),
            TrainStatus::NoData
        );
    }
}
