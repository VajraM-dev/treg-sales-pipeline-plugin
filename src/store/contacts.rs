//! Reads and writes companies, signals, people and routes.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::Result;
use crate::model::{
    CampaignCompany, CheckResult, Company, Person, Route, RouteKind, Signal, SuppressionKind,
};
use crate::store::suppression;

const COMPANY_COLUMNS: &str = "id, profile_id, name, domain, industry, size, city, country";
const SIGNAL_COLUMNS: &str = "id, company_id, fact, label, url, dated_on, checked_on";
const PERSON_COLUMNS: &str =
    "id, profile_id, company_id, name, role, city, country, source_label, source_url, found_on";
const ROUTE_COLUMNS: &str =
    "id, person_id, kind, value, result, checked_on, consent_source, consent_on";

fn read_company(row: &Row) -> rusqlite::Result<Company> {
    Ok(Company {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        name: row.get(2)?,
        domain: row.get(3)?,
        industry: row.get(4)?,
        size: row.get(5)?,
        city: row.get(6)?,
        country: row.get(7)?,
    })
}

fn read_signal(row: &Row) -> rusqlite::Result<Signal> {
    Ok(Signal {
        id: row.get(0)?,
        company_id: row.get(1)?,
        fact: row.get(2)?,
        label: row.get(3)?,
        url: row.get(4)?,
        dated_on: row.get(5)?,
        checked_on: row.get(6)?,
    })
}

fn read_person(row: &Row) -> rusqlite::Result<Person> {
    Ok(Person {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        company_id: row.get(2)?,
        name: row.get(3)?,
        role: row.get(4)?,
        city: row.get(5)?,
        country: row.get(6)?,
        source_label: row.get(7)?,
        source_url: row.get(8)?,
        found_on: row.get(9)?,
    })
}

fn read_route(row: &Row) -> rusqlite::Result<Route> {
    Ok(Route {
        id: row.get(0)?,
        person_id: row.get(1)?,
        kind: row.get(2)?,
        value: row.get(3)?,
        result: row.get(4)?,
        checked_on: row.get(5)?,
        consent_source: row.get(6)?,
        consent_on: row.get(7)?,
    })
}

pub fn companies(conn: &Connection, profile_id: i64) -> Result<Vec<Company>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COMPANY_COLUMNS} FROM companies WHERE profile_id = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([profile_id], read_company)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn company(conn: &Connection, id: i64) -> Result<Option<Company>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COMPANY_COLUMNS} FROM companies WHERE id = ?1"),
            [id],
            read_company,
        )
        .optional()?)
}

pub fn company_by_domain(
    conn: &Connection,
    profile_id: i64,
    domain: &str,
) -> Result<Option<Company>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COMPANY_COLUMNS} FROM companies
                 WHERE profile_id = ?1 AND domain = ?2 ORDER BY id LIMIT 1"
            ),
            params![profile_id, domain],
            read_company,
        )
        .optional()?)
}

pub fn insert_company(tx: &Transaction, company: &Company) -> Result<i64> {
    tx.execute(
        "INSERT INTO companies(profile_id, name, domain, industry, size, city, country)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            company.profile_id,
            company.name,
            company.domain,
            company.industry,
            company.size,
            company.city,
            company.country,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn update_company(tx: &Transaction, company: &Company) -> Result<()> {
    tx.execute(
        "UPDATE companies SET profile_id = ?1, name = ?2, domain = ?3, industry = ?4,
         size = ?5, city = ?6, country = ?7 WHERE id = ?8",
        params![
            company.profile_id,
            company.name,
            company.domain,
            company.industry,
            company.size,
            company.city,
            company.country,
            company.id,
        ],
    )?;
    Ok(())
}

/// The company with this domain, or with this name when one side has no domain. Two companies with the
/// same name and different domains stay separate. A domain that was missing is filled in.
pub fn match_company(
    tx: &Transaction,
    profile_id: i64,
    name: &str,
    domain: Option<&str>,
) -> Result<Option<Company>> {
    if let Some(domain) = domain
        && let Some(found) = company_by_domain(tx, profile_id, domain)?
    {
        return Ok(Some(found));
    }
    if name.trim().is_empty() {
        return Ok(None);
    }
    let found = tx
        .query_row(
            &format!(
                "SELECT {COMPANY_COLUMNS} FROM companies
                 WHERE profile_id = ?1 AND lower(name) = lower(?2) AND (?3 IS NULL OR domain IS NULL)
                 ORDER BY id LIMIT 1"
            ),
            params![profile_id, name.trim(), domain],
            read_company,
        )
        .optional()?;
    let Some(mut found) = found else {
        return Ok(None);
    };
    if let Some(domain) = domain {
        found.domain = Some(domain.to_string());
        update_company(tx, &found)?;
    }
    Ok(Some(found))
}

pub fn campaign_companies(conn: &Connection, campaign_id: i64) -> Result<Vec<Company>> {
    let mut stmt = conn.prepare(
        "SELECT c.id, c.profile_id, c.name, c.domain, c.industry, c.size, c.city, c.country
         FROM companies c JOIN campaign_companies l ON l.company_id = c.id
         WHERE l.campaign_id = ?1 ORDER BY c.id",
    )?;
    let rows = stmt.query_map([campaign_id], read_company)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

const CAMPAIGN_COMPANY: &str =
    "SELECT c.id, c.name, c.domain, c.industry, c.size, c.city, c.country,
     l.fit = 'yes', l.fit_reason,
     (SELECT count(*) FROM people p JOIN leads d ON d.person_id = p.id
      WHERE p.company_id = c.id AND d.campaign_id = l.campaign_id)
     FROM companies c JOIN campaign_companies l ON l.company_id = c.id WHERE l.campaign_id = ?1";

fn read_campaign_company(row: &Row) -> rusqlite::Result<CampaignCompany> {
    Ok(CampaignCompany {
        company_id: row.get(0)?,
        name: row.get(1)?,
        domain: row.get(2)?,
        industry: row.get(3)?,
        size: row.get(4)?,
        city: row.get(5)?,
        country: row.get(6)?,
        fit: row.get(7)?,
        fit_reason: row.get(8)?,
        people: row.get(9)?,
    })
}

/// The companies of a campaign, with whether they fit it.
pub fn checked_companies(conn: &Connection, campaign_id: i64) -> Result<Vec<CampaignCompany>> {
    let mut stmt = conn.prepare(&format!("{CAMPAIGN_COMPANY} ORDER BY c.id"))?;
    let rows = stmt.query_map([campaign_id], read_campaign_company)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn checked_company(
    conn: &Connection,
    campaign_id: i64,
    company_id: i64,
) -> Result<Option<CampaignCompany>> {
    Ok(conn
        .query_row(
            &format!("{CAMPAIGN_COMPANY} AND c.id = ?2"),
            [campaign_id, company_id],
            read_campaign_company,
        )
        .optional()?)
}

pub fn set_company_fit(
    tx: &Transaction,
    campaign_id: i64,
    company_id: i64,
    yes: bool,
    reason: &str,
) -> Result<()> {
    tx.execute(
        "UPDATE campaign_companies SET fit = ?1, fit_reason = ?2
         WHERE campaign_id = ?3 AND company_id = ?4",
        params![
            if yes { "yes" } else { "no" },
            reason,
            campaign_id,
            company_id
        ],
    )?;
    Ok(())
}

/// Whether each checked company fits this campaign.
pub fn company_fits(conn: &Connection, campaign_id: i64) -> Result<HashMap<i64, bool>> {
    let mut stmt = conn.prepare(
        "SELECT company_id, fit = 'yes' FROM campaign_companies
         WHERE campaign_id = ?1 AND fit IS NOT NULL",
    )?;
    let rows = stmt.query_map([campaign_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn link_campaign_company(tx: &Transaction, campaign_id: i64, company_id: i64) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO campaign_companies(campaign_id, company_id) VALUES(?1, ?2)",
        params![campaign_id, company_id],
    )?;
    Ok(())
}

pub fn signals(conn: &Connection, company_id: i64) -> Result<Vec<Signal>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SIGNAL_COLUMNS} FROM signals WHERE company_id = ?1
         ORDER BY dated_on DESC, id DESC"
    ))?;
    let rows = stmt.query_map([company_id], read_signal)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn signal(conn: &Connection, id: i64) -> Result<Option<Signal>> {
    Ok(conn
        .query_row(
            &format!("SELECT {SIGNAL_COLUMNS} FROM signals WHERE id = ?1"),
            [id],
            read_signal,
        )
        .optional()?)
}

pub fn insert_signal(tx: &Transaction, signal: &Signal) -> Result<i64> {
    tx.execute(
        "INSERT INTO signals(company_id, fact, label, url, dated_on, checked_on)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            signal.company_id,
            signal.fact,
            signal.label,
            signal.url,
            signal.dated_on,
            signal.checked_on,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn update_signal(tx: &Transaction, signal: &Signal) -> Result<()> {
    tx.execute(
        "UPDATE signals SET company_id = ?1, fact = ?2, label = ?3, url = ?4,
         dated_on = ?5, checked_on = ?6 WHERE id = ?7",
        params![
            signal.company_id,
            signal.fact,
            signal.label,
            signal.url,
            signal.dated_on,
            signal.checked_on,
            signal.id,
        ],
    )?;
    Ok(())
}

pub fn people(conn: &Connection, profile_id: i64) -> Result<Vec<Person>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PERSON_COLUMNS} FROM people WHERE profile_id = ?1 ORDER BY name, id"
    ))?;
    let rows = stmt.query_map([profile_id], read_person)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn people_in_company(conn: &Connection, company_id: i64) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare("SELECT id FROM people WHERE company_id = ?1 ORDER BY id")?;
    let rows = stmt.query_map([company_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn person(conn: &Connection, id: i64) -> Result<Option<Person>> {
    Ok(conn
        .query_row(
            &format!("SELECT {PERSON_COLUMNS} FROM people WHERE id = ?1"),
            [id],
            read_person,
        )
        .optional()?)
}

pub fn person_by_email(conn: &Connection, profile_id: i64, value: &str) -> Result<Option<Person>> {
    let id: Option<i64> = conn
        .query_row(
            "SELECT p.id FROM people p JOIN routes r ON r.person_id = p.id
             WHERE p.profile_id = ?1 AND r.kind = 'email' AND lower(r.value) = lower(?2)
             ORDER BY p.id LIMIT 1",
            params![profile_id, value],
            |r| r.get(0),
        )
        .optional()?;
    match id {
        Some(id) => person(conn, id),
        None => Ok(None),
    }
}

/// Everyone who has this address, in every profile.
pub fn people_with_email(conn: &Connection, value: &str) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT person_id FROM routes
         WHERE kind = 'email' AND lower(value) = lower(?1) ORDER BY person_id",
    )?;
    let rows = stmt.query_map([value.trim()], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn person_in_company(conn: &Connection, company_id: i64, name: &str) -> Result<Option<Person>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {PERSON_COLUMNS} FROM people
                 WHERE company_id = ?1 AND lower(name) = lower(?2) ORDER BY id LIMIT 1"
            ),
            params![company_id, name],
            read_person,
        )
        .optional()?)
}

pub fn insert_person(tx: &Transaction, person: &Person) -> Result<i64> {
    tx.execute(
        "INSERT INTO people(profile_id, company_id, name, role, city, country,
         source_label, source_url, found_on) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            person.profile_id,
            person.company_id,
            person.name,
            person.role,
            person.city,
            person.country,
            person.source_label,
            person.source_url,
            person.found_on,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn update_person(tx: &Transaction, person: &Person) -> Result<()> {
    tx.execute(
        "UPDATE people SET profile_id = ?1, company_id = ?2, name = ?3, role = ?4,
         city = ?5, country = ?6, source_label = ?7, source_url = ?8, found_on = ?9
         WHERE id = ?10",
        params![
            person.profile_id,
            person.company_id,
            person.name,
            person.role,
            person.city,
            person.country,
            person.source_label,
            person.source_url,
            person.found_on,
            person.id,
        ],
    )?;
    Ok(())
}

pub fn delete_person(tx: &Transaction, id: i64) -> Result<()> {
    tx.execute("DELETE FROM people WHERE id = ?1", [id])?;
    Ok(())
}

pub fn routes(conn: &Connection, person_id: i64) -> Result<Vec<Route>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {ROUTE_COLUMNS} FROM routes WHERE person_id = ?1 ORDER BY id"
    ))?;
    let rows = stmt.query_map([person_id], read_route)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The routes of everyone in a profile, by person.
pub fn routes_by_person(conn: &Connection, profile_id: i64) -> Result<HashMap<i64, Vec<Route>>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {ROUTE_COLUMNS} FROM routes
         WHERE person_id IN (SELECT id FROM people WHERE profile_id = ?1) ORDER BY id"
    ))?;
    let mut by_person: HashMap<i64, Vec<Route>> = HashMap::new();
    for route in stmt.query_map([profile_id], read_route)? {
        let route = route?;
        by_person.entry(route.person_id).or_default().push(route);
    }
    Ok(by_person)
}

pub fn route(conn: &Connection, id: i64) -> Result<Option<Route>> {
    Ok(conn
        .query_row(
            &format!("SELECT {ROUTE_COLUMNS} FROM routes WHERE id = ?1"),
            [id],
            read_route,
        )
        .optional()?)
}

/// An address that bounced stays invalid, whatever a later check says.
fn checked_result(tx: &Transaction, route: &Route) -> Result<CheckResult> {
    let bounced = route.kind == RouteKind::Email
        && suppression::kind(tx, &[&route.value])? == Some(SuppressionKind::Bounce);
    Ok(if bounced {
        CheckResult::Invalid
    } else {
        route.result
    })
}

pub fn insert_route(tx: &Transaction, route: &Route) -> Result<i64> {
    tx.execute(
        "INSERT INTO routes(person_id, kind, value, result, checked_on,
         consent_source, consent_on) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            route.person_id,
            route.kind,
            route.value,
            checked_result(tx, route)?,
            route.checked_on,
            route.consent_source,
            route.consent_on,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn update_route(tx: &Transaction, route: &Route) -> Result<()> {
    tx.execute(
        "UPDATE routes SET person_id = ?1, kind = ?2, value = ?3, result = ?4,
         checked_on = ?5, consent_source = ?6, consent_on = ?7 WHERE id = ?8",
        params![
            route.person_id,
            route.kind,
            route.value,
            checked_result(tx, route)?,
            route.checked_on,
            route.consent_source,
            route.consent_on,
            route.id,
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Campaign, CampaignKind, CampaignState, Profile, ProfileKind};
    use crate::store::Store;
    use crate::store::profiles::{insert_campaign, insert_profile};
    use jiff::Timestamp;
    use jiff::civil::date;

    #[test]
    fn contacts_and_links_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let (person_id, company_id, campaign_id) = {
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
                let company_id = insert_company(
                    tx,
                    &Company {
                        id: 0,
                        profile_id,
                        name: "Kestrel Foods".into(),
                        domain: Some("kestrelfoods.example".into()),
                        industry: "Food".into(),
                        size: "50".into(),
                        city: "Dublin".into(),
                        country: "Ireland".into(),
                    },
                )?;
                link_campaign_company(tx, campaign_id, company_id)?;
                insert_signal(
                    tx,
                    &Signal {
                        id: 0,
                        company_id,
                        fact: "Hiring two order clerks.".into(),
                        label: "Careers".into(),
                        url: "https://kestrelfoods.example/jobs".into(),
                        dated_on: date(2027, 1, 5),
                        checked_on: date(2027, 1, 6),
                    },
                )?;
                let person_id = insert_person(
                    tx,
                    &Person {
                        id: 0,
                        profile_id,
                        company_id: Some(company_id),
                        name: "Ines Fabre".into(),
                        role: "Operations Director".into(),
                        city: "Dublin".into(),
                        country: "Ireland".into(),
                        source_label: "Team page".into(),
                        source_url: "https://kestrelfoods.example/team".into(),
                        found_on: date(2027, 1, 6),
                    },
                )?;
                insert_route(
                    tx,
                    &Route {
                        id: 0,
                        person_id,
                        kind: RouteKind::Email,
                        value: "ines@kestrelfoods.example".into(),
                        result: CheckResult::Valid,
                        checked_on: Some(date(2027, 1, 7)),
                        consent_source: None,
                        consent_on: None,
                    },
                )?;
                Ok((person_id, company_id, campaign_id))
            })
            .unwrap()
        };
        let s = Store::open(&path).unwrap();
        let person = person(s.read(), person_id).unwrap().unwrap();
        assert_eq!(person.name, "Ines Fabre");
        assert_eq!(person.company_id, Some(company_id));
        assert_eq!(routes(s.read(), person_id).unwrap().len(), 1);
        assert_eq!(signals(s.read(), company_id).unwrap().len(), 1);
        assert_eq!(
            person_by_email(s.read(), person.profile_id, "INES@KESTRELFOODS.EXAMPLE")
                .unwrap()
                .unwrap()
                .id,
            person_id
        );
        assert_eq!(campaign_companies(s.read(), campaign_id).unwrap().len(), 1);
    }
}
