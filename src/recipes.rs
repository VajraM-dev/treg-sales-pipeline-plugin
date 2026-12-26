//! Named lookup sequences: what they cost, and running them within a budget.

use jiff::civil::Date;
use serde::Serialize;

use crate::Result;
use crate::model::Campaign;
use crate::store::Store;
use crate::treg::Treg;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Estimate {
    pub likely_micro: i64,
    pub max_micro: i64,
    pub calls: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RunReport {
    pub saved: u32,
    pub empty: u32,
    pub skipped: u32,
    pub held: u32,
    pub unmapped: u32,
    pub charged_micro: i64,
}

pub fn estimate(t: &dyn Treg, recipe: &str, bet: &Campaign, rows: u32) -> Result<Estimate> {
    todo!()
}

/// Uses the recipes built into the program.
pub fn run(
    s: &mut Store,
    t: &dyn Treg,
    recipe: &str,
    campaign_id: i64,
    rows: u32,
    today: Date,
) -> Result<RunReport> {
    todo!()
}

/// The same as `run`, with the text of a recipe file, so tests do not depend on the built-in one.
pub fn run_from(
    recipes: &str,
    s: &mut Store,
    t: &dyn Treg,
    recipe: &str,
    campaign_id: i64,
    rows: u32,
    today: Date,
) -> Result<RunReport> {
    todo!()
}
