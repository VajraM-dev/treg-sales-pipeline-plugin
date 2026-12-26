use std::collections::BTreeSet;

use rusqlite::{Connection, params};
use serde_json::Value;

use crate::Result;
use crate::error::{Error, Kind};
use crate::model::{Event, EventKind, RouteKind};
use crate::store::{
    Store, contacts as contact_store, leads as lead_store, messages, profiles as profile_store,
};

use super::{Before, history_item};

fn is_block_event(event: &Event) -> bool {
    event.kind == EventKind::OptOut
        || (event.kind == EventKind::Status && event.text == "Opted out")
        || (event.kind == EventKind::Note && event.text.starts_with("Email bounced:"))
}

fn person_block_values(conn: &Connection, person_id: i64) -> Result<BTreeSet<String>> {
    let mut values = BTreeSet::new();
    let Some(person) = contact_store::person(conn, person_id)? else {
        return Ok(values);
    };
    for route in contact_store::routes(conn, person_id)? {
        if route.kind == RouteKind::Email {
            let value = route.value.trim().to_lowercase();
            if !value.is_empty() {
                values.insert(value);
            }
        }
    }
    if let Some(company_id) = person.company_id
        && let Some(company) = contact_store::company(conn, company_id)?
        && let Some(domain) = company.domain
    {
        let domain = domain.trim().to_lowercase();
        if !domain.is_empty() && !crate::rules::is_shared_domain(&domain) {
            values.insert(domain);
        }
    }
    Ok(values)
}

fn block_blocks(
    conn: &Connection,
    block: &Event,
    person_id: i64,
    values: &BTreeSet<String>,
) -> Result<bool> {
    match block.kind {
        EventKind::OptOut => {
            if block.person_id == Some(person_id) {
                return Ok(true);
            }
            if let Some(blocker) = block.person_id {
                let blocker_values = person_block_values(conn, blocker)?;
                if !blocker_values.is_disjoint(values) {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        EventKind::Status if block.text == "Opted out" => Ok(block.person_id == Some(person_id)),
        EventKind::Note if block.text.starts_with("Email bounced:") => {
            if block.person_id == Some(person_id) {
                return Ok(true);
            }
            let address = block
                .text
                .trim_start_matches("Email bounced:")
                .trim()
                .to_lowercase();
            Ok(!address.is_empty() && values.contains(&address))
        }
        _ => Ok(false),
    }
}

/// Reverses the newest change that can be undone and says what it was.
pub fn undo(s: &mut Store, profile: i64) -> Result<String> {
    s.write(|tx| {
        let mut candidates: Vec<Event> = lead_store::events(tx, profile)?
            .into_iter()
            .filter(|event| !event.undone && event.before_json.is_some())
            .collect();
        candidates.sort_by_key(|event| std::cmp::Reverse(event.id));
        let mut all_events = Vec::new();
        for profile_row in profile_store::profiles(tx)? {
            all_events.extend(lead_store::events(tx, profile_row.id)?);
        }
        let block_events: Vec<&Event> = all_events
            .iter()
            .filter(|event| !event.undone && is_block_event(event))
            .collect();
        let mut chosen = None;
        for event in candidates {
            let person_id = match event.person_id {
                Some(id) => Some(id),
                None => match event.lead_id {
                    Some(lead_id) => lead_store::lead(tx, lead_id)?.map(|lead| lead.person_id),
                    None => None,
                },
            };
            let mut blocked = false;
            if let Some(person_id) = person_id {
                let values = person_block_values(tx, person_id)?;
                for block in &block_events {
                    if block.id > event.id && block_blocks(tx, block, person_id, &values)? {
                        blocked = true;
                        break;
                    }
                }
            }
            if !blocked {
                chosen = Some(event);
                break;
            }
        }
        let event = chosen
            .ok_or_else(|| Error::new(Kind::Failure, "not_found", "There is nothing to undo."))?;
        let value: Value = event.before_json.clone().ok_or_else(|| {
            Error::new(
                Kind::Failure,
                "storage",
                "The saved change could not be read.",
            )
        })?;
        let before: Before = serde_json::from_value(value)?;
        let lead_id = before
            .lead
            .as_ref()
            .map(|lead| lead.id)
            .or(event.lead_id)
            .or_else(|| before.message.as_ref().map(|message| message.lead_id));
        if let Some(lead) = &before.lead {
            lead_store::update_lead(tx, lead)?;
        }
        match &before.message {
            Some(message) => {
                if messages::message(tx, message.id)?.is_some() {
                    messages::update_message(tx, message)?;
                } else {
                    tx.execute(
                        "INSERT INTO messages(id, lead_id, kind, body, fact_text, created_at,
                         sent_at, sent_body) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![
                            message.id,
                            message.lead_id,
                            message.kind,
                            message.body,
                            message.fact_text,
                            message.created_at,
                            message.sent_at,
                            message.sent_body,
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
        Ok(history_item(tx, &event, None)?.title)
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
    fn undo_skips_events_before_a_later_opt_out_or_bounce() {
        let (_dir, mut s, profile, person, lead, _bet) = setup();
        let view = service::save_message(&mut s, lead, "Hi, a question.", "").unwrap();
        assert_eq!(view.status, Status::Ready);
        service::opt_out(&mut s, person, TODAY).unwrap();
        let error = service::undo(&mut s, profile).unwrap_err();
        assert_eq!(error.message, "There is nothing to undo.");
        assert_eq!(
            lead_store::lead(s.read(), lead).unwrap().unwrap().status,
            Status::Closed
        );

        let (_dir, mut s, profile, person, lead, _bet) = setup();
        let view = service::save_message(&mut s, lead, "Hi, a question.", "").unwrap();
        assert_eq!(view.status, Status::Ready);
        service::mark_bounced(&mut s, person, "ines@kestrelfoods.example", TODAY).unwrap();
        assert_eq!(
            lead_store::lead(s.read(), lead).unwrap().unwrap().status,
            Status::NotReady
        );
        let error = service::undo(&mut s, profile).unwrap_err();
        assert_eq!(error.message, "There is nothing to undo.");
        assert_eq!(
            lead_store::lead(s.read(), lead).unwrap().unwrap().status,
            Status::NotReady
        );
    }
}
