//! Domain types for VAG Flash. No I/O, so everything here is testable in isolation.

pub mod compat;
pub mod ident;
pub mod media_plan;
pub mod pattern;
pub mod status;
pub mod template;
pub mod train;

pub use ident::{
    HardwarePartNumber, IdentError, Mst2HardwareIndex, MuVersion, SoftwarePartGroup,
    SoftwarePartNumber,
};
pub use status::{KnownBuild, TrainStatus, train_status};
pub use train::{
    BrandVariant, Build, BuildKind, BuildSuffix, Family, ParseError, Platform, Prefix, Region,
    Supplier, Train, TrainPart,
};
