use std::io;
use std::path::PathBuf;

use crate::station::StationError;

#[derive(Debug, thiserror::Error)]
pub enum LogoPackError {
    #[error("{0} is missing")]
    MissingFile(&'static str),
    #[error("PROVENANCE.yaml: {0}")]
    Parse(String),
    #[error("the pack has {} problem(s), first: {}", .0.len(), .0.first().map_or("", String::as_str))]
    Invalid(Vec<String>),
    #[error("output folder {0} must not exist or must be empty")]
    OutputNotEmpty(PathBuf),
    #[error(transparent)]
    Logo(#[from] StationError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl LogoPackError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingFile(_) => "logopack_missing_file",
            Self::Parse(_) => "logopack_parse",
            Self::Invalid(_) => "logopack_invalid",
            Self::OutputNotEmpty(_) => "logopack_output_not_empty",
            Self::Logo(_) => "logopack_bad_image",
            Self::Io(_) => "logopack_io",
        }
    }

    /// Every problem found, for a report; empty for errors that are not about content.
    pub fn problems(&self) -> &[String] {
        match self {
            Self::Invalid(list) => list,
            _ => &[],
        }
    }
}
