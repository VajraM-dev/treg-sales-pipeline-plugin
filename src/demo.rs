//! Invented demo data.

use jiff::civil::Date;

use crate::Result;
use crate::store::Store;

/// Fills an empty temporary database and sets `meta.demo` to `1`.
pub fn load(s: &mut Store, today: Date) -> Result<()> {
    todo!()
}
