//! Helpers shared by the guard tests. Each test has its own folder, so tests can run in parallel.
#![allow(dead_code)]

use std::collections::BTreeMap;

use jiff::civil::{Date, date};
use rusqlite::{Connection, types::Value};
use sales_pipeline::model::*;
use sales_pipeline::service;
use sales_pipeline::store::{Store, suppression};
use tempfile::TempDir;

/// A Tuesday.
pub const TODAY: Date = date(2027, 1, 12);

/// On the same disk as the test programs, so `fake_treg` can be linked instead of copied.
pub fn temp() -> TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

/// `s` comes first so the database closes before its folder is deleted.
pub struct Db {
    pub s: Store,
    pub dir: TempDir,
}

pub fn db() -> Db {
    let dir = temp();
    let s = Store::open(&dir.path().join("pipeline.db")).unwrap();
    Db { s, dir }
}

pub fn profile(s: &mut Store, name: &str) -> i64 {
    let new = NewProfile {
        name: name.into(),
        kind: ProfileKind::Agency,
        sender_name: "Alex Sample".into(),
        signature: "Alex Sample".into(),
        postal_address: "1 Sample Street, Dublin, Ireland".into(),
        weekly_target: None,
        calendar_url: None,
    };
    service::create_profile(s, new).unwrap().id
}

/// Only suggested: it has no budget.
pub fn suggested_bet(s: &mut Store, profile: i64, title: &str) -> i64 {
    let new = NewBet {
        title: title.into(),
        buyer: "Head of operations".into(),
        countries: vec!["Ireland".into()],
        ..NewBet::default()
    };
    service::create_bet(s, profile, new).unwrap().campaign_id
}

pub fn running_bet(s: &mut Store, profile: i64, title: &str, budget_micro: i64) -> i64 {
    let id = suggested_bet(s, profile, title);
    service::approve_budget(s, id, budget_micro, "dashboard").unwrap();
    service::set_bet_state(s, id, CampaignState::Running).unwrap();
    id
}

/// Consent is recorded, so tests do not depend on which countries the shipped rules allow.
pub fn route(email: &str, result: CheckResult) -> NewRoute {
    NewRoute {
        kind: RouteKind::Email,
        value: email.into(),
        checked: (result != CheckResult::Unchecked).then_some((result, date(2027, 1, 11))),
        consent_source: Some("Asked us to write at a trade fair".into()),
        consent_on: Some(date(2027, 1, 10)),
    }
}

pub fn person(name: &str, domain: Option<&str>, routes: Vec<NewRoute>) -> NewContact {
    NewContact {
        name: name.into(),
        role: "Operations Director".into(),
        city: "Dublin".into(),
        country: "Ireland".into(),
        company: domain.unwrap_or_default().into(),
        domain: domain.map(Into::into),
        industry: String::new(),
        size: String::new(),
        routes,
        signals: vec![],
        source_label: "Company team page".into(),
        source_url: "https://directory.example/people".into(),
        found_on: date(2027, 1, 8),
    }
}

/// Someone with a company and a verified address.
pub fn verified(name: &str, domain: &str, email: &str) -> NewContact {
    person(name, Some(domain), vec![route(email, CheckResult::Valid)])
}

#[derive(Debug, Clone, Copy)]
pub struct Ids {
    pub person: i64,
    pub lead: i64,
}

/// A Not ready lead that fits.
pub fn lead(s: &mut Store, profile: i64, bet: i64, new: NewContact) -> Ids {
    let person = service::add_contact(s, profile, new).unwrap().row.person_id;
    let lead = service::use_in_bet(s, person, bet, TODAY).unwrap().lead_id;
    service::set_fit(s, lead, Fit::Yes, "Opened a second site", "", "").unwrap();
    Ids { person, lead }
}

/// Supplies the message, and moves the lead to Ready if that did not already do it.
pub fn make_ready(s: &mut Store, lead: i64) -> sales_pipeline::Result<LeadView> {
    let view = service::save_message(s, lead, "Hi, is the second site open yet?", "")?;
    if view.status == Status::Ready {
        return Ok(view);
    }
    service::change_status(s, lead, Status::Ready, Detail::None, TODAY)
}

pub fn status(s: &Store, lead: i64) -> Status {
    s.read()
        .query_row("SELECT status FROM leads WHERE id=?1", [lead], |r| r.get(0))
        .unwrap()
}

pub fn count(s: &Store, sql: &str) -> i64 {
    s.read().query_row(sql, [], |r| r.get(0)).unwrap()
}

pub fn blocked(s: &Store, value: &str) -> bool {
    suppression::hit(s.read(), &[value]).unwrap()
}

/// Every row of a table as text.
pub fn table(conn: &Connection, name: &str) -> Vec<String> {
    let mut query = conn.prepare(&format!("SELECT * FROM {name}")).unwrap();
    let columns = query.column_count();
    query
        .query_map([], |r| {
            (0..columns)
                .map(|i| r.get::<_, Value>(i))
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap()
        .map(|row| format!("{:?}", row.unwrap()))
        .collect()
}

/// Every row of every table except `meta`, whose revision may change.
pub fn dump(conn: &Connection) -> BTreeMap<String, Vec<String>> {
    let names: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name<>'meta' AND name NOT LIKE 'sqlite_%'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    names
        .into_iter()
        .map(|n| (n.clone(), table(conn, &n)))
        .collect()
}
