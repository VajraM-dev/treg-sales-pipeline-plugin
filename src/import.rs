//! Brings in data from version 1.x. The old folder is never changed.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::Result;
use crate::store::Store;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ImportCounts {
    pub profiles: u32,
    pub bets: u32,
    pub companies: u32,
    pub people: u32,
    pub messages: u32,
    pub lookups: u32,
    /// Do-not-contact entries.
    pub blocked: u32,
}

/// The summary shown before anything is written.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ImportPlan {
    pub from: PathBuf,
    pub counts: ImportCounts,
    /// Paid results that fit more than one person, for the user to resolve.
    pub unresolved: Vec<String>,
    /// Music campaigns left for a later version.
    pub music: Vec<String>,
    /// Such as an unknown status that became Not ready.
    pub notes: Vec<String>,
}

/// What was added. A second import of the same folder adds nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ImportReport {
    pub counts: ImportCounts,
    pub unresolved: Vec<String>,
}

pub fn plan(from: &Path) -> Result<ImportPlan> {
    todo!()
}

pub fn apply(s: &mut Store, plan: &ImportPlan) -> Result<ImportReport> {
    todo!()
}
