pub mod cli;
pub mod demo;
pub mod error;
pub mod export;
pub mod import;
pub mod model;
pub mod recipes;
pub mod rules;
pub mod service;
pub mod store;
pub mod treg;
pub mod web;

pub use error::{Error, Kind, Result};

/// Lowercase hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The local date. `PIPELINE_TODAY` overrides it in debug builds and tests only.
pub fn today() -> jiff::civil::Date {
    if cfg!(debug_assertions)
        && let Some(date) = std::env::var("PIPELINE_TODAY")
            .ok()
            .and_then(|d| d.parse().ok())
    {
        return date;
    }
    jiff::ZonedDateTime::now().date()
}
