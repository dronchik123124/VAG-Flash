//! Station tables and station logo databases for the radio of MIB2 units.
//!
//! The table layout of the logo database comes from the MIB wiki guide
//! "Mod Database SQLite radio logos stations" (see `docs/SOURCES.md`), not from a
//! specification. The base database is always supplied by the user.

mod database;
mod error;
mod input;
mod logo;
mod nrada;
mod table;

pub use database::{
    Country, DatabaseOptions, DatabaseReport, LogoImage, LogoTarget, VersionChange, build_database,
    check_schema, inspect_ukrainian_base,
};
pub use error::StationError;
pub use input::{parse_dab_csv, parse_mhz, parse_transmitters_csv};
pub use logo::{LogoSize, prepare_logo};
pub use nrada::{
    NradaFm, NradaRegister, NradaReport, parse_rows as parse_nrada_rows,
    read_xlsx as read_nrada_xlsx,
};
pub use table::{
    Conflict, DabEntry, DabService, FM_MAX_KHZ, FM_MIN_KHZ, FmStation, StationTable, TableReport,
    Transmitter, is_russian_pi, name_key,
};
