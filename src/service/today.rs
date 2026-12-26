use std::collections::HashMap;

use jiff::civil::Date;

use crate::Result;
use crate::model::*;
use crate::rules::{self, CountryRules};
use crate::store::{
    Store, contacts as contact_store, leads as lead_store, messages, profiles as profile_store,
};

use super::{
    Blocked, LeadData, display_next_step, is_active, profile_or_err, record_event_at, save_lead,
    shown_missing, timestamp_for_date, view_lead_for,
};

pub fn today(s: &mut Store, profile: i64, today: Date) -> Result<TodayView> {
    let needs_sweep = {
        let conn = s.read();
        profile_or_err(conn, profile)?;
        lead_store::leads(conn, profile)?
            .iter()
            .any(|lead| rules::sweep(lead, today).is_some())
    };
    if needs_sweep {
        s.write(|tx| {
            for lead in lead_store::leads(tx, profile)? {
                if let Some(next) = rules::sweep(&lead, today) {
                    let text = if next.status == Status::Closed {
                        next.close_reason
                            .clone()
                            .unwrap_or_else(|| "No response".into())
                    } else {
                        "Back from snooze".into()
                    };
                    save_lead(tx, &lead, &next, today)?;
                    record_event_at(
                        tx,
                        timestamp_for_date(today),
                        profile,
                        Some(lead.person_id),
                        Some(lead.id),
                        EventKind::Status,
                        &text,
                        None,
                    )?;
                }
            }
            Ok(())
        })?;
    }
    let conn = s.read();
    let profile_row = profile_or_err(conn, profile)?;
    let mut replies = Vec::new();
    let mut followups = Vec::new();
    let mut ready = Vec::new();
    for lead in lead_store::leads(conn, profile)? {
        if lead.fit == Fit::No || lead.skip_until.is_some_and(|until| until > today) {
            continue;
        }
        match lead.status {
            Status::Replied => replies.push(lead),
            Status::Waiting
                if lead.sent_count < 3 && lead.due_on.is_some_and(|due| due <= today) =>
            {
                followups.push(lead);
            }
            Status::Ready => ready.push(lead),
            _ => {}
        }
    }
    replies.sort_by_key(|lead| lead.id);
    followups.sort_by(|a, b| a.due_on.cmp(&b.due_on).then(a.id.cmp(&b.id)));
    let mut ready_scored = Vec::new();
    for lead in ready {
        let person = contact_store::person(conn, lead.person_id)?;
        let signals = match person.and_then(|p| p.company_id) {
            Some(company_id) => contact_store::signals(conn, company_id)?,
            None => Vec::new(),
        };
        let reason_now = rules::has_reason_now(&signals, today);
        let newest = signals.first().map(|signal| signal.dated_on);
        let fit_rank = match lead.fit {
            Fit::Yes => 0u8,
            Fit::Maybe => 1,
            Fit::No => 2,
        };
        ready_scored.push((lead, reason_now, fit_rank, newest));
    }
    ready_scored.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then(a.2.cmp(&b.2))
            .then_with(|| b.3.cmp(&a.3))
            .then_with(|| a.0.id.cmp(&b.0.id))
    });
    let data = LeadData::load(conn, profile)?;
    let mut reply_views = Vec::new();
    for lead in &replies {
        reply_views.push(view_lead_for(conn, lead, today, &data)?);
    }
    let mut followup_views = Vec::new();
    for lead in &followups {
        followup_views.push(view_lead_for(conn, lead, today, &data)?);
    }
    let mut first_views = Vec::new();
    for (lead, _, _, _) in &ready_scored {
        first_views.push(view_lead_for(conn, lead, today, &data)?);
    }
    Ok(TodayView {
        date: today,
        replies: reply_views,
        followups: followup_views,
        first_messages: first_views,
        suggested_today: profile_row
            .weekly_target
            .div_ceil(5)
            .saturating_sub(messages::first_sent_on(conn, profile, today)?),
    })
}

/// Reads each table once, because it shows every lead.
pub fn board(s: &mut Store, profile: i64) -> Result<BoardView> {
    let conn = s.read();
    let profile = profile_or_err(conn, profile)?;
    let today = crate::today();
    let rules = CountryRules::shipped();
    let bets: HashMap<i64, String> = profile_store::campaigns(conn, profile.id)?
        .into_iter()
        .map(|bet| (bet.id, bet.title))
        .collect();
    let people: HashMap<i64, Person> = contact_store::people(conn, profile.id)?
        .into_iter()
        .map(|person| (person.id, person))
        .collect();
    let companies: HashMap<i64, Company> = contact_store::companies(conn, profile.id)?
        .into_iter()
        .map(|company| (company.id, company))
        .collect();
    let routes = contact_store::routes_by_person(conn, profile.id)?;
    let drafted = messages::drafted_leads(conn, profile.id)?;
    let leads = lead_store::leads(conn, profile.id)?;
    let mut active: HashMap<i64, &str> = HashMap::new();
    for lead in leads.iter().filter(|lead| is_active(lead.status)) {
        if let Some(person) = people.get(&lead.person_id)
            && let Some(company_id) = person.company_id
        {
            active.entry(company_id).or_insert(&person.name);
        }
    }
    let blocked = Blocked::load(conn)?;
    let mut cards = Vec::new();
    for lead in &leads {
        let Some(person) = people.get(&lead.person_id) else {
            continue;
        };
        if lead.fit == Fit::No {
            continue;
        }
        let company = person.company_id.and_then(|id| companies.get(&id));
        let person_routes = routes.get(&person.id).map_or(&[][..], Vec::as_slice);
        cards.push(CardView {
            lead_id: lead.id,
            person_id: person.id,
            name: person.name.clone(),
            company: company
                .map(|company| company.name.clone())
                .unwrap_or_default(),
            city: person.city.clone(),
            bet: bets.get(&lead.campaign_id).cloned().unwrap_or_default(),
            status: lead.status,
            status_since: lead.status_since,
            next_step: display_next_step(lead, today),
            missing: shown_missing(
                lead,
                person,
                person_routes,
                drafted.contains(&lead.id),
                rules,
                &profile,
                person.company_id.and_then(|id| active.get(&id).copied()),
                lead.status == Status::NotReady
                    && blocked.person(person, person_routes, company)?,
            ),
            stale: lead.status == Status::Waiting
                && lead.due_on.is_none()
                && lead.next_step.trim().is_empty(),
        });
    }
    Ok(BoardView { cards })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        CampaignState, CheckResult, Fit, NewBet, NewContact, NewProfile, NewRoute, ProfileKind,
        RouteKind, Status,
    };
    use crate::service;
    use jiff::civil::date;

    const TODAY: Date = date(2027, 1, 12);

    #[test]
    fn a_sweep_is_not_undoable() {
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
                    value: "ines@kestrelfoods.example".into(),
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
        service::save_message(&mut s, lead, "Hi, a question.", "").unwrap();
        s.write(|tx| {
            tx.execute("DELETE FROM events WHERE before_json IS NOT NULL", [])?;
            tx.execute(
                "UPDATE leads SET status='waiting', sent_count=3, due_on='2027-01-01' WHERE id=?1",
                [lead],
            )?;
            Ok(())
        })
        .unwrap();

        service::today(&mut s, profile, TODAY).unwrap();
        let lead_row = crate::store::leads::lead(s.read(), lead).unwrap().unwrap();
        assert_eq!(lead_row.status, Status::Closed);
        let snapshots: i64 = s
            .read()
            .query_row(
                "SELECT count(*) FROM events WHERE before_json IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(snapshots, 0);
        let error = service::undo(&mut s, profile).unwrap_err();
        assert_eq!(
            error.message,
            "The last change was adding or changing a campaign, and it cannot be undone."
        );
        let lead_row = crate::store::leads::lead(s.read(), lead).unwrap().unwrap();
        assert_eq!(lead_row.status, Status::Closed);
    }
    #[test]
    fn only_fit_no_leaves_the_working_list_and_contacts_stays_not_a_fit() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        crate::demo::load(&mut s, TODAY).unwrap();
        let profile = crate::store::profiles::current_profile(s.read())
            .unwrap()
            .unwrap()
            .id;
        let before = service::today(&mut s, profile, TODAY).unwrap();
        let lead = before.replies[0].clone();
        assert!(
            service::board(&mut s, profile)
                .unwrap()
                .cards
                .iter()
                .any(|card| card.lead_id == lead.lead_id)
        );
        let view =
            service::set_fit(&mut s, lead.lead_id, Fit::No, "Sells to consumers", "", "").unwrap();
        assert_eq!(view.fit, Fit::No);
        let today = service::today(&mut s, profile, TODAY).unwrap();
        for leads in [&today.replies, &today.followups, &today.first_messages] {
            assert!(leads.iter().all(|item| item.lead_id != lead.lead_id));
        }
        let board = service::board(&mut s, profile).unwrap();
        assert!(board.cards.iter().all(|card| card.lead_id != lead.lead_id));
        let contact = service::contact(&mut s, lead.person_id).unwrap();
        assert_eq!(contact.row.state, crate::model::ContactState::NotAFit);
    }

    #[test]
    fn a_third_message_is_not_listed_in_today_on_its_closing_day() {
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
                    value: "ines@kestrelfoods.example".into(),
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
        service::change_status(&mut s, lead, Status::Waiting, Detail::None, TODAY).unwrap();
        s.write(|tx| {
            tx.execute(
                "UPDATE leads SET sent_count = 3, due_on = ?1 WHERE id = ?2",
                rusqlite::params![TODAY, lead],
            )?;
            Ok(())
        })
        .unwrap();
        let view = service::today(&mut s, profile, TODAY).unwrap();
        assert!(view.followups.iter().all(|item| item.lead_id != lead));
        s.write(|tx| {
            tx.execute("UPDATE leads SET sent_count = 2 WHERE id = ?1", [lead])?;
            Ok(())
        })
        .unwrap();
        let view = service::today(&mut s, profile, TODAY).unwrap();
        assert!(view.followups.iter().any(|item| item.lead_id == lead));
    }
}
