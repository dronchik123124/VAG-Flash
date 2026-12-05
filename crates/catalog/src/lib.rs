//! Catalog types, loading, signature check and updates.

pub mod bundle;
pub mod check;
#[cfg(feature = "compile")]
pub mod compile;
pub mod engine;
#[cfg(any(test, feature = "schema"))]
pub mod schema;
pub mod signature;
pub mod store;
pub mod types;
#[cfg(feature = "update")]
pub mod update;

#[cfg(test)]
mod schema_tests;

pub use bundle::{BundleError, Catalog, CatalogVersion, Content};
