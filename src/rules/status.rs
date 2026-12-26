use jiff::civil::Date;

use super::CountryRules;
use crate::Result;
use crate::model::{Detail, Lead, Person, Route, Status};

/// The one essential item a lead still needs. The text is the country.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    Fit,
    Route,
    VerifiedEmail,
    CountryConsent(String),
    CountryUnknown(String),
    Message,
}

pub fn missing(
    lead: &Lead,
    person: &Person,
    routes: &[Route],
    has_draft: bool,
    rules: &CountryRules,
) -> Option<Missing> {
    todo!()
}

/// Moves a lead to any status, except into Ready while something is missing.
pub fn change(
    lead: &Lead,
    to: Status,
    detail: &Detail,
    missing: Option<&Missing>,
    today: Date,
) -> Result<Lead> {
    todo!()
}
