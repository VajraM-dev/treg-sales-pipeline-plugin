use jiff::ToSpan;
use jiff::civil::{Date, Weekday};

use crate::Result;
use crate::error::{Error, Kind};
use crate::model::{Lead, MessageKind, Signal, Status};

pub fn mark_sent(lead: &Lead, kind: MessageKind, today: Date) -> Result<Lead> {
    if kind == MessageKind::Followup && lead.sent_count >= 3 {
        return Err(Error::new(
            Kind::Usage,
            "usage",
            "A lead gets at most three messages before a reply.",
        ));
    }
    let mut next = lead.clone();
    next.next_step = String::new();
    let due_on = match kind {
        MessageKind::First => {
            next.sent_count = 1;
            add_working_days(today, 4)
        }
        MessageKind::Followup => {
            next.sent_count = lead.sent_count + 1;
            add_working_days(today, 5)
        }
        MessageKind::Answer => {
            next.sent_count = 1;
            add_working_days(today, 4)
        }
    };
    // A message before a call does not cancel the call.
    if lead.status != Status::Meeting {
        next.status = Status::Waiting;
        next.status_since = today;
        next.snoozed_from = None;
        next.close_reason = None;
        next.due_on = Some(due_on);
    }
    Ok(next)
}

/// The lead after time has passed, or `None` when nothing changes.
pub fn sweep(lead: &Lead, today: Date) -> Option<Lead> {
    match lead.status {
        Status::Waiting if lead.sent_count >= 3 && lead.due_on.is_some_and(|due| due < today) => {
            let mut next = lead.clone();
            next.status = Status::Closed;
            next.status_since = today;
            next.close_reason = Some("No response".into());
            next.next_step = String::new();
            Some(next)
        }
        Status::Snoozed if lead.due_on.is_some_and(|due| due <= today) => {
            let mut next = lead.clone();
            next.status = lead.snoozed_from.unwrap_or(Status::Waiting);
            next.status_since = today;
            next.snoozed_from = None;
            next.next_step = String::new();
            next.due_on = (next.status == Status::Waiting).then_some(today);
            Some(next)
        }
        _ => None,
    }
}

/// Monday to Friday; public holidays are not considered.
pub fn add_working_days(from: Date, n: u32) -> Date {
    let mut date = from;
    let mut left = n;
    while left > 0 {
        let Ok(next) = date.tomorrow() else {
            break;
        };
        date = next;
        if !matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday) {
            left -= 1;
        }
    }
    date
}

/// True when a signal is 0 to 90 days old.
pub fn has_reason_now(signals: &[Signal], today: Date) -> bool {
    let oldest = today - 90.days();
    signals
        .iter()
        .any(|signal| signal.dated_on <= today && signal.dated_on >= oldest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Fit;
    use jiff::civil::date;

    const TODAY: Date = date(2027, 1, 12);

    fn lead(status: Status) -> Lead {
        Lead {
            id: 1,
            campaign_id: 1,
            person_id: 1,
            status,
            status_since: date(2027, 1, 4),
            fit: Fit::Yes,
            fit_reason: "Opened a second site".into(),
            why_person: String::new(),
            guess: String::new(),
            next_step: String::new(),
            due_on: None,
            skip_until: None,
            snoozed_from: None,
            sent_count: 1,
            close_reason: None,
            deal_minor: None,
            deal_currency: None,
        }
    }

    #[test]
    fn a_snoozed_lead_returns_to_waiting_due_today() {
        let snoozed = Lead {
            status: Status::Snoozed,
            due_on: Some(TODAY),
            snoozed_from: Some(Status::Waiting),
            ..lead(Status::Snoozed)
        };
        let back = sweep(&snoozed, TODAY).unwrap();
        assert_eq!(back.status, Status::Waiting);
        assert_eq!(back.due_on, Some(TODAY));

        let answered = Lead {
            snoozed_from: Some(Status::Replied),
            ..snoozed
        };
        let back = sweep(&answered, TODAY).unwrap();
        assert_eq!(back.status, Status::Replied);
        assert_eq!(back.due_on, None);
    }

    #[test]
    fn sending_clears_snooze_and_close_fields() {
        let old = Lead {
            status: Status::Closed,
            snoozed_from: Some(Status::Waiting),
            close_reason: Some("No response".into()),
            ..lead(Status::Closed)
        };
        let sent = mark_sent(&old, MessageKind::First, TODAY).unwrap();
        assert_eq!(sent.status, Status::Waiting);
        assert_eq!(sent.snoozed_from, None);
        assert_eq!(sent.close_reason, None);
    }
}
