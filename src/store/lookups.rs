//! Reads and writes budgets and lookups.

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::Result;
use crate::model::{Budget, Lookup};
use crate::store::{decode_json, json};

const BUDGET_COLUMNS: &str = "id, campaign_id, limit_micro, approved_via, approved_at";
const LOOKUP_COLUMNS: &str = "id, campaign_id, recipe, step, endpoint, idem_key, request_json, \
    cap_micro, charged_micro, state, call_id, company_id, person_id, result_json, at";
const LOOKUP_SELECT: &str = "l.id, l.campaign_id, l.recipe, l.step, l.endpoint, l.idem_key, \
    l.request_json, l.cap_micro, l.charged_micro, l.state, l.call_id, l.company_id, l.person_id, \
    l.result_json, l.at";

fn read_budget(row: &Row) -> rusqlite::Result<Budget> {
    Ok(Budget {
        id: row.get(0)?,
        campaign_id: row.get(1)?,
        limit_micro: row.get(2)?,
        approved_via: row.get(3)?,
        approved_at: row.get(4)?,
    })
}

fn read_lookup(row: &Row) -> rusqlite::Result<Lookup> {
    let request: String = row.get(6)?;
    let result: Option<String> = row.get(13)?;
    let result_json = match result {
        Some(text) => Some(decode_json(&text)?),
        None => None,
    };
    Ok(Lookup {
        id: row.get(0)?,
        campaign_id: row.get(1)?,
        recipe: row.get(2)?,
        step: row.get(3)?,
        endpoint: row.get(4)?,
        idem_key: row.get(5)?,
        request_json: decode_json(&request)?,
        cap_micro: row.get(7)?,
        charged_micro: row.get(8)?,
        state: row.get(9)?,
        call_id: row.get(10)?,
        company_id: row.get(11)?,
        person_id: row.get(12)?,
        result_json,
        at: row.get(14)?,
    })
}

pub fn budgets(conn: &Connection, campaign_id: i64) -> Result<Vec<Budget>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {BUDGET_COLUMNS} FROM budgets WHERE campaign_id = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([campaign_id], read_budget)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn budget(conn: &Connection, id: i64) -> Result<Option<Budget>> {
    Ok(conn
        .query_row(
            &format!("SELECT {BUDGET_COLUMNS} FROM budgets WHERE id = ?1"),
            [id],
            read_budget,
        )
        .optional()?)
}

pub fn latest_budget(conn: &Connection, campaign_id: i64) -> Result<Option<Budget>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {BUDGET_COLUMNS} FROM budgets WHERE campaign_id = ?1
                 ORDER BY id DESC LIMIT 1"
            ),
            [campaign_id],
            read_budget,
        )
        .optional()?)
}

pub fn insert_budget(tx: &Transaction, budget: &Budget) -> Result<i64> {
    tx.execute(
        "INSERT INTO budgets(campaign_id, limit_micro, approved_via, approved_at)
         VALUES(?1, ?2, ?3, ?4)",
        params![
            budget.campaign_id,
            budget.limit_micro,
            budget.approved_via,
            budget.approved_at,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn update_budget(tx: &Transaction, budget: &Budget) -> Result<()> {
    tx.execute(
        "UPDATE budgets SET campaign_id = ?1, limit_micro = ?2, approved_via = ?3,
         approved_at = ?4 WHERE id = ?5",
        params![
            budget.campaign_id,
            budget.limit_micro,
            budget.approved_via,
            budget.approved_at,
            budget.id,
        ],
    )?;
    Ok(())
}

pub fn lookups(conn: &Connection, campaign_id: i64) -> Result<Vec<Lookup>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {LOOKUP_COLUMNS} FROM lookups WHERE campaign_id = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([campaign_id], read_lookup)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn lookups_for_profile(conn: &Connection, profile_id: i64) -> Result<Vec<Lookup>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {LOOKUP_SELECT} FROM lookups l JOIN campaigns c ON c.id = l.campaign_id
         WHERE c.profile_id = ?1 ORDER BY l.id"
    ))?;
    let rows = stmt.query_map([profile_id], read_lookup)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn lookup(conn: &Connection, id: i64) -> Result<Option<Lookup>> {
    Ok(conn
        .query_row(
            &format!("SELECT {LOOKUP_COLUMNS} FROM lookups WHERE id = ?1"),
            [id],
            read_lookup,
        )
        .optional()?)
}

pub fn lookup_by_key(conn: &Connection, idem_key: &str) -> Result<Option<Lookup>> {
    Ok(conn
        .query_row(
            &format!("SELECT {LOOKUP_COLUMNS} FROM lookups WHERE idem_key = ?1"),
            [idem_key],
            read_lookup,
        )
        .optional()?)
}

pub fn insert_lookup(tx: &Transaction, lookup: &Lookup) -> Result<i64> {
    let request = json(&lookup.request_json)?;
    let result = match &lookup.result_json {
        Some(value) => Some(json(value)?),
        None => None,
    };
    tx.execute(
        "INSERT INTO lookups(campaign_id, recipe, step, endpoint, idem_key, request_json,
         cap_micro, charged_micro, state, call_id, company_id, person_id, result_json, at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            lookup.campaign_id,
            lookup.recipe,
            lookup.step,
            lookup.endpoint,
            lookup.idem_key,
            request,
            lookup.cap_micro,
            lookup.charged_micro,
            lookup.state,
            lookup.call_id,
            lookup.company_id,
            lookup.person_id,
            result,
            lookup.at,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn update_lookup(tx: &Transaction, lookup: &Lookup) -> Result<()> {
    let request = json(&lookup.request_json)?;
    let result = match &lookup.result_json {
        Some(value) => Some(json(value)?),
        None => None,
    };
    tx.execute(
        "UPDATE lookups SET campaign_id = ?1, recipe = ?2, step = ?3, endpoint = ?4,
         idem_key = ?5, request_json = ?6, cap_micro = ?7, charged_micro = ?8, state = ?9,
         call_id = ?10, company_id = ?11, person_id = ?12, result_json = ?13, at = ?14
         WHERE id = ?15",
        params![
            lookup.campaign_id,
            lookup.recipe,
            lookup.step,
            lookup.endpoint,
            lookup.idem_key,
            request,
            lookup.cap_micro,
            lookup.charged_micro,
            lookup.state,
            lookup.call_id,
            lookup.company_id,
            lookup.person_id,
            result,
            lookup.at,
            lookup.id,
        ],
    )?;
    Ok(())
}

// Imported charges are history from the old app, so they do not use up a budget approved here.
pub fn charged_micro(conn: &Connection, campaign_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(charged_micro), 0) FROM lookups
         WHERE campaign_id = ?1 AND recipe != 'import'",
        [campaign_id],
        |r| r.get(0),
    )?)
}

pub fn reserved_micro(conn: &Connection, campaign_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(cap_micro), 0) FROM lookups
         WHERE campaign_id = ?1 AND recipe != 'import' AND state IN ('pending', 'held')",
        [campaign_id],
        |r| r.get(0),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Campaign, CampaignKind, CampaignState, LookupState, Profile, ProfileKind};
    use crate::store::Store;
    use crate::store::profiles::{insert_campaign, insert_profile};
    use jiff::Timestamp;
    use serde_json::json as value;

    #[test]
    fn budgets_and_lookups_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let (campaign_id, lookup_id) = {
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
                insert_budget(
                    tx,
                    &Budget {
                        id: 0,
                        campaign_id,
                        limit_micro: 1_000_000,
                        approved_via: "dashboard".into(),
                        approved_at: Timestamp::now(),
                    },
                )?;
                let lookup_id = insert_lookup(
                    tx,
                    &Lookup {
                        id: 0,
                        campaign_id,
                        recipe: "find_people".into(),
                        step: "people".into(),
                        endpoint: "example.endpoint".into(),
                        idem_key: "key-1".into(),
                        request_json: value!({"limit": 5}),
                        cap_micro: 100_000,
                        charged_micro: Some(40_000),
                        state: LookupState::Done,
                        call_id: Some("call-1".into()),
                        company_id: None,
                        person_id: None,
                        result_json: Some(value!({"output": {}})),
                        at: Timestamp::now(),
                    },
                )?;
                insert_lookup(
                    tx,
                    &Lookup {
                        id: 0,
                        campaign_id,
                        recipe: "find_people".into(),
                        step: "people".into(),
                        endpoint: "example.endpoint".into(),
                        idem_key: "key-2".into(),
                        request_json: value!({}),
                        cap_micro: 60_000,
                        charged_micro: None,
                        state: LookupState::Pending,
                        call_id: None,
                        company_id: None,
                        person_id: None,
                        result_json: None,
                        at: Timestamp::now(),
                    },
                )?;
                Ok((campaign_id, lookup_id))
            })
            .unwrap()
        };
        let s = Store::open(&path).unwrap();
        let budget = latest_budget(s.read(), campaign_id).unwrap().unwrap();
        assert_eq!(budget.limit_micro, 1_000_000);
        let lookup = lookup(s.read(), lookup_id).unwrap().unwrap();
        assert_eq!(lookup.request_json, value!({"limit": 5}));
        assert_eq!(lookup.result_json, Some(value!({"output": {}})));
        assert_eq!(charged_micro(s.read(), campaign_id).unwrap(), 40_000);
        assert_eq!(reserved_micro(s.read(), campaign_id).unwrap(), 60_000);
        assert_eq!(
            lookup_by_key(s.read(), "key-1").unwrap().unwrap().id,
            lookup_id
        );
        assert_eq!(lookups(s.read(), campaign_id).unwrap().len(), 2);
    }

    #[test]
    fn imported_lookups_do_not_use_up_a_budget() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let mut s = Store::open(&path).unwrap();
        let campaign_id = s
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
                for (idem_key, recipe, cap_micro, charged_micro, state) in [
                    ("old-1", "import", 500_000, Some(300_000), LookupState::Held),
                    (
                        "new-1",
                        "find_people",
                        100_000,
                        Some(10_000),
                        LookupState::Done,
                    ),
                    ("new-2", "find_people", 20_000, None, LookupState::Pending),
                ] {
                    insert_lookup(
                        tx,
                        &Lookup {
                            id: 0,
                            campaign_id,
                            recipe: recipe.into(),
                            step: "step".into(),
                            endpoint: "example.endpoint".into(),
                            idem_key: idem_key.into(),
                            request_json: value!({}),
                            cap_micro,
                            charged_micro,
                            state,
                            call_id: None,
                            company_id: None,
                            person_id: None,
                            result_json: None,
                            at: Timestamp::now(),
                        },
                    )?;
                }
                Ok(campaign_id)
            })
            .unwrap();
        assert_eq!(charged_micro(s.read(), campaign_id).unwrap(), 10_000);
        assert_eq!(reserved_micro(s.read(), campaign_id).unwrap(), 20_000);
    }
}
