//! Package verification: `metainfo2.txt` payload hashes and safe archive extraction.

pub mod archive;
pub mod metainfo;

pub use archive::{
    ArchiveError, ArchiveKind, ArchiveSource, Extracted, Member, Progress, extract, list,
};
pub use metainfo::{
    Check, Compatibility, FileCheck, FileStatus, Metainfo, MetainfoError, NameCheck, Payload,
    PayloadError, Role, Unit, Verdict, VerifyReport,
};

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}
