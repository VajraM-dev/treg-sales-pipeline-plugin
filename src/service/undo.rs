use rusqlite::{Connection, Transaction, params};
use serde_json::Value;

use crate::Result;
use crate::error::{Error, Kind};
use crate::model::{Detail, Event, EventKind, Person, Status};
use crate::rules;
use crate::store::{Store, contacts as contact_store, leads as lead_store, messages};

use super::{
    Before, busy_colleague, is_active, lead_or_err, log_move, person_or_err, ready_suppressed,
    save_lead,
};

/// What a person did that cannot be reversed. `None` for changes the program made by itself.
fn locked_what(event: &Event) -> Option<&'static str> {
    match event.kind {
        EventKind::OptOut => Some("an opt-out"),
        EventKind::OptOutCorrected => Some("a corrected opt-out"),
        EventKind::Budget if event.text.starts_with("Plan ") => {
            Some("approving, finishing or stopping a plan")
        }
        EventKind::Budget => Some("a budget approval"),
        EventKind::Bet => Some("adding or changing a campaign"),
        EventKind::Note if event.text.starts_with(super::BOUNCED) => Some("a bounced address"),
        EventKind::Note if event.text == "Deleted a contact." => Some("a deletion"),
        _ => None,
    }
}

fn refuse(what: &str) -> Error {
    Error::new(
        Kind::Usage,
        "usage",
        format!("The last change was {what}, and it cannot be undone."),
    )
}

fn person_name(conn: &Connection, event: &Event, before: Option<&Before>) -> Result<String> {
    let person_id = event
        .person_id
        .or_else(|| {
            event
                .lead_id
                .and_then(|id| lead_store::lead(conn, id).ok().flatten())
                .map(|lead| lead.person_id)
        })
        .or_else(|| before.and_then(|before| before.lead.as_ref().map(|lead| lead.person_id)));
    let Some(person_id) = person_id else {
        return Ok(String::new());
    };
    Ok(contact_store::person(conn, person_id)?
        .map(|person| person.name)
        .unwrap_or_default())
}

fn with_who(what: &str, who: &str) -> String {
    if who.trim().is_empty() {
        what.to_string()
    } else {
        format!("{what}: {}", who.trim())
    }
}

fn sent_what(conn: &Connection, event: &Event) -> String {
    let title = super::sent_title(conn, event);
    let rest = title.strip_prefix("You ").unwrap_or(&title);
    let mut chars = rest.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => "Sent a message".into(),
    }
}

fn undo_what(conn: &Connection, event: &Event, before: Option<&Before>) -> Result<String> {
    let what = match event.kind {
        EventKind::Drafted => "Saved a draft".to_string(),
        EventKind::Sent => sent_what(conn, event),
        EventKind::Reply => "Logged a reply".to_string(),
        EventKind::Meeting => "Set a meeting".to_string(),
        EventKind::Skipped => "Skipped for today".to_string(),
        EventKind::Fit => "Updated the fit".to_string(),
        EventKind::Status => match event.text.as_str() {
            "Won" => "Closed as won".to_string(),
            "No response" => "Closed as no response".to_string(),
            "Opted out" => "Opted out".to_string(),
            text if text.starts_with("Until ") => "Snoozed".to_string(),
            "" => "Changed status".to_string(),
            _ => "Closed as lost".to_string(),
        },
        _ => "Changed".to_string(),
    };
    let who = person_name(conn, event, before)?;
    Ok(with_who(&what, &who))
}

/// Closing a lead can make a colleague Ready. The colleague waits again when that is undone.
fn take_company_back(tx: &Transaction, person: &Person, lead_id: i64) -> Result<()> {
    let today = crate::today();
    if let Some(company_id) = person.company_id {
        for other in lead_store::leads_at_company(tx, company_id)? {
            if other.status == Status::Ready && other.id != lead_id {
                let next = rules::change(&other, Status::NotReady, &Detail::None, None, today)?;
                lead_store::update_lead(tx, &next)?;
                log_move(tx, &other, today)?;
            }
        }
    }
    if busy_colleague(tx, person.company_id, lead_id)?.is_some() {
        return Err(Error::new(
            Kind::Failure,
            "company_busy",
            "Another lead at this company is already active in this profile.",
        ));
    }
    Ok(())
}

/// Reverses the newest thing a person did in this profile and says what it was.
pub fn undo(s: &mut Store, profile: i64) -> Result<String> {
    undo_newest(s, profile, None)
}

/// The same for one lead. An agent can change other leads between a person's action and their Undo.
pub fn undo_lead(s: &mut Store, profile: i64, lead_id: i64) -> Result<String> {
    undo_newest(s, profile, Some(lead_id))
}

fn undo_newest(s: &mut Store, profile: i64, only: Option<i64>) -> Result<String> {
    s.write(|tx| {
        let mut events = lead_store::events(tx, profile)?;
        events.retain(|event| !event.undone);
        if let Some(lead_id) = only {
            let person = Some(lead_or_err(tx, lead_id)?.person_id);
            // An opt-out or a bounce belongs to the person, and still stops the undo.
            events.retain(|event| {
                event.lead_id == Some(lead_id)
                    || (event.person_id == person && locked_what(event).is_some())
            });
        }
        events.sort_by_key(|event| std::cmp::Reverse(event.id));
        let event = events
            .into_iter()
            .find(|event| event.before_json.is_some() || locked_what(event).is_some())
            .ok_or_else(|| Error::new(Kind::Failure, "not_found", "There is nothing to undo."))?;
        if let Some(what) = locked_what(&event) {
            let who = person_name(tx, &event, None)?;
            return Err(refuse(&with_who(what, &who)));
        }
        let value: Value = event.before_json.clone().ok_or_else(|| {
            Error::new(
                Kind::Failure,
                "storage",
                "The saved change could not be read.",
            )
        })?;
        let before: Before = serde_json::from_value(value)?;
        let answer = undo_what(tx, &event, Some(&before))?;
        let lead_id = before
            .lead
            .as_ref()
            .map(|lead| lead.id)
            .or(event.lead_id)
            .or_else(|| before.message.as_ref().map(|message| message.lead_id));
        if let Some(lead) = &before.lead {
            // An opt-out in another profile also closes this lead, so it must not come back.
            let person = person_or_err(tx, lead.person_id)?;
            let routes = contact_store::routes(tx, person.id)?;
            if ready_suppressed(tx, &person, &routes)? {
                return Err(refuse(&with_who(
                    "for someone on the do-not-contact list",
                    &person.name,
                )));
            }
            let current = lead_or_err(tx, lead.id)?;
            if is_active(lead.status) && !is_active(current.status) {
                take_company_back(tx, &person, lead.id)?;
            }
            save_lead(tx, &current, lead, crate::today())?;
        }
        match &before.message {
            Some(message) => {
                if messages::message(tx, message.id)?.is_some() {
                    messages::update_message(tx, message)?;
                } else {
                    tx.execute(
                        "INSERT INTO messages(id, lead_id, kind, body, fact_text, created_at,
                         sent_at, sent_body, subject) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![
                            message.id,
                            message.lead_id,
                            message.kind,
                            message.body,
                            message.fact_text,
                            message.created_at,
                            message.sent_at,
                            message.sent_body,
                            message.subject,
                        ],
                    )?;
                }
            }
            None => {
                if let Some(lead_id) = lead_id
                    && let Some(draft) = messages::draft(tx, lead_id)?
                {
                    messages::delete_message(tx, draft.id)?;
                }
            }
        }
        lead_store::mark_undone(tx, event.id)?;
        Ok(answer)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use crate::service;
    use jiff::civil::{Date, date};

    const TODAY: Date = date(2027, 1, 12);

    fn setup() -> (tempfile::TempDir, Store, i64, i64, i64, i64) {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        let profile = service::create_profile(
            &mut s,
            NewProfile {
                name: "A".into(),
                kind: ProfileKind::Agency,
                sender_name: "Alex Sample".into(),
                signature: "Alex Sample".into(),
                postal_address: "1 Sample Street, Dublin, Ireland".into(),
                weekly_target: None,
                calendar_url: None,
            },
        )
        .unwrap()
        .id;
        let bet = service::create_bet(
            &mut s,
            profile,
            NewBet {
                title: "Orders".into(),
                countries: vec!["Ireland".into()],
                ..NewBet::default()
            },
        )
        .unwrap()
        .campaign_id;
        service::approve_budget(&mut s, bet, 1_000_000, "dashboard").unwrap();
        service::set_bet_state(&mut s, bet, CampaignState::Running).unwrap();
        let email = "ines@kestrelfoods.example";
        let person = service::add_contact(
            &mut s,
            profile,
            NewContact {
                name: "Ines Fabre".into(),
                role: "Operations Director".into(),
                city: "Dublin".into(),
                country: "Ireland".into(),
                company: "Kestrel Foods".into(),
                domain: Some("kestrelfoods.example".into()),
                industry: String::new(),
                size: String::new(),
                routes: vec![NewRoute {
                    kind: RouteKind::Email,
                    value: email.into(),
                    checked: Some((CheckResult::Valid, date(2027, 1, 11))),
                    consent_source: Some("Asked us to write".into()),
                    consent_on: Some(date(2027, 1, 10)),
                }],
                signals: vec![],
                source_label: "Directory".into(),
                source_url: "https://directory.example/team".into(),
                found_on: date(2027, 1, 8),
            },
        )
        .unwrap()
        .row
        .person_id;
        let lead = service::use_in_bet(&mut s, person, bet, TODAY)
            .unwrap()
            .lead_id;
        service::set_fit(&mut s, lead, Fit::Yes, "Fit", "", "").unwrap();
        (dir, s, profile, person, lead, bet)
    }

    #[test]
    fn undo_restores_the_newest_person_action_and_names_it() {
        let (_dir, mut s, profile, _person, lead, _bet) = setup();
        service::change_status(
            &mut s,
            lead,
            Status::Closed,
            Detail::Won {
                minor: 1_000_000,
                currency: "USD".into(),
            },
            TODAY,
        )
        .unwrap();
        let answer = service::undo(&mut s, profile).unwrap();
        assert_eq!(answer, "Closed as won: Ines Fabre");
    }

    #[test]
    fn undo_for_one_lead_leaves_a_newer_change_to_another_lead() {
        let (_dir, mut s, profile, _person, lead, bet) = setup();
        service::save_message(&mut s, lead, "Mine.", "").unwrap();
        let other = NewContact {
            name: "Tom Okafor".into(),
            company: "Alder Supply".into(),
            country: "Ireland".into(),
            role: String::new(),
            city: String::new(),
            domain: None,
            industry: String::new(),
            size: String::new(),
            routes: vec![],
            signals: vec![],
            source_label: "Directory".into(),
            source_url: "https://directory.example/team".into(),
            found_on: TODAY,
        };
        let other = service::add_contact(&mut s, profile, other).unwrap();
        let other = service::use_in_bet(&mut s, other.row.person_id, bet, TODAY)
            .unwrap()
            .lead_id;
        service::save_message(&mut s, other, "From the agent.", "").unwrap();

        service::undo_lead(&mut s, profile, lead).unwrap();
        assert!(messages::draft(s.read(), lead).unwrap().is_none());
        assert!(messages::draft(s.read(), other).unwrap().is_some());

        // An opt-out belongs to the person, and still stops it.
        service::save_message(&mut s, lead, "Mine.", "").unwrap();
        let person = lead_store::lead(s.read(), lead).unwrap().unwrap().person_id;
        service::opt_out(&mut s, person, TODAY).unwrap();
        assert!(service::undo_lead(&mut s, profile, lead).is_err());
    }

    #[test]
    fn an_opt_out_in_another_profile_keeps_the_lead_closed() {
        let (_dir, mut s, profile, _person, lead, _bet) = setup();
        service::save_message(&mut s, lead, "Hi, a question.", "").unwrap();
        s.write(|tx| {
            crate::store::suppression::add(tx, "kestrelfoods.example", "optout")?;
            tx.execute("UPDATE leads SET status='closed'", [])?;
            Ok(())
        })
        .unwrap();
        let error = service::undo(&mut s, profile).unwrap_err();
        assert_eq!(error.code, "usage");
        assert_eq!(
            lead_store::lead(s.read(), lead).unwrap().unwrap().status,
            Status::Closed
        );
    }
}
