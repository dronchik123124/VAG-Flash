use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum StationError {
    #[error("the radio database has the wrong region, country, integrity or logo size")]
    InvalidRadioBase,
    #[error("shared PI and frequency refer to another station in the backup")]
    AmbiguousStation,
    #[error("input line {line}: {reason}")]
    Input { line: usize, reason: String },
    #[error("the database has no table {0}")]
    MissingTable(&'static str),
    #[error("table {table} lacks the columns {columns:?}")]
    MissingColumns {
        table: &'static str,
        columns: Vec<&'static str>,
    },
    #[error("country {0} is not in CountryRegionData")]
    UnknownCountry(i64),
    #[error("logo for {target}: {reason}")]
    BadLogo { target: String, reason: String },
    #[error("output file {0} already exists")]
    OutputExists(PathBuf),
    #[error("database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl StationError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::AmbiguousStation => "station_ambiguous",
            Self::InvalidRadioBase => "station_invalid_base",
            Self::Input { .. } => "station_input",
            Self::MissingTable(_) => "station_missing_table",
            Self::MissingColumns { .. } => "station_missing_columns",
            Self::UnknownCountry(_) => "station_unknown_country",
            Self::BadLogo { .. } => "station_bad_logo",
            Self::OutputExists(_) => "station_output_exists",
            Self::Database(_) => "station_database",
            Self::Io(_) => "station_io",
        }
    }
}
