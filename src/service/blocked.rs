//! Who is on the do-not-contact list. Read once, then asked about any number of people.

use std::collections::{BTreeMap, HashMap};

use rusqlite::Connection;

use crate::Result;
use crate::model::*;
use crate::rules;
use crate::store::{contacts as contact_store, suppression::OptOuts};

struct Known {
    name: String,
    company: Option<String>,
    domain: Option<String>,
}

pub(crate) struct Blocked {
    list: OptOuts,
    /// The domains known for each lowercase company name, in every profile.
    domains: HashMap<String, Vec<String>>,
    /// Everyone who opted out and was not corrected.
    people: BTreeMap<i64, Known>,
}

fn company_domain(value: Option<&str>) -> Option<&str> {
    filled(value).filter(|value| !rules::is_shared_domain(value))
}

fn filled(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

impl Blocked {
    pub fn load(conn: &Connection) -> Result<Blocked> {
        let mut domains: HashMap<String, Vec<String>> = HashMap::new();
        let mut stmt = conn.prepare("SELECT name, domain FROM companies WHERE domain != ''")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (name, domain) = row?;
            if !rules::is_shared_domain(&domain) {
                domains
                    .entry(name.trim().to_lowercase())
                    .or_default()
                    .push(domain);
            }
        }
        let mut people = BTreeMap::new();
        let mut stmt = conn.prepare(
            "SELECT e.person_id, e.kind, p.name, c.name, c.domain FROM events e
             JOIN people p ON p.id = e.person_id
             LEFT JOIN companies c ON c.id = p.company_id
             WHERE e.kind IN ('opt_out', 'opt_out_corrected') AND e.undone = 0 ORDER BY e.id",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            if row.get::<_, EventKind>(1)? == EventKind::OptOut {
                let known = Known {
                    name: row.get(2)?,
                    company: row.get(3)?,
                    domain: row.get(4)?,
                };
                people.insert(id, known);
            } else {
                people.remove(&id);
            }
        }
        Ok(Blocked {
            list: OptOuts::load(conn)?,
            domains,
            people,
        })
    }

    /// True when this person themselves opted out.
    pub fn opted_out(&self, person_id: i64) -> bool {
        self.people.contains_key(&person_id)
    }

    /// True for an address on the list, or one at a company on the list.
    pub fn address(&self, email: &str) -> Result<bool> {
        if self.list.has(email)? {
            return Ok(true);
        }
        match rules::email_domain(email) {
            Some(domain) => self.list.has(&domain),
            None => Ok(false),
        }
    }

    /// True when the domain is on the list, or a company with this name has a domain that is.
    pub fn company(&self, name: Option<&str>, domain: Option<&str>) -> Result<bool> {
        let (name, domain) = (filled(name), filled(domain));
        let mut values: Vec<String> = domain.map(str::to_lowercase).into_iter().collect();
        if let Some(name) = name
            && let Ok(own) = rules::normalize_domain(name)
        {
            values.push(own);
        }
        for value in name.into_iter().chain(domain) {
            if let Some(known) = self.domains.get(&value.to_lowercase()) {
                values.extend_from_slice(known);
            }
        }
        for value in values {
            if !rules::is_shared_domain(&value) && self.list.has(&value)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// True when someone with this name at this company opted out, in any profile.
    pub fn same_person(&self, name: &str, company: Option<&str>, domain: Option<&str>) -> bool {
        self.people.values().any(|known| {
            known.name.trim().eq_ignore_ascii_case(name.trim())
                && same_company(
                    company,
                    domain,
                    known.company.as_deref(),
                    known.domain.as_deref(),
                )
        })
    }

    /// Uses every address except invalid ones, even when none is usable.
    pub fn person(
        &self,
        person: &Person,
        routes: &[Route],
        company: Option<&Company>,
    ) -> Result<bool> {
        for route in routes {
            if route.kind == RouteKind::Email
                && route.result != CheckResult::Invalid
                && self.address(&route.value)?
            {
                return Ok(true);
            }
        }
        let name = company.map(|company| company.name.as_str());
        let domain = company.and_then(|company| company.domain.as_deref());
        Ok(self.opted_out(person.id)
            || self.company(name, domain)?
            || self.same_person(&person.name, name, domain))
    }
}

/// True when both are known and the names or domains match.
fn same_company(
    name: Option<&str>,
    domain: Option<&str>,
    other_name: Option<&str>,
    other_domain: Option<&str>,
) -> bool {
    let ours = [filled(name), company_domain(domain)];
    let theirs = [filled(other_name), company_domain(other_domain)];
    ours.into_iter().flatten().any(|left| {
        theirs
            .into_iter()
            .flatten()
            .any(|right| left.eq_ignore_ascii_case(right))
    })
}

/// Everyone with this name at this company, in every profile.
pub(crate) fn same_people(
    conn: &Connection,
    name: &str,
    company: Option<&str>,
    domain: Option<&str>,
) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT p.id, c.name, c.domain FROM people p LEFT JOIN companies c ON c.id = p.company_id
         WHERE lower(trim(p.name)) = lower(trim(?1)) ORDER BY p.id",
    )?;
    let mut rows = stmt.query([name])?;
    let mut ids = Vec::new();
    while let Some(row) = rows.next()? {
        let (other, other_domain): (Option<String>, Option<String>) = (row.get(1)?, row.get(2)?);
        if same_company(company, domain, other.as_deref(), other_domain.as_deref()) {
            ids.push(row.get(0)?);
        }
    }
    Ok(ids)
}

pub(crate) fn company_of(conn: &Connection, person: &Person) -> Result<Option<Company>> {
    match person.company_id {
        Some(id) => contact_store::company(conn, id),
        None => Ok(None),
    }
}

/// True when nobody may write to this person.
pub(crate) fn ready_suppressed(
    conn: &Connection,
    person: &Person,
    routes: &[Route],
) -> Result<bool> {
    let company = company_of(conn, person)?;
    Blocked::load(conn)?.person(person, routes, company.as_ref())
}
