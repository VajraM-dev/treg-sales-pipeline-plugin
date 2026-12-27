use jiff::civil::Date;

use super::CountryRules;
use super::followup::add_working_days;
use crate::Result;
use crate::error::{Error, Kind};
use crate::model::{CheckResult, Detail, Fit, Lead, Person, ReplyKind, Route, RouteKind, Status};

/// The one essential item a lead still needs. The text is the country.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    Fit,
    Route,
    VerifiedEmail,
    /// Every address found was checked and is invalid.
    ValidEmail,
    CountryConsent(String),
    CountryUnknown(String),
    Source,
    Message,
}

fn explain(missing: &Missing) -> String {
    match missing {
        Missing::Fit => "Set the fit to yes or maybe first.".into(),
        Missing::Route => "Add an email address first.".into(),
        Missing::VerifiedEmail => "Add a verified email address first.".into(),
        Missing::ValidEmail => {
            "What was found is invalid. Add another verified email address first.".into()
        }
        Missing::CountryConsent(country) if country.trim().is_empty() => {
            "Missing: their country".into()
        }
        Missing::CountryConsent(country) => {
            format!("Record consent before emailing {country}.")
        }
        Missing::CountryUnknown(country) if country.trim().is_empty() => {
            "Missing: their country".into()
        }
        Missing::CountryUnknown(country) => {
            format!("Check the email rules for {country} before emailing.")
        }
        Missing::Source => "Missing: where you found them".into(),
        Missing::Message => "Draft a message first.".into(),
    }
}

pub fn usable_email<'a>(
    person: &Person,
    routes: &'a [Route],
    rules: &CountryRules,
) -> Option<&'a Route> {
    routes.iter().find(|route| {
        route.kind == RouteKind::Email
            && route.result == CheckResult::Valid
            && ((route.consent_source.is_some() && route.consent_on.is_some())
                || matches!(
                    rules.email(&person.country, super::is_named_address(&route.value)),
                    super::Permission::Allowed { .. }
                ))
    })
}

pub fn missing(
    lead: &Lead,
    person: &Person,
    routes: &[Route],
    has_draft: bool,
    rules: &CountryRules,
) -> Option<Missing> {
    if lead.fit == Fit::No {
        return Some(Missing::Fit);
    }
    let emails: Vec<&Route> = routes
        .iter()
        .filter(|route| route.kind == RouteKind::Email)
        .collect();
    if emails.is_empty() {
        return Some(Missing::Route);
    }
    let valid: Vec<&Route> = emails
        .iter()
        .copied()
        .filter(|route| route.result == CheckResult::Valid)
        .collect();
    if valid.is_empty() {
        let all_invalid = emails
            .iter()
            .all(|route| route.result == CheckResult::Invalid);
        return Some(if all_invalid {
            Missing::ValidEmail
        } else {
            Missing::VerifiedEmail
        });
    }
    let usable = match usable_email(person, routes, rules) {
        Some(route) => route,
        None => {
            let needs_consent = valid.iter().any(|route| {
                matches!(
                    rules.email(&person.country, super::is_named_address(&route.value)),
                    super::Permission::ConsentNeeded
                )
            });
            return Some(if needs_consent {
                Missing::CountryConsent(person.country.clone())
            } else {
                Missing::CountryUnknown(person.country.clone())
            });
        }
    };
    let rule = rules.rule(&person.country, super::is_named_address(&usable.value));
    if super::needs_source(rule)
        && person.source_label.trim().is_empty()
        && person.source_url.trim().is_empty()
    {
        return Some(Missing::Source);
    }
    if !has_draft {
        return Some(Missing::Message);
    }
    None
}

/// Moves a lead to any status, except into Ready while something is missing.
pub fn change(
    lead: &Lead,
    to: Status,
    detail: &Detail,
    missing: Option<&Missing>,
    today: Date,
) -> Result<Lead> {
    let mut next = lead.clone();
    let mut close_reason: Option<String> = None;
    next.deal_minor = None;
    next.deal_currency = None;
    match detail {
        Detail::None => next.status = to,
        Detail::Reply { kind, until, .. } => match kind {
            ReplyKind::NotInterested => {
                next.status = Status::Closed;
                close_reason = Some("Not interested".into());
            }
            ReplyKind::OptOut => {
                next.status = Status::Closed;
                close_reason = Some("Opted out".into());
            }
            ReplyKind::NotNow | ReplyKind::OutOfOffice if until.is_some() => {
                next.status = Status::Snoozed;
            }
            _ => next.status = Status::Replied,
        },
        Detail::Meeting { .. } => next.status = Status::Meeting,
        Detail::Snooze { .. } => next.status = Status::Snoozed,
        Detail::Won { minor, currency } => {
            next.status = Status::Closed;
            next.deal_minor = Some(*minor);
            next.deal_currency = Some(currency.clone());
        }
        Detail::Lost { reason } => {
            next.status = Status::Closed;
            close_reason = Some(reason.clone());
        }
        Detail::NoResponse => {
            next.status = Status::Closed;
            close_reason = Some("No response".into());
        }
    }
    if next.status == Status::Ready
        && let Some(found) = missing
    {
        return Err(Error::new(Kind::Failure, "not_ready", explain(found)));
    }
    next.status_since = today;
    next.next_step = String::new();
    if lead.status == Status::Closed && next.status == Status::Ready {
        // Contact starts over, so the next message is a first message.
        next.sent_count = 0;
    }
    if next.status != Status::Snoozed {
        next.snoozed_from = None;
    }
    if next.status == Status::Closed {
        next.close_reason = close_reason;
    } else {
        next.close_reason = None;
        next.deal_minor = None;
        next.deal_currency = None;
    }
    match next.status {
        Status::Waiting => {
            next.due_on = Some(add_working_days(today, 4));
        }
        Status::Snoozed => {
            let until = match detail {
                Detail::Snooze { until } => *until,
                Detail::Reply { until, .. } => *until,
                _ => None,
            };
            next.snoozed_from = match detail {
                Detail::Reply {
                    kind: ReplyKind::NotNow,
                    until: Some(_),
                    ..
                } => Some(Status::Replied),
                _ if lead.status == Status::Snoozed => lead.snoozed_from,
                _ => Some(lead.status),
            };
            next.due_on = until;
        }
        Status::Meeting => {
            next.due_on = match detail {
                Detail::Meeting { on } => *on,
                _ => None,
            };
        }
        Status::Replied => {
            next.due_on = None;
        }
        Status::NotReady | Status::Ready | Status::Closed => {
            next.due_on = None;
        }
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::country::{AddressKind, CountryResult, CountryRule};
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
            due_on: Some(date(2027, 1, 20)),
            skip_until: None,
            snoozed_from: None,
            sent_count: 1,
            close_reason: None,
            deal_minor: None,
            deal_currency: None,
        }
    }

    fn person(country: &str) -> Person {
        Person {
            id: 1,
            profile_id: 1,
            company_id: Some(1),
            name: "Owen Achterberg".into(),
            role: "Operations Director".into(),
            city: String::new(),
            country: country.into(),
            source_label: "Company news".into(),
            source_url: "https://kestrelfoods.example/news".into(),
            found_on: date(2027, 1, 4),
        }
    }

    fn route(value: &str, result: CheckResult) -> Route {
        Route {
            id: 1,
            person_id: 1,
            kind: RouteKind::Email,
            value: value.into(),
            result,
            checked_on: Some(date(2027, 1, 5)),
            consent_source: None,
            consent_on: None,
        }
    }

    fn rule(country: &str, address: AddressKind, result: CountryResult) -> CountryRule {
        CountryRule {
            country: country.into(),
            address,
            result,
            conditions: vec![],
            lines: vec!["{postal_address}".into()],
            source_url: "https://regulator.example/email".into(),
            checked_on: date(2027, 1, 2),
            note: String::new(),
        }
    }

    fn rules() -> CountryRules {
        CountryRules {
            rules: vec![
                rule("Ireland", AddressKind::Named, CountryResult::Allowed),
                rule("Germany", AddressKind::Named, CountryResult::ConsentNeeded),
                rule("Norway", AddressKind::Named, CountryResult::Unknown),
                rule("Mixed", AddressKind::Named, CountryResult::ConsentNeeded),
                rule("Mixed", AddressKind::Generic, CountryResult::Unknown),
                rule("Generic", AddressKind::Generic, CountryResult::Allowed),
            ],
        }
    }

    #[test]
    fn country_rules_depend_on_each_address() {
        let ready = lead(Status::NotReady);
        let named = [route("owen@kestrelfoods.example", CheckResult::Valid)];
        assert_eq!(
            missing(&ready, &person("Ireland"), &named, true, &rules()),
            None
        );
        let generic = [route("info@kestrelfoods.example", CheckResult::Valid)];
        assert_eq!(
            missing(&ready, &person("Ireland"), &generic, true, &rules()),
            Some(Missing::CountryUnknown("Ireland".into()))
        );
        assert_eq!(
            missing(&ready, &person("Generic"), &generic, true, &rules()),
            None
        );
    }

    #[test]
    fn consent_counts_only_for_its_own_address() {
        let mut dead = route("old@kestrelfoods.example", CheckResult::Invalid);
        dead.consent_source = Some("Web form".into());
        dead.consent_on = Some(date(2027, 1, 10));
        let valid = route("owen@kestrelfoods.example", CheckResult::Valid);
        assert_eq!(
            missing(
                &lead(Status::NotReady),
                &person("Germany"),
                &[valid.clone(), dead],
                true,
                &rules()
            ),
            Some(Missing::CountryConsent("Germany".into()))
        );
        let mut consented = valid;
        consented.consent_source = Some("Web form".into());
        consented.consent_on = Some(date(2027, 1, 10));
        assert_eq!(
            missing(
                &lead(Status::NotReady),
                &person("Germany"),
                &[consented],
                true,
                &rules()
            ),
            None
        );
    }

    #[test]
    fn valid_addresses_are_checked_for_their_own_kind() {
        let ready = lead(Status::NotReady);
        let mixed = [
            route("owen@kestrelfoods.example", CheckResult::Valid),
            route("info@kestrelfoods.example", CheckResult::Valid),
        ];
        assert_eq!(
            missing(&ready, &person("Mixed"), &mixed, true, &rules()),
            Some(Missing::CountryConsent("Mixed".into()))
        );
        let unknown = [
            route("info@kestrelfoods.example", CheckResult::Valid),
            route("sales@kestrelfoods.example", CheckResult::Invalid),
        ];
        assert_eq!(
            missing(&ready, &person("Mixed"), &unknown, true, &rules()),
            Some(Missing::CountryUnknown("Mixed".into()))
        );
    }

    #[test]
    fn closed_details_come_only_from_this_change() {
        let old = Lead {
            status: Status::Closed,
            close_reason: Some("No response".into()),
            deal_minor: Some(1_000_000),
            deal_currency: Some("USD".into()),
            ..lead(Status::Closed)
        };
        let won = change(
            &old,
            Status::Closed,
            &Detail::Won {
                minor: 2_000_000,
                currency: "EUR".into(),
            },
            None,
            TODAY,
        )
        .unwrap();
        assert_eq!(won.close_reason, None);
        assert_eq!(won.deal_minor, Some(2_000_000));
        assert_eq!(won.deal_currency.as_deref(), Some("EUR"));

        let reopened = change(&won, Status::Ready, &Detail::None, None, TODAY).unwrap();
        assert_eq!(reopened.close_reason, None);
        assert_eq!(reopened.deal_minor, None);
        assert_eq!(reopened.deal_currency, None);

        let lost = change(
            &old,
            Status::Closed,
            &Detail::Lost {
                reason: "Chose a competitor".into(),
            },
            None,
            TODAY,
        )
        .unwrap();
        assert_eq!(lost.close_reason.as_deref(), Some("Chose a competitor"));
        assert_eq!(lost.deal_minor, None);
        assert_eq!(lost.deal_currency, None);
    }

    #[test]
    fn old_due_and_snooze_fields_are_cleared() {
        let snoozed = Lead {
            status: Status::Snoozed,
            due_on: Some(date(2027, 2, 1)),
            snoozed_from: Some(Status::Waiting),
            ..lead(Status::Snoozed)
        };
        for to in [Status::NotReady, Status::Ready, Status::Closed] {
            let detail = if to == Status::Closed {
                Detail::NoResponse
            } else {
                Detail::None
            };
            let after = change(&snoozed, to, &detail, None, TODAY).unwrap();
            assert_eq!(after.due_on, None, "{to:?}");
            assert_eq!(after.snoozed_from, None, "{to:?}");
        }
        let waiting = Lead {
            status: Status::Waiting,
            due_on: Some(date(2027, 1, 18)),
            ..lead(Status::Waiting)
        };
        let closed = change(&waiting, Status::Closed, &Detail::NoResponse, None, TODAY).unwrap();
        assert_eq!(closed.due_on, None);
    }

    #[test]
    fn not_now_returns_as_replied_and_out_of_office_keeps_the_old_status() {
        let waiting = lead(Status::Waiting);
        let not_now = change(
            &waiting,
            Status::Snoozed,
            &Detail::Reply {
                kind: ReplyKind::NotNow,
                text: "Ask me next month.".into(),
                until: Some(date(2027, 2, 1)),
            },
            None,
            TODAY,
        )
        .unwrap();
        assert_eq!(not_now.status, Status::Snoozed);
        assert_eq!(not_now.snoozed_from, Some(Status::Replied));

        let ooo = change(
            &waiting,
            Status::Snoozed,
            &Detail::Reply {
                kind: ReplyKind::OutOfOffice,
                text: "Away until February.".into(),
                until: Some(date(2027, 2, 1)),
            },
            None,
            TODAY,
        )
        .unwrap();
        assert_eq!(ooo.status, Status::Snoozed);
        assert_eq!(ooo.snoozed_from, Some(Status::Waiting));
    }
}
