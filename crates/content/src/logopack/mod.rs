//! The station logo image pack: PNG files for the manual "assign an image to a preset"
//! menu of VW, Skoda and SEAT units.
//!
//! The pack lives in its own repository (see `docs/TASKS.md`, M5.5). Its layout:
//!
//! ```text
//! PROVENANCE.yaml     one entry per image: source, legal basis, date
//! logos/<name>.png    any size, PNG
//! ```
//!
//! [`build_card`] turns a checked repository into the tree for the card (`logos/` with
//! 160x120 images, the provenance file and a generated `ATTRIBUTION.txt`), and
//! [`validate_card`] checks such a tree again after it has been downloaded and unpacked.
//! An image without a provenance entry is never written to a card.

mod cutout;
mod error;
mod pack;
mod provenance;

pub use cutout::{Background, Cutout, cutout};
pub use error::LogoPackError;
pub use pack::{
    ATTRIBUTION_FILE, CardReport, LOGOS_DIR, PROVENANCE_FILE, build_card, build_selection,
    validate_card, validate_source,
};
pub use provenance::{Basis, ImageEntry, Provenance};
