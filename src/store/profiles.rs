//! Reads and writes profiles, campaigns and opportunities.

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::Result;
use crate::model::{Campaign, Opportunity, Profile};
use crate::store::{decode_json, json};

const PROFILE_COLUMNS: &str = "id, name, kind, sender_name, signature, postal_address, \
    weekly_target, calendar_url, is_current";
const CAMPAIGN_COLUMNS: &str = "id, profile_id, kind, title, state, segment, problem, buyer, \
    offer, proof, countries, evidence, created_at";
const OPPORTUNITY_COLUMNS: &str = "id, profile_id, text, url, dated_on";

fn read_profile(row: &Row) -> rusqlite::Result<Profile> {
    Ok(Profile {
        id: row.get(0)?,
        name: row.get(1)?,
        kind: row.get(2)?,
        sender_name: row.get(3)?,
        signature: row.get(4)?,
        postal_address: row.get(5)?,
        weekly_target: row.get::<_, i64>(6)? as u32,
        calendar_url: row.get(7)?,
        is_current: row.get::<_, i64>(8)? != 0,
    })
}

fn read_campaign(row: &Row) -> rusqlite::Result<Campaign> {
    let countries: String = row.get(10)?;
    Ok(Campaign {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        kind: row.get(2)?,
        title: row.get(3)?,
        state: row.get(4)?,
        segment: row.get(5)?,
        problem: row.get(6)?,
        buyer: row.get(7)?,
        offer: row.get(8)?,
        proof: row.get(9)?,
        countries: decode_json(&countries)?,
        evidence: row.get(11)?,
        created_at: row.get(12)?,
    })
}

fn read_opportunity(row: &Row) -> rusqlite::Result<Opportunity> {
    Ok(Opportunity {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        text: row.get(2)?,
        url: row.get(3)?,
        dated_on: row.get(4)?,
    })
}

pub fn profiles(conn: &Connection) -> Result<Vec<Profile>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PROFILE_COLUMNS} FROM profiles ORDER BY id"
    ))?;
    let rows = stmt.query_map([], read_profile)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn profile(conn: &Connection, id: i64) -> Result<Option<Profile>> {
    Ok(conn
        .query_row(
            &format!("SELECT {PROFILE_COLUMNS} FROM profiles WHERE id = ?1"),
            [id],
            read_profile,
        )
        .optional()?)
}

pub fn profile_by_name(conn: &Connection, name: &str) -> Result<Option<Profile>> {
    Ok(conn
        .query_row(
            &format!("SELECT {PROFILE_COLUMNS} FROM profiles WHERE name = ?1"),
            [name],
            read_profile,
        )
        .optional()?)
}

pub fn current_profile(conn: &Connection) -> Result<Option<Profile>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {PROFILE_COLUMNS} FROM profiles WHERE is_current != 0 ORDER BY id LIMIT 1"
            ),
            [],
            read_profile,
        )
        .optional()?)
}

pub fn insert_profile(tx: &Transaction, profile: &Profile) -> Result<i64> {
    tx.execute(
        "INSERT INTO profiles(name, kind, sender_name, signature, postal_address,
         weekly_target, calendar_url, is_current) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            profile.name,
            profile.kind,
            profile.sender_name,
            profile.signature,
            profile.postal_address,
            profile.weekly_target as i64,
            profile.calendar_url,
            profile.is_current as i64,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn update_profile(tx: &Transaction, profile: &Profile) -> Result<()> {
    tx.execute(
        "UPDATE profiles SET name = ?1, kind = ?2, sender_name = ?3, signature = ?4,
         postal_address = ?5, weekly_target = ?6, calendar_url = ?7, is_current = ?8
         WHERE id = ?9",
        params![
            profile.name,
            profile.kind,
            profile.sender_name,
            profile.signature,
            profile.postal_address,
            profile.weekly_target as i64,
            profile.calendar_url,
            profile.is_current as i64,
            profile.id,
        ],
    )?;
    Ok(())
}

pub fn set_current_profile(tx: &Transaction, id: i64) -> Result<()> {
    tx.execute(
        "UPDATE profiles SET is_current = CASE WHEN id = ?1 THEN 1 ELSE 0 END",
        [id],
    )?;
    Ok(())
}

pub fn campaigns(conn: &Connection, profile_id: i64) -> Result<Vec<Campaign>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {CAMPAIGN_COLUMNS} FROM campaigns WHERE profile_id = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([profile_id], read_campaign)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn campaign(conn: &Connection, id: i64) -> Result<Option<Campaign>> {
    Ok(conn
        .query_row(
            &format!("SELECT {CAMPAIGN_COLUMNS} FROM campaigns WHERE id = ?1"),
            [id],
            read_campaign,
        )
        .optional()?)
}

pub fn campaign_by_title(
    conn: &Connection,
    profile_id: i64,
    title: &str,
) -> Result<Option<Campaign>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {CAMPAIGN_COLUMNS} FROM campaigns WHERE profile_id = ?1 AND title = ?2"
            ),
            params![profile_id, title],
            read_campaign,
        )
        .optional()?)
}

pub fn insert_campaign(tx: &Transaction, campaign: &Campaign) -> Result<i64> {
    let countries = json(&campaign.countries)?;
    tx.execute(
        "INSERT INTO campaigns(profile_id, kind, title, state, segment, problem, buyer,
         offer, proof, countries, evidence, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            campaign.profile_id,
            campaign.kind,
            campaign.title,
            campaign.state,
            campaign.segment,
            campaign.problem,
            campaign.buyer,
            campaign.offer,
            campaign.proof,
            countries,
            campaign.evidence,
            campaign.created_at,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn update_campaign(tx: &Transaction, campaign: &Campaign) -> Result<()> {
    let countries = json(&campaign.countries)?;
    tx.execute(
        "UPDATE campaigns SET profile_id = ?1, kind = ?2, title = ?3, state = ?4,
         segment = ?5, problem = ?6, buyer = ?7, offer = ?8, proof = ?9, countries = ?10,
         evidence = ?11, created_at = ?12 WHERE id = ?13",
        params![
            campaign.profile_id,
            campaign.kind,
            campaign.title,
            campaign.state,
            campaign.segment,
            campaign.problem,
            campaign.buyer,
            campaign.offer,
            campaign.proof,
            countries,
            campaign.evidence,
            campaign.created_at,
            campaign.id,
        ],
    )?;
    Ok(())
}

pub fn opportunities(conn: &Connection, profile_id: i64) -> Result<Vec<Opportunity>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {OPPORTUNITY_COLUMNS} FROM opportunities WHERE profile_id = ?1
         ORDER BY dated_on DESC, id DESC"
    ))?;
    let rows = stmt.query_map([profile_id], read_opportunity)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn opportunity(conn: &Connection, id: i64) -> Result<Option<Opportunity>> {
    Ok(conn
        .query_row(
            &format!("SELECT {OPPORTUNITY_COLUMNS} FROM opportunities WHERE id = ?1"),
            [id],
            read_opportunity,
        )
        .optional()?)
}

pub fn insert_opportunity(tx: &Transaction, opportunity: &Opportunity) -> Result<i64> {
    tx.execute(
        "INSERT INTO opportunities(profile_id, text, url, dated_on) VALUES(?1, ?2, ?3, ?4)",
        params![
            opportunity.profile_id,
            opportunity.text,
            opportunity.url,
            opportunity.dated_on,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn update_opportunity(tx: &Transaction, opportunity: &Opportunity) -> Result<()> {
    tx.execute(
        "UPDATE opportunities SET profile_id = ?1, text = ?2, url = ?3, dated_on = ?4
         WHERE id = ?5",
        params![
            opportunity.profile_id,
            opportunity.text,
            opportunity.url,
            opportunity.dated_on,
            opportunity.id,
        ],
    )?;
    Ok(())
}

pub fn delete_opportunity(tx: &Transaction, id: i64) -> Result<()> {
    tx.execute("DELETE FROM opportunities WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CampaignKind, CampaignState, ProfileKind};
    use crate::store::Store;
    use jiff::Timestamp;
    use jiff::civil::date;

    #[test]
    fn profiles_campaigns_and_opportunities_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let (profile_id, campaign_id) = {
            let mut s = Store::open(&path).unwrap();
            s.write(|tx| {
                let pid = insert_profile(
                    tx,
                    &Profile {
                        id: 0,
                        name: "Studio".into(),
                        kind: ProfileKind::Agency,
                        sender_name: "Alex Sample".into(),
                        signature: "Alex".into(),
                        postal_address: "1 Sample Street".into(),
                        weekly_target: 20,
                        calendar_url: None,
                        is_current: true,
                    },
                )?;
                let cid = insert_campaign(
                    tx,
                    &Campaign {
                        id: 0,
                        profile_id: pid,
                        kind: CampaignKind::Bet,
                        title: "Orders".into(),
                        state: CampaignState::Suggested,
                        segment: "Distributors".into(),
                        problem: String::new(),
                        buyer: String::new(),
                        offer: String::new(),
                        proof: String::new(),
                        countries: vec!["Ireland".into(), "France".into()],
                        evidence: String::new(),
                        created_at: Timestamp::from_second(1_800_000_000).unwrap(),
                    },
                )?;
                insert_opportunity(
                    tx,
                    &Opportunity {
                        id: 0,
                        profile_id: pid,
                        text: "New depot".into(),
                        url: "https://example.com/1".into(),
                        dated_on: date(2027, 1, 4),
                    },
                )?;
                Ok((pid, cid))
            })
            .unwrap()
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(
            s.read()
                .query_row("SELECT count(*) FROM profiles", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert!(current_profile(s.read()).unwrap().is_some());
        let c = campaign(s.read(), campaign_id).unwrap().unwrap();
        assert_eq!(c.countries, vec!["Ireland", "France"]);
        assert_eq!(profiles(s.read()).unwrap().len(), 1);
        assert_eq!(opportunities(s.read(), profile_id).unwrap().len(), 1);
        let mut p = profile(s.read(), profile_id).unwrap().unwrap();
        p.weekly_target = 25;
        let mut s = s;
        s.write(|tx| update_profile(tx, &p)).unwrap();
        assert_eq!(
            profile(s.read(), profile_id)
                .unwrap()
                .unwrap()
                .weekly_target,
            25
        );
    }
}
