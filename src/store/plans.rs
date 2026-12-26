//! Reads and writes plans, each campaign's share of the budget, and the log.

use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::Result;
use crate::model::{Plan, PlanLogItem, PlanShare, PlanStep};
use crate::store::{decode_json, json};

const PLAN_COLUMNS: &str = "id, profile_id, state, suggested_micro, limit_micro, steps, summary, \
    created_at, approved_via, approved_at, ended_at";

fn read_plan(row: &Row) -> rusqlite::Result<Plan> {
    let steps: String = row.get(5)?;
    Ok(Plan {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        state: row.get(2)?,
        suggested_micro: row.get(3)?,
        limit_micro: row.get(4)?,
        steps: decode_json(&steps)?,
        summary: row.get(6)?,
        created_at: row.get(7)?,
        approved_via: row.get(8)?,
        approved_at: row.get(9)?,
        ended_at: row.get(10)?,
    })
}

fn one_plan(conn: &Connection, rest: &str, id: i64) -> Result<Option<Plan>> {
    Ok(conn
        .query_row(
            &format!("SELECT {PLAN_COLUMNS} FROM plans WHERE {rest}"),
            [id],
            read_plan,
        )
        .optional()?)
}

pub fn plan(conn: &Connection, id: i64) -> Result<Option<Plan>> {
    one_plan(conn, "id = ?1", id)
}

pub fn newest(conn: &Connection, profile_id: i64) -> Result<Option<Plan>> {
    one_plan(conn, "profile_id = ?1 ORDER BY id DESC LIMIT 1", profile_id)
}

/// The draft or approved plan this campaign is part of.
pub fn open_plan_of(conn: &Connection, campaign_id: i64) -> Result<Option<Plan>> {
    one_plan(
        conn,
        "state IN ('draft','approved')
         AND id IN (SELECT plan_id FROM plan_campaigns WHERE campaign_id = ?1)",
        campaign_id,
    )
}

pub fn insert_plan(tx: &Transaction, plan: &Plan) -> Result<i64> {
    tx.execute(
        "INSERT INTO plans(profile_id, state, suggested_micro, limit_micro, steps, summary,
         created_at, approved_via, approved_at, ended_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            plan.profile_id,
            plan.state,
            plan.suggested_micro,
            plan.limit_micro,
            json(&plan.steps)?,
            plan.summary,
            plan.created_at,
            plan.approved_via,
            plan.approved_at,
            plan.ended_at,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

/// The profile, suggestion and time of creation never change.
pub fn update_plan(tx: &Transaction, plan: &Plan) -> Result<()> {
    tx.execute(
        "UPDATE plans SET state = ?1, limit_micro = ?2, steps = ?3, summary = ?4,
         approved_via = ?5, approved_at = ?6, ended_at = ?7 WHERE id = ?8",
        params![
            plan.state,
            plan.limit_micro,
            json(&plan.steps)?,
            plan.summary,
            plan.approved_via,
            plan.approved_at,
            plan.ended_at,
            plan.id,
        ],
    )?;
    Ok(())
}

/// In the order they were given.
pub fn shares(conn: &Connection, plan_id: i64) -> Result<Vec<PlanShare>> {
    let mut stmt = conn.prepare(
        "SELECT plan_id, campaign_id, spent_before_micro, allocated_micro
         FROM plan_campaigns WHERE plan_id = ?1 ORDER BY rowid",
    )?;
    let rows = stmt.query_map([plan_id], |row| {
        Ok(PlanShare {
            plan_id: row.get(0)?,
            campaign_id: row.get(1)?,
            spent_before_micro: row.get(2)?,
            allocated_micro: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn save_share(tx: &Transaction, share: &PlanShare) -> Result<()> {
    tx.execute(
        "INSERT INTO plan_campaigns(plan_id, campaign_id, spent_before_micro, allocated_micro)
         VALUES(?1, ?2, ?3, ?4)
         ON CONFLICT(plan_id, campaign_id) DO UPDATE SET
         spent_before_micro = excluded.spent_before_micro, allocated_micro = excluded.allocated_micro",
        params![
            share.plan_id,
            share.campaign_id,
            share.spent_before_micro,
            share.allocated_micro,
        ],
    )?;
    Ok(())
}

/// The newest 30 lines, newest first.
pub fn log(conn: &Connection, plan_id: i64) -> Result<Vec<PlanLogItem>> {
    let mut stmt = conn.prepare(
        "SELECT l.at, l.campaign_id, c.title, l.text FROM plan_log l
         LEFT JOIN campaigns c ON c.id = l.campaign_id
         WHERE l.plan_id = ?1 ORDER BY l.id DESC LIMIT 30",
    )?;
    let rows = stmt.query_map([plan_id], |row| {
        Ok(PlanLogItem {
            at: row.get(0)?,
            campaign_id: row.get(1)?,
            campaign: row.get(2)?,
            text: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn insert_log(
    tx: &Transaction,
    plan_id: i64,
    campaign_id: Option<i64>,
    text: &str,
) -> Result<()> {
    tx.execute(
        "INSERT INTO plan_log(plan_id, campaign_id, text, at) VALUES(?1, ?2, ?3, ?4)",
        params![plan_id, campaign_id, text, Timestamp::now()],
    )?;
    Ok(())
}

/// Replaces every text about plans and company checks that `names_them` finds a deleted person in.
pub fn forget(tx: &Transaction, names_them: impl Fn(&str) -> bool) -> Result<()> {
    const REMOVED: &str = "Removed, because it named a deleted contact.";
    for (table, column) in [
        ("plan_log", "text"),
        ("plans", "summary"),
        ("campaign_companies", "fit_reason"),
    ] {
        let rows: Vec<(i64, String)> = tx
            .prepare(&format!("SELECT rowid, {column} FROM {table}"))?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, _) in rows.iter().filter(|(_, text)| names_them(text)) {
            tx.execute(
                &format!("UPDATE {table} SET {column} = ?1 WHERE rowid = ?2"),
                params![REMOVED, id],
            )?;
        }
    }
    let rows: Vec<(i64, String)> = tx
        .prepare("SELECT id, steps FROM plans")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, text) in rows {
        let mut steps: Vec<PlanStep> = decode_json(&text)?;
        if !steps.iter().any(|step| names_them(&step.note)) {
            continue;
        }
        for step in &mut steps {
            if names_them(&step.note) {
                step.note = REMOVED.into();
            }
        }
        tx.execute(
            "UPDATE plans SET steps = ?1 WHERE id = ?2",
            params![json(&steps)?, id],
        )?;
    }
    Ok(())
}
