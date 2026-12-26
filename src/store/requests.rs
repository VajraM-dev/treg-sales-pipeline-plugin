//! Reads and writes browser requests, and the agent heartbeat in `meta`.

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::model::Request;
use crate::store::{get_meta, set_meta};
use crate::{Error, Kind, Result};

const REQUEST_COLUMNS: &str = "id, profile_id, action, person_id, campaign_id, text, state, \
    result, created_at, claimed_at, finished_at";
const HEARTBEAT: &str = "heartbeat";
const PLAN_WORK: &str = "plan_work";

fn read_request(row: &Row) -> rusqlite::Result<Request> {
    Ok(Request {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        action: row.get(2)?,
        person_id: row.get(3)?,
        campaign_id: row.get(4)?,
        text: row.get(5)?,
        state: row.get(6)?,
        result: row.get(7)?,
        created_at: row.get(8)?,
        claimed_at: row.get(9)?,
        finished_at: row.get(10)?,
    })
}

pub fn requests(conn: &Connection, profile_id: i64) -> Result<Vec<Request>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {REQUEST_COLUMNS} FROM requests WHERE profile_id = ?1 ORDER BY id DESC"
    ))?;
    let rows = stmt.query_map([profile_id], read_request)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn request(conn: &Connection, id: i64) -> Result<Option<Request>> {
    Ok(conn
        .query_row(
            &format!("SELECT {REQUEST_COLUMNS} FROM requests WHERE id = ?1"),
            [id],
            read_request,
        )
        .optional()?)
}

pub fn oldest_waiting(conn: &Connection) -> Result<Option<Request>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {REQUEST_COLUMNS} FROM requests WHERE state = 'waiting'
                 ORDER BY id LIMIT 1"
            ),
            [],
            read_request,
        )
        .optional()?)
}

pub fn working_requests(conn: &Connection) -> Result<Vec<Request>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {REQUEST_COLUMNS} FROM requests WHERE state = 'working' ORDER BY id"
    ))?;
    let rows = stmt.query_map([], read_request)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn insert_request(tx: &Transaction, request: &Request) -> Result<i64> {
    tx.execute(
        "INSERT INTO requests(profile_id, action, person_id, campaign_id, text, state, result,
         created_at, claimed_at, finished_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            request.profile_id,
            request.action,
            request.person_id,
            request.campaign_id,
            request.text,
            request.state,
            request.result,
            request.created_at,
            request.claimed_at,
            request.finished_at,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn update_request(tx: &Transaction, request: &Request) -> Result<()> {
    tx.execute(
        "UPDATE requests SET profile_id = ?1, action = ?2, person_id = ?3, campaign_id = ?4,
         text = ?5, state = ?6, result = ?7, created_at = ?8, claimed_at = ?9,
         finished_at = ?10 WHERE id = ?11",
        params![
            request.profile_id,
            request.action,
            request.person_id,
            request.campaign_id,
            request.text,
            request.state,
            request.result,
            request.created_at,
            request.claimed_at,
            request.finished_at,
            request.id,
        ],
    )?;
    Ok(())
}

/// When the agent last did something for a plan.
pub fn plan_work(conn: &Connection) -> Result<Option<jiff::Timestamp>> {
    saved_time(conn, PLAN_WORK)
}

pub fn set_plan_work(tx: &Transaction, now: jiff::Timestamp) -> Result<()> {
    set_meta(tx, PLAN_WORK, &now.to_string())
}

pub fn heartbeat(conn: &Connection) -> Result<Option<jiff::Timestamp>> {
    saved_time(conn, HEARTBEAT)
}

fn saved_time(conn: &Connection, key: &str) -> Result<Option<jiff::Timestamp>> {
    match get_meta(conn, key)? {
        Some(text) => text.parse().map(Some).map_err(|_| {
            Error::new(
                Kind::Failure,
                "storage",
                "The saved heartbeat could not be read.",
            )
        }),
        None => Ok(None),
    }
}

pub fn set_heartbeat(tx: &Transaction, now: jiff::Timestamp) -> Result<()> {
    set_meta(tx, HEARTBEAT, &now.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Profile, ProfileKind, RequestAction, RequestState};
    use crate::store::Store;
    use crate::store::profiles::insert_profile;
    use jiff::Timestamp;

    #[test]
    fn requests_and_the_heartbeat_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let request_id = {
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
                insert_request(
                    tx,
                    &Request {
                        id: 0,
                        profile_id,
                        action: RequestAction::Write,
                        person_id: None,
                        campaign_id: None,
                        text: "Shorten this.".into(),
                        state: RequestState::Waiting,
                        result: None,
                        created_at: Timestamp::now(),
                        claimed_at: None,
                        finished_at: None,
                    },
                )
            })
            .unwrap()
        };
        let mut s = Store::open(&path).unwrap();
        let waiting = oldest_waiting(s.read()).unwrap().unwrap();
        assert_eq!(waiting.id, request_id);
        let now = Timestamp::now();
        s.write_keep_revision(|tx| set_heartbeat(tx, now)).unwrap();
        let reopened = Store::open(&path).unwrap();
        assert_eq!(heartbeat(reopened.read()).unwrap(), Some(now));
        assert_eq!(requests(reopened.read(), 1).unwrap().len(), 1);
        assert!(working_requests(reopened.read()).unwrap().is_empty());
    }
}
