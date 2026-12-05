use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum PoiError {
    #[error("the set has no categories")]
    NoCategories,
    #[error("too many categories ({0}); the type ids would collide")]
    TooManyCategories(usize),
    #[error("category {key:?}: {reason}")]
    BadCategory { key: String, reason: &'static str },
    #[error("language code {0:?} is not of the form xx_XX")]
    BadLanguage(String),
    #[error("category {key:?}, point {index}: {reason}")]
    BadPoint {
        key: String,
        index: usize,
        reason: &'static str,
    },
    #[error("output folder {0} exists and is not empty")]
    OutputNotEmpty(PathBuf),
    #[error("input line {line}: {reason}")]
    Input { line: usize, reason: String },
    #[error("cannot render icon {key:?}: {reason}")]
    Icon { key: String, reason: String },
    #[error("database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl PoiError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoCategories => "poi_no_categories",
            Self::TooManyCategories(_) => "poi_too_many_categories",
            Self::BadCategory { .. } => "poi_bad_category",
            Self::BadLanguage(_) => "poi_bad_language",
            Self::BadPoint { .. } => "poi_bad_point",
            Self::OutputNotEmpty(_) => "poi_output_not_empty",
            Self::Input { .. } => "poi_input",
            Self::Icon { .. } => "poi_icon",
            Self::Database(_) => "poi_database",
            Self::Io(_) => "poi_io",
        }
    }
}
