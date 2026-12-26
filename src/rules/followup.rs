use jiff::civil::Date;

use crate::Result;
use crate::model::{Lead, MessageKind, Signal};

pub fn mark_sent(lead: &Lead, kind: MessageKind, today: Date) -> Result<Lead> {
    todo!()
}

/// The lead after time has passed, or `None` when nothing changes.
pub fn sweep(lead: &Lead, today: Date) -> Option<Lead> {
    todo!()
}

/// Monday to Friday; public holidays are not considered.
pub fn add_working_days(from: Date, n: u32) -> Date {
    todo!()
}

/// True when a signal is 0 to 90 days old.
pub fn has_reason_now(signals: &[Signal], today: Date) -> bool {
    todo!()
}
