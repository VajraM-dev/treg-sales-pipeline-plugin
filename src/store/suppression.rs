//! The do-not-contact list, kept as keyed hashes and shared by all profiles.

use rusqlite::{Connection, Transaction};

use crate::Result;

/// `value` is an email address or a domain. `kind` is `optout` or `bounce`.
pub fn add(tx: &Transaction, value: &str, kind: &str) -> Result<()> {
    todo!()
}

/// True when any value is on the list, under any salt.
pub fn hit(conn: &Connection, values: &[&str]) -> Result<bool> {
    todo!()
}
