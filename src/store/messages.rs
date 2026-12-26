//! Reads and writes messages.

use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use jiff::civil::Date;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::Result;
use crate::model::Message;

const MESSAGE_COLUMNS: &str = "id, lead_id, kind, body, fact_text, created_at, sent_at, sent_body, \
    subject";

fn read_message(row: &Row) -> rusqlite::Result<Message> {
    Ok(Message {
        id: row.get(0)?,
        lead_id: row.get(1)?,
        kind: row.get(2)?,
        body: row.get(3)?,
        fact_text: row.get(4)?,
        created_at: row.get(5)?,
        sent_at: row.get(6)?,
        sent_body: row.get(7)?,
        subject: row.get(8)?,
    })
}

pub fn messages(conn: &Connection, lead_id: i64) -> Result<Vec<Message>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {MESSAGE_COLUMNS} FROM messages WHERE lead_id = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([lead_id], read_message)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The leads in a profile that have a draft.
pub fn drafted_leads(conn: &Connection, profile_id: i64) -> Result<HashSet<i64>> {
    let mut stmt = conn.prepare(
        "SELECT m.lead_id FROM messages m JOIN leads l ON l.id = m.lead_id
         JOIN campaigns c ON c.id = l.campaign_id WHERE m.sent_at IS NULL AND c.profile_id = ?1",
    )?;
    let rows = stmt.query_map([profile_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// When each person in a profile was last sent a message.
pub fn last_sent(conn: &Connection, profile_id: i64) -> Result<HashMap<i64, Timestamp>> {
    let mut stmt = conn.prepare(
        "SELECT l.person_id, max(m.sent_at) FROM messages m JOIN leads l ON l.id = m.lead_id
         JOIN campaigns c ON c.id = l.campaign_id
         WHERE m.sent_at IS NOT NULL AND c.profile_id = ?1 GROUP BY l.person_id",
    )?;
    let rows = stmt.query_map([profile_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// How many first messages were sent on one day.
pub fn first_sent_on(conn: &Connection, profile_id: i64, day: Date) -> Result<u32> {
    Ok(conn.query_row(
        "SELECT count(*) FROM messages m JOIN leads l ON l.id = m.lead_id
         JOIN campaigns c ON c.id = l.campaign_id
         WHERE m.kind = 'first' AND substr(m.sent_at, 1, 10) = ?2 AND c.profile_id = ?1",
        params![profile_id, day],
        |r| r.get(0),
    )?)
}

pub fn message(conn: &Connection, id: i64) -> Result<Option<Message>> {
    Ok(conn
        .query_row(
            &format!("SELECT {MESSAGE_COLUMNS} FROM messages WHERE id = ?1"),
            [id],
            read_message,
        )
        .optional()?)
}

pub fn draft(conn: &Connection, lead_id: i64) -> Result<Option<Message>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {MESSAGE_COLUMNS} FROM messages
                 WHERE lead_id = ?1 AND sent_at IS NULL ORDER BY id DESC LIMIT 1"
            ),
            [lead_id],
            read_message,
        )
        .optional()?)
}

pub fn insert_message(tx: &Transaction, message: &Message) -> Result<i64> {
    tx.execute(
        "INSERT INTO messages(lead_id, kind, body, fact_text, created_at, sent_at, sent_body,
         subject) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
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
    Ok(tx.last_insert_rowid())
}

pub fn update_message(tx: &Transaction, message: &Message) -> Result<()> {
    tx.execute(
        "UPDATE messages SET lead_id = ?1, kind = ?2, body = ?3, fact_text = ?4,
         created_at = ?5, sent_at = ?6, sent_body = ?7, subject = ?8 WHERE id = ?9",
        params![
            message.lead_id,
            message.kind,
            message.body,
            message.fact_text,
            message.created_at,
            message.sent_at,
            message.sent_body,
            message.subject,
            message.id,
        ],
    )?;
    Ok(())
}

pub fn delete_message(tx: &Transaction, id: i64) -> Result<()> {
    tx.execute("DELETE FROM messages WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Campaign, CampaignKind, CampaignState, Fit, Lead, MessageKind, Person, Profile,
        ProfileKind, Status,
    };
    use crate::store::Store;
    use crate::store::contacts::insert_person;
    use crate::store::leads::insert_lead;
    use crate::store::profiles::{insert_campaign, insert_profile};
    use jiff::civil::date;

    #[test]
    fn messages_survive_reopening_and_keep_one_draft() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let message_id = {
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
                        fit_reason: String::new(),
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
                insert_message(
                    tx,
                    &Message {
                        id: 0,
                        lead_id,
                        kind: MessageKind::First,
                        body: "Hi Ines, is the second site open?".into(),
                        fact_text: "second site".into(),
                        created_at: Timestamp::now(),
                        sent_at: None,
                        sent_body: None,
                        subject: "Orders".into(),
                    },
                )
            })
            .unwrap()
        };
        let mut s = Store::open(&path).unwrap();
        let draft_message = draft(s.read(), 1).unwrap().unwrap();
        assert_eq!(draft_message.id, message_id);
        let mut sent = draft_message;
        sent.sent_at = Some(Timestamp::now());
        sent.sent_body = Some(sent.body.clone());
        s.write(|tx| update_message(tx, &sent)).unwrap();
        assert!(draft(s.read(), 1).unwrap().is_none());
        assert_eq!(messages(s.read(), 1).unwrap().len(), 1);
    }
}
