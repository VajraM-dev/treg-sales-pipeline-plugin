//! Reads and writes leads and events.

use jiff::civil::Date;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::Result;
use crate::model::{Event, EventKind, Lead};
use crate::store::{decode_json, json};

const LEAD_COLUMNS: &str = "id, campaign_id, person_id, status, status_since, fit, fit_reason, \
    why_person, guess, next_step, due_on, skip_until, snoozed_from, sent_count, close_reason, \
    deal_minor, deal_currency";
const LEAD_SELECT: &str = "l.id, l.campaign_id, l.person_id, l.status, l.status_since, l.fit, \
    l.fit_reason, l.why_person, l.guess, l.next_step, l.due_on, l.skip_until, l.snoozed_from, \
    l.sent_count, l.close_reason, l.deal_minor, l.deal_currency";
const EVENT_COLUMNS: &str =
    "id, profile_id, person_id, lead_id, kind, text, at, before_json, undone";

fn read_lead(row: &Row) -> rusqlite::Result<Lead> {
    Ok(Lead {
        id: row.get(0)?,
        campaign_id: row.get(1)?,
        person_id: row.get(2)?,
        status: row.get(3)?,
        status_since: row.get(4)?,
        fit: row.get(5)?,
        fit_reason: row.get(6)?,
        why_person: row.get(7)?,
        guess: row.get(8)?,
        next_step: row.get(9)?,
        due_on: row.get(10)?,
        skip_until: row.get(11)?,
        snoozed_from: row.get(12)?,
        sent_count: row.get::<_, i64>(13)? as u32,
        close_reason: row.get(14)?,
        deal_minor: row.get(15)?,
        deal_currency: row.get(16)?,
    })
}

fn read_event(row: &Row) -> rusqlite::Result<Event> {
    let before: Option<String> = row.get(7)?;
    let before_json = match before {
        Some(text) => Some(decode_json(&text)?),
        None => None,
    };
    Ok(Event {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        person_id: row.get(2)?,
        lead_id: row.get(3)?,
        kind: row.get(4)?,
        text: row.get(5)?,
        at: row.get(6)?,
        before_json,
        undone: row.get::<_, i64>(8)? != 0,
    })
}

pub fn leads(conn: &Connection, profile_id: i64) -> Result<Vec<Lead>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {LEAD_SELECT} FROM leads l JOIN campaigns c ON c.id = l.campaign_id
         WHERE c.profile_id = ?1 ORDER BY l.id"
    ))?;
    let rows = stmt.query_map([profile_id], read_lead)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn leads_in_campaign(conn: &Connection, campaign_id: i64) -> Result<Vec<Lead>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {LEAD_COLUMNS} FROM leads WHERE campaign_id = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([campaign_id], read_lead)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn leads_for_person(conn: &Connection, person_id: i64) -> Result<Vec<Lead>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {LEAD_COLUMNS} FROM leads WHERE person_id = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([person_id], read_lead)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn leads_at_company(conn: &Connection, company_id: i64) -> Result<Vec<Lead>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {LEAD_SELECT} FROM leads l JOIN people p ON p.id = l.person_id
         WHERE p.company_id = ?1 ORDER BY l.id"
    ))?;
    let rows = stmt.query_map([company_id], read_lead)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn lead(conn: &Connection, id: i64) -> Result<Option<Lead>> {
    Ok(conn
        .query_row(
            &format!("SELECT {LEAD_COLUMNS} FROM leads WHERE id = ?1"),
            [id],
            read_lead,
        )
        .optional()?)
}

pub fn lead_for(conn: &Connection, campaign_id: i64, person_id: i64) -> Result<Option<Lead>> {
    Ok(conn
        .query_row(
            &format!("SELECT {LEAD_COLUMNS} FROM leads WHERE campaign_id = ?1 AND person_id = ?2"),
            params![campaign_id, person_id],
            read_lead,
        )
        .optional()?)
}

pub fn insert_lead(tx: &Transaction, lead: &Lead) -> Result<i64> {
    tx.execute(
        "INSERT INTO leads(campaign_id, person_id, status, status_since, fit, fit_reason,
         why_person, guess, next_step, due_on, skip_until, snoozed_from, sent_count,
         close_reason, deal_minor, deal_currency)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            lead.campaign_id,
            lead.person_id,
            lead.status,
            lead.status_since,
            lead.fit,
            lead.fit_reason,
            lead.why_person,
            lead.guess,
            lead.next_step,
            lead.due_on,
            lead.skip_until,
            lead.snoozed_from,
            lead.sent_count as i64,
            lead.close_reason,
            lead.deal_minor,
            lead.deal_currency,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn update_lead(tx: &Transaction, lead: &Lead) -> Result<()> {
    tx.execute(
        "UPDATE leads SET campaign_id = ?1, person_id = ?2, status = ?3, status_since = ?4,
         fit = ?5, fit_reason = ?6, why_person = ?7, guess = ?8, next_step = ?9, due_on = ?10,
         skip_until = ?11, snoozed_from = ?12, sent_count = ?13, close_reason = ?14,
         deal_minor = ?15, deal_currency = ?16 WHERE id = ?17",
        params![
            lead.campaign_id,
            lead.person_id,
            lead.status,
            lead.status_since,
            lead.fit,
            lead.fit_reason,
            lead.why_person,
            lead.guess,
            lead.next_step,
            lead.due_on,
            lead.skip_until,
            lead.snoozed_from,
            lead.sent_count as i64,
            lead.close_reason,
            lead.deal_minor,
            lead.deal_currency,
            lead.id,
        ],
    )?;
    Ok(())
}

pub fn events(conn: &Connection, profile_id: i64) -> Result<Vec<Event>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {EVENT_COLUMNS} FROM events WHERE profile_id = ?1 ORDER BY at DESC, id DESC"
    ))?;
    let rows = stmt.query_map([profile_id], read_event)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// How many events of one kind count from one day up to, but not including, another.
pub fn count_events(
    conn: &Connection,
    profile_id: i64,
    kind: EventKind,
    from: Date,
    before: Date,
) -> Result<u32> {
    Ok(conn.query_row(
        "SELECT count(*) FROM events WHERE kind = ?1 AND at >= ?2 AND at < ?3
         AND profile_id = ?4 AND undone = 0",
        params![kind, from, before, profile_id],
        |r| r.get(0),
    )?)
}

pub fn events_for_person(conn: &Connection, person_id: i64) -> Result<Vec<Event>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {EVENT_COLUMNS} FROM events WHERE person_id = ?1 ORDER BY at DESC, id DESC"
    ))?;
    let rows = stmt.query_map([person_id], read_event)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn events_for_lead(conn: &Connection, lead_id: i64) -> Result<Vec<Event>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {EVENT_COLUMNS} FROM events WHERE lead_id = ?1 ORDER BY at DESC, id DESC"
    ))?;
    let rows = stmt.query_map([lead_id], read_event)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn event(conn: &Connection, id: i64) -> Result<Option<Event>> {
    Ok(conn
        .query_row(
            &format!("SELECT {EVENT_COLUMNS} FROM events WHERE id = ?1"),
            [id],
            read_event,
        )
        .optional()?)
}

pub fn insert_event(tx: &Transaction, event: &Event) -> Result<i64> {
    let before = match &event.before_json {
        Some(value) => Some(json(value)?),
        None => None,
    };
    tx.execute(
        "INSERT INTO events(profile_id, person_id, lead_id, kind, text, at, before_json, undone)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            event.profile_id,
            event.person_id,
            event.lead_id,
            event.kind,
            event.text,
            event.at,
            before,
            event.undone as i64,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn mark_undone(tx: &Transaction, id: i64) -> Result<()> {
    tx.execute("UPDATE events SET undone = 1 WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Campaign, CampaignKind, CampaignState, Fit, Person, Profile, ProfileKind, Status,
    };
    use crate::store::Store;
    use crate::store::contacts::insert_person;
    use crate::store::profiles::{insert_campaign, insert_profile};
    use jiff::Timestamp;
    use jiff::civil::date;
    use serde_json::json as value;

    #[test]
    fn leads_and_events_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let (lead_id, event_id) = {
            let mut s = Store::open(&path).unwrap();
            s.write(|tx| {
                let profile_id = insert_profile(
                    tx,
                    &Profile {
                        id: 0,
                        name: "Studio".into(),
                        kind: ProfileKind::Agency,
                        sender_name: String::new(),
                        signature: String::new(),
                        postal_address: String::new(),
                        weekly_target: 20,
                        calendar_url: None,
                        is_current: true,
                    },
                )?;
                let campaign_id = insert_campaign(
                    tx,
                    &Campaign {
                        id: 0,
                        profile_id,
                        kind: CampaignKind::Bet,
                        title: "Orders".into(),
                        state: CampaignState::Suggested,
                        segment: String::new(),
                        problem: String::new(),
                        buyer: String::new(),
                        offer: String::new(),
                        proof: String::new(),
                        countries: Vec::new(),
                        evidence: String::new(),
                        created_at: Timestamp::now(),
                    },
                )?;
                let person_id = insert_person(
                    tx,
                    &Person {
                        id: 0,
                        profile_id,
                        company_id: None,
                        name: "Ines Fabre".into(),
                        role: String::new(),
                        city: String::new(),
                        country: String::new(),
                        source_label: "Team page".into(),
                        source_url: "https://example.com/team".into(),
                        found_on: date(2027, 1, 6),
                    },
                )?;
                let lead_id = insert_lead(
                    tx,
                    &Lead {
                        id: 0,
                        campaign_id,
                        person_id,
                        status: Status::NotReady,
                        status_since: date(2027, 1, 6),
                        fit: Fit::Maybe,
                        fit_reason: "Hiring order clerks".into(),
                        why_person: String::new(),
                        guess: String::new(),
                        next_step: String::new(),
                        due_on: None,
                        skip_until: None,
                        snoozed_from: None,
                        sent_count: 0,
                        close_reason: None,
                        deal_minor: None,
                        deal_currency: None,
                    },
                )?;
                let event_id = insert_event(
                    tx,
                    &Event {
                        id: 0,
                        profile_id,
                        person_id: Some(person_id),
                        lead_id: Some(lead_id),
                        kind: EventKind::Found,
                        text: "Found on the team page.".into(),
                        at: Timestamp::now(),
                        before_json: Some(value!({"status": "not_ready"})),
                        undone: false,
                    },
                )?;
                Ok((lead_id, event_id))
            })
            .unwrap()
        };
        let s = Store::open(&path).unwrap();
        let lead = lead(s.read(), lead_id).unwrap().unwrap();
        assert_eq!(lead.fit, Fit::Maybe);
        assert_eq!(lead.status, Status::NotReady);
        assert_eq!(
            lead_for(s.read(), lead.campaign_id, lead.person_id)
                .unwrap()
                .unwrap()
                .id,
            lead_id
        );
        let event = event(s.read(), event_id).unwrap().unwrap();
        assert_eq!(event.before_json, Some(value!({"status": "not_ready"})));
        assert_eq!(
            events_for_person(s.read(), lead.person_id).unwrap().len(),
            1
        );
        assert_eq!(events(s.read(), event.profile_id).unwrap().len(), 1);
    }

    #[test]
    fn marking_an_event_undone_changes_only_the_flag() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let (event_id, before) = {
            let mut s = Store::open(&path).unwrap();
            let id = s
                .write(|tx| {
                    let profile_id = insert_profile(
                        tx,
                        &Profile {
                            id: 0,
                            name: "Studio".into(),
                            kind: ProfileKind::Agency,
                            sender_name: String::new(),
                            signature: String::new(),
                            postal_address: String::new(),
                            weekly_target: 20,
                            calendar_url: None,
                            is_current: true,
                        },
                    )?;
                    let event_id = insert_event(
                        tx,
                        &Event {
                            id: 0,
                            profile_id,
                            person_id: None,
                            lead_id: None,
                            kind: EventKind::Found,
                            text: "Found on the team page.".into(),
                            at: Timestamp::now(),
                            before_json: Some(value!({"status": "not_ready"})),
                            undone: false,
                        },
                    )?;
                    Ok(event_id)
                })
                .unwrap();
            (id, event(s.read(), id).unwrap().unwrap())
        };
        let mut s = Store::open(&path).unwrap();
        s.write(|tx| mark_undone(tx, event_id)).unwrap();
        let after = event(s.read(), event_id).unwrap().unwrap();
        assert!(after.undone);
        assert_eq!(after.id, before.id);
        assert_eq!(after.profile_id, before.profile_id);
        assert_eq!(after.person_id, before.person_id);
        assert_eq!(after.lead_id, before.lead_id);
        assert_eq!(after.kind, before.kind);
        assert_eq!(after.text, before.text);
        assert_eq!(after.at, before.at);
        assert_eq!(after.before_json, before.before_json);
    }
}
