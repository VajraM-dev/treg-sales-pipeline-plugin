use jiff::civil::Date;

use crate::Result;
use crate::model::{ContactFilter, ContactView, ContactsView, LeadView, NewContact};
use crate::store::Store;

/// 50 people per page, counted from 1.
pub fn contacts(
    s: &mut Store,
    profile: i64,
    query: &str,
    filter: ContactFilter,
    page: u32,
) -> Result<ContactsView> {
    todo!()
}

pub fn contact(s: &mut Store, person_id: i64) -> Result<ContactView> {
    todo!()
}

/// Merges by email, then by name and company.
pub fn add_contact(s: &mut Store, profile: i64, new: NewContact) -> Result<ContactView> {
    todo!()
}

pub fn use_in_bet(
    s: &mut Store,
    person_id: i64,
    campaign_id: i64,
    today: Date,
) -> Result<LeadView> {
    todo!()
}

pub fn opt_out(s: &mut Store, person_id: i64, today: Date) -> Result<()> {
    todo!()
}

pub fn correct_opt_out(s: &mut Store, person_id: i64, reason: &str) -> Result<()> {
    todo!()
}

pub fn delete_person(s: &mut Store, person_id: i64) -> Result<()> {
    todo!()
}
