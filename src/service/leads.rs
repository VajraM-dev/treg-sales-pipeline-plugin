use jiff::civil::Date;

use crate::Result;
use crate::model::{Detail, Fit, LeadView, Status};
use crate::store::Store;

pub fn change_status(
    s: &mut Store,
    lead_id: i64,
    to: Status,
    detail: Detail,
    today: Date,
) -> Result<LeadView> {
    todo!()
}

/// An empty `fact_text` keeps the saved one while the new body still contains it.
pub fn save_message(s: &mut Store, lead_id: i64, body: &str, fact_text: &str) -> Result<LeadView> {
    todo!()
}

pub fn mark_sent(s: &mut Store, lead_id: i64, today: Date) -> Result<LeadView> {
    todo!()
}

/// Hides the lead from Today until tomorrow.
pub fn skip(s: &mut Store, lead_id: i64, today: Date) -> Result<LeadView> {
    todo!()
}

pub fn set_fit(
    s: &mut Store,
    lead_id: i64,
    fit: Fit,
    reason: &str,
    guess: &str,
    why_person: &str,
) -> Result<LeadView> {
    todo!()
}
