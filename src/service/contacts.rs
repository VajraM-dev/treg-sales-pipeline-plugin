use jiff::civil::Date;
use rusqlite::{OptionalExtension, params};

use crate::Result;
use crate::error::{Error, Kind};
use crate::model::*;
use crate::rules::{self, CountryRules};
use crate::store::{Store, contacts as contact_store, leads as lead_store, suppression};

use super::{
    affected_person_ids, not_found, opt_out_person, person_or_err, profile_or_err, record_event_at,
    refresh_lead_logged, timestamp_for_date, usage, view_contact, view_lead,
};

/// 50 people per page, counted from 1.
pub fn contacts(
    s: &mut Store,
    profile: i64,
    query: &str,
    filter: ContactFilter,
    page: u32,
) -> Result<ContactsView> {
    let conn = s.read();
    profile_or_err(conn, profile)?;
    let people = contact_store::people(conn, profile)?;
    let companies = contact_store::companies(conn, profile)?;
    let all_leads = lead_store::leads(conn, profile)?;
    let mut rows = Vec::new();
    for person in &people {
        let company = person
            .company_id
            .and_then(|id| companies.iter().find(|company| company.id == id));
        let person_leads: Vec<Lead> = all_leads
            .iter()
            .filter(|lead| lead.person_id == person.id)
            .cloned()
            .collect();
        rows.push(super::contact_row(conn, person, company, &person_leads)?);
    }
    let total = rows.len() as u32;
    let needle = query.trim().to_lowercase();
    let filtered: Vec<ContactRow> = rows
        .into_iter()
        .filter(|row| {
            let keep = match filter {
                ContactFilter::All => true,
                ContactFilter::Contacted => row.last_contact.is_some(),
                ContactFilter::NeverContacted => row.last_contact.is_none(),
                ContactFilter::NotAFit => row.state == ContactState::NotAFit,
                ContactFilter::DoNotContact => row.state == ContactState::DoNotContact,
            };
            if !keep {
                return false;
            }
            if needle.is_empty() {
                return true;
            }
            let hit = |text: &str| text.to_lowercase().contains(&needle);
            hit(&row.name)
                || hit(&row.role)
                || hit(&row.company)
                || hit(&row.industry)
                || hit(&row.city)
                || hit(&row.country)
                || row.bets.iter().any(|bet| hit(bet))
        })
        .collect();
    let matching = filtered.len() as u32;
    let pages = matching.div_ceil(50).max(1);
    let current = page.max(1).min(pages);
    let start = ((current - 1) * 50) as usize;
    let people = filtered.into_iter().skip(start).take(50).collect();
    Ok(ContactsView {
        people,
        page: current,
        pages,
        matching,
        total,
    })
}

pub fn contact(s: &mut Store, person_id: i64) -> Result<ContactView> {
    let conn = s.read();
    view_contact(conn, person_id)
}

/// Merges by email, then by name and company.
pub fn add_contact(s: &mut Store, profile: i64, new: NewContact) -> Result<ContactView> {
    if new.name.trim().is_empty() {
        return Err(usage("Enter the person's name."));
    }
    s.write(|tx| {
        profile_or_err(tx, profile)?;
        let new_domain = match new
            .domain
            .as_deref()
            .map(str::trim)
            .filter(|domain| !domain.is_empty())
        {
            Some(domain) => {
                let normalized = rules::normalize_domain(domain)?;
                if rules::is_shared_domain(&normalized) {
                    None
                } else {
                    Some(normalized)
                }
            }
            None => None,
        };
        let mut check_values: Vec<String> = Vec::new();
        for route in &new.routes {
            if route.kind == RouteKind::Email && !route.value.trim().is_empty() {
                check_values.push(route.value.trim().to_string());
                if let Some((_, host)) = route.value.trim().split_once('@')
                    && let Ok(domain) = rules::normalize_domain(host)
                    && !rules::is_shared_domain(&domain)
                {
                    check_values.push(domain);
                }
            }
        }
        if let Some(domain) = &new_domain {
            check_values.push(domain.clone());
        }
        let refs: Vec<&str> = check_values.iter().map(String::as_str).collect();
        if !refs.is_empty() && suppression::hit(tx, &refs)? {
            return Err(Error::new(
                Kind::Failure,
                "do_not_contact",
                "This contact is on the do-not-contact list.",
            ));
        }

        let company_id = resolve_company(tx, profile, &new, new_domain.as_deref())?;

        let mut existing_person: Option<Person> = None;
        for route in &new.routes {
            if route.kind == RouteKind::Email
                && !route.value.trim().is_empty()
                && let Some(found) =
                    contact_store::person_by_email(tx, profile, route.value.trim())?
            {
                existing_person = Some(found);
                break;
            }
        }
        if existing_person.is_none() && company_id.is_some() {
            let company_name = match company_id {
                Some(id) => contact_store::company(tx, id)?
                    .map(|company| company.name)
                    .unwrap_or_default(),
                None => String::new(),
            };
            let lookup_name = if company_known_name(&new.company).is_empty() {
                company_name.as_str()
            } else {
                company_known_name(&new.company)
            };
            existing_person = contact_store::person_by_name_and_company(
                tx,
                profile,
                new.name.trim(),
                lookup_name,
            )?;
        }
        let (person_id, existed) = match existing_person {
            Some(mut person) => {
                if !new.name.trim().is_empty() {
                    person.name = new.name.trim().to_string();
                }
                if !new.role.trim().is_empty() {
                    person.role = new.role.clone();
                }
                if !new.city.trim().is_empty() {
                    person.city = new.city.clone();
                }
                if !new.country.trim().is_empty() {
                    person.country = new.country.clone();
                }
                if company_id.is_some() {
                    person.company_id = company_id;
                }
                if !new.source_label.trim().is_empty() {
                    person.source_label = new.source_label.clone();
                }
                if !new.source_url.trim().is_empty() {
                    person.source_url = new.source_url.clone();
                }
                person.found_on = new.found_on;
                contact_store::update_person(tx, &person)?;
                (person.id, true)
            }
            None => {
                let person = Person {
                    id: 0,
                    profile_id: profile,
                    company_id,
                    name: new.name.trim().to_string(),
                    role: new.role.clone(),
                    city: new.city.clone(),
                    country: new.country.clone(),
                    source_label: new.source_label.clone(),
                    source_url: new.source_url.clone(),
                    found_on: new.found_on,
                };
                let id = contact_store::insert_person(tx, &person)?;
                (id, false)
            }
        };

        let mut current_routes = contact_store::routes(tx, person_id)?;
        for incoming in &new.routes {
            let value = incoming.value.trim().to_string();
            if value.is_empty() {
                continue;
            }
            let found = current_routes.iter().position(|route| {
                route.kind == incoming.kind
                    && if incoming.kind == RouteKind::Email {
                        route.value.eq_ignore_ascii_case(&value)
                    } else {
                        route.value == value
                    }
            });
            match found {
                Some(index) => {
                    let old = current_routes[index].clone();
                    let mut updated = old.clone();
                    if let Some((result, date)) = incoming.checked {
                        updated.result = result;
                        updated.checked_on = Some(date);
                    }
                    if incoming.consent_source.is_some() {
                        updated.consent_source = incoming.consent_source.clone();
                    }
                    if incoming.consent_on.is_some() {
                        updated.consent_on = incoming.consent_on;
                    }
                    if updated != old {
                        contact_store::update_route(tx, &updated)?;
                        current_routes[index] = updated;
                    }
                }
                None => {
                    let (result, checked_on) = match incoming.checked {
                        Some((result, date)) => (result, Some(date)),
                        None => (CheckResult::Unchecked, None),
                    };
                    let route = Route {
                        id: 0,
                        person_id,
                        kind: incoming.kind,
                        value,
                        result,
                        checked_on,
                        consent_source: incoming.consent_source.clone(),
                        consent_on: incoming.consent_on,
                    };
                    let id = contact_store::insert_route(tx, &route)?;
                    current_routes.push(Route { id, ..route });
                }
            }
        }

        if let Some(company_id) = company_id {
            let mut current_signals = contact_store::signals(tx, company_id)?;
            for incoming in &new.signals {
                let fact = incoming.fact.trim();
                let url = incoming.url.trim();
                if fact.is_empty() || url.is_empty() {
                    continue;
                }
                if let Some(old) = current_signals
                    .iter()
                    .find(|signal| signal.url == url && signal.fact == fact)
                {
                    let mut updated = old.clone();
                    if !incoming.label.trim().is_empty() {
                        updated.label = incoming.label.clone();
                    }
                    updated.dated_on = incoming.dated_on;
                    if updated != *old {
                        contact_store::update_signal(tx, &updated)?;
                    }
                } else {
                    let signal = Signal {
                        id: 0,
                        company_id,
                        fact: fact.to_string(),
                        label: incoming.label.clone(),
                        url: url.to_string(),
                        dated_on: incoming.dated_on,
                        checked_on: crate::today(),
                    };
                    let id = contact_store::insert_signal(tx, &signal)?;
                    current_signals.push(Signal { id, ..signal });
                }
            }
        }

        if existed {
            record_event_at(
                tx,
                timestamp_for_date(crate::today()),
                profile,
                Some(person_id),
                None,
                EventKind::Note,
                "Updated a contact.",
                None,
            )?;
        } else {
            record_event_at(
                tx,
                timestamp_for_date(crate::today()),
                profile,
                Some(person_id),
                None,
                EventKind::Found,
                &new.source_label,
                None,
            )?;
        }
        let today = crate::today();
        for lead in lead_store::leads(tx, profile)? {
            if lead.person_id == person_id {
                refresh_lead_logged(tx, lead.id, today)?;
            }
        }
        view_contact(tx, person_id)
    })
}

fn company_known_name(name: &str) -> &str {
    let trimmed = name.trim();
    match rules::normalize_domain(trimmed) {
        Ok(domain) if rules::is_shared_domain(&domain) => "",
        _ => trimmed,
    }
}

fn resolve_company(
    tx: &rusqlite::Transaction,
    profile: i64,
    new: &NewContact,
    domain: Option<&str>,
) -> Result<Option<i64>> {
    let company_name = company_known_name(&new.company);
    if let Some(domain) = domain {
        if rules::is_shared_domain(domain) {
            return Ok(None);
        }
        if let Some(mut existing) = contact_store::company_by_domain(tx, profile, domain)? {
            let incoming_name = company_name;
            if !incoming_name.is_empty()
                && (existing.name.trim().is_empty() || !incoming_name.eq_ignore_ascii_case(domain))
            {
                existing.name = incoming_name.to_string();
            }
            if !new.industry.trim().is_empty() {
                existing.industry = new.industry.clone();
            }
            if !new.size.trim().is_empty() {
                existing.size = new.size.clone();
            }
            if existing.city.trim().is_empty() && !new.city.trim().is_empty() {
                existing.city = new.city.clone();
            }
            if existing.country.trim().is_empty() && !new.country.trim().is_empty() {
                existing.country = new.country.clone();
            }
            contact_store::update_company(tx, &existing)?;
            return Ok(Some(existing.id));
        }
        let name = if company_name.is_empty() {
            domain.to_string()
        } else {
            company_name.to_string()
        };
        let company = Company {
            id: 0,
            profile_id: profile,
            name,
            domain: Some(domain.to_string()),
            industry: new.industry.clone(),
            size: new.size.clone(),
            city: new.city.clone(),
            country: new.country.clone(),
        };
        return Ok(Some(contact_store::insert_company(tx, &company)?));
    }
    if company_name.is_empty() {
        return Ok(None);
    }
    let existing_id: Option<i64> = tx
        .query_row(
            "SELECT id FROM companies WHERE profile_id = ?1 AND lower(name) = lower(?2)
             ORDER BY id LIMIT 1",
            params![profile, company_name],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = existing_id {
        if let Some(mut existing) = contact_store::company(tx, id)? {
            if !new.industry.trim().is_empty() {
                existing.industry = new.industry.clone();
            }
            if !new.size.trim().is_empty() {
                existing.size = new.size.clone();
            }
            if existing.city.trim().is_empty() && !new.city.trim().is_empty() {
                existing.city = new.city.clone();
            }
            if existing.country.trim().is_empty() && !new.country.trim().is_empty() {
                existing.country = new.country.clone();
            }
            contact_store::update_company(tx, &existing)?;
        }
        return Ok(Some(id));
    }
    let company = Company {
        id: 0,
        profile_id: profile,
        name: company_name.to_string(),
        domain: None,
        industry: new.industry.clone(),
        size: new.size.clone(),
        city: new.city.clone(),
        country: new.country.clone(),
    };
    Ok(Some(contact_store::insert_company(tx, &company)?))
}

pub fn use_in_bet(
    s: &mut Store,
    person_id: i64,
    campaign_id: i64,
    today: Date,
) -> Result<LeadView> {
    s.write(|tx| {
        let person = person_or_err(tx, person_id)?;
        let campaign = super::campaign_or_err(tx, campaign_id)?;
        if campaign.profile_id != person.profile_id {
            return Err(usage(
                "The person and the bet belong to different profiles.",
            ));
        }
        if let Some(company_id) = person.company_id {
            contact_store::link_campaign_company(tx, campaign.id, company_id)?;
        }
        let lead = match lead_store::lead_for(tx, campaign.id, person.id)? {
            Some(existing) => existing,
            None => {
                let lead = Lead {
                    id: 0,
                    campaign_id: campaign.id,
                    person_id: person.id,
                    status: Status::NotReady,
                    status_since: today,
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
                };
                let id = lead_store::insert_lead(tx, &lead)?;
                record_event_at(
                    tx,
                    timestamp_for_date(today),
                    campaign.profile_id,
                    Some(person.id),
                    Some(id),
                    EventKind::Found,
                    "Added to a bet.",
                    None,
                )?;
                lead_store::lead(tx, id)?.ok_or_else(|| not_found("lead"))?
            }
        };
        view_lead(tx, lead.id, today)
    })
}

pub fn opt_out(s: &mut Store, person_id: i64, today: Date) -> Result<()> {
    s.write(|tx| {
        let person = person_or_err(tx, person_id)?;
        opt_out_person(tx, &person, today)
    })
}

/// Blocks one of this person's addresses, but not their company, and marks it invalid. An active lead
/// with no other usable route becomes Not ready. Saved in the history and cannot be undone.
pub fn mark_bounced(s: &mut Store, person_id: i64, email: &str, today: Date) -> Result<()> {
    s.write(|tx| {
        let person = person_or_err(tx, person_id)?;
        let routes = contact_store::routes(tx, person_id)?;
        let target = routes
            .iter()
            .find(|route| {
                route.kind == RouteKind::Email && route.value.eq_ignore_ascii_case(email.trim())
            })
            .cloned()
            .ok_or_else(|| usage("That email address does not belong to this person."))?;
        suppression::add(tx, &target.value, "bounce")?;
        let mut updated = target.clone();
        updated.result = CheckResult::Invalid;
        updated.checked_on = Some(today);
        contact_store::update_route(tx, &updated)?;
        record_event_at(
            tx,
            timestamp_for_date(today),
            person.profile_id,
            Some(person.id),
            None,
            EventKind::Note,
            &format!("Email bounced: {}", target.value),
            None,
        )?;
        let today = crate::today();
        for lead in lead_store::leads(tx, person.profile_id)? {
            if lead.person_id == person.id {
                refresh_lead_logged(tx, lead.id, today)?;
            }
        }
        Ok(())
    })
}

pub fn correct_opt_out(s: &mut Store, person_id: i64, reason: &str) -> Result<()> {
    s.write(|tx| {
        let person = person_or_err(tx, person_id)?;
        let affected = affected_person_ids(tx, &person)?;
        super::remove_suppressions(tx, &person)?;
        let today = crate::today();
        record_event_at(
            tx,
            timestamp_for_date(today),
            person.profile_id,
            Some(person.id),
            None,
            EventKind::OptOutCorrected,
            reason,
            None,
        )?;
        for profile in crate::store::profiles::profiles(tx)? {
            for lead in lead_store::leads(tx, profile.id)? {
                if affected.contains(&lead.person_id) {
                    refresh_lead_logged(tx, lead.id, today)?;
                }
            }
        }
        Ok(())
    })
}

pub fn delete_person(s: &mut Store, person_id: i64) -> Result<()> {
    s.write(|tx| {
        let person = person_or_err(tx, person_id)?;
        let routes = contact_store::routes(tx, person.id)?;
        let mut needles: Vec<String> = vec![person.name.clone()];
        for route in routes {
            if route.kind == RouteKind::Email && !route.value.trim().is_empty() {
                needles.push(route.value);
            }
        }
        let lookups: Vec<(i64, String, Option<String>)> = {
            let mut stmt = tx.prepare("SELECT id, request_json, result_json FROM lookups")?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (id, request, result) in lookups {
            let combined = format!("{}\n{}", request, result.unwrap_or_default()).to_lowercase();
            let names_them = needles.iter().any(|needle| {
                let needle = needle.trim().to_lowercase();
                !needle.is_empty() && combined.contains(&needle)
            });
            if names_them {
                tx.execute(
                    "UPDATE lookups SET request_json = '{}', result_json = NULL WHERE id = ?1",
                    [id],
                )?;
            }
        }
        contact_store::delete_person(tx, person.id)?;
        record_event_at(
            tx,
            timestamp_for_date(crate::today()),
            person.profile_id,
            None,
            None,
            EventKind::Note,
            "Deleted a contact.",
            None,
        )?;
        Ok(())
    })?;
    s.read().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service;
    use crate::store::Store;
    use jiff::civil::date;

    const TODAY: Date = date(2027, 1, 12);

    fn profile(s: &mut Store, name: &str) -> i64 {
        service::create_profile(
            s,
            NewProfile {
                name: name.into(),
                kind: ProfileKind::Agency,
                sender_name: "Alex Sample".into(),
                signature: "Alex Sample".into(),
                postal_address: "1 Sample Street, Dublin, Ireland".into(),
                weekly_target: None,
                calendar_url: None,
            },
        )
        .unwrap()
        .id
    }

    fn bet(s: &mut Store, profile: i64, title: &str) -> i64 {
        let id = service::create_bet(
            s,
            profile,
            NewBet {
                title: title.into(),
                countries: vec!["Ireland".into()],
                ..NewBet::default()
            },
        )
        .unwrap()
        .campaign_id;
        service::approve_budget(s, id, 1_000_000, "dashboard").unwrap();
        service::set_bet_state(s, id, CampaignState::Running).unwrap();
        id
    }

    fn route(email: &str) -> NewRoute {
        NewRoute {
            kind: RouteKind::Email,
            value: email.into(),
            checked: Some((CheckResult::Valid, date(2027, 1, 11))),
            consent_source: Some("Asked us to write".into()),
            consent_on: Some(date(2027, 1, 10)),
        }
    }

    fn person(name: &str, domain: Option<&str>, email: &str) -> NewContact {
        NewContact {
            name: name.into(),
            role: "Operations Director".into(),
            city: "Dublin".into(),
            country: "Ireland".into(),
            company: domain.unwrap_or_default().into(),
            domain: domain.map(Into::into),
            industry: String::new(),
            size: String::new(),
            routes: vec![route(email)],
            signals: vec![],
            source_label: "Directory".into(),
            source_url: "https://directory.example/team".into(),
            found_on: date(2027, 1, 8),
        }
    }

    fn add_lead(s: &mut Store, p: i64, b: i64, new: NewContact) -> (i64, i64) {
        let person_id = service::add_contact(s, p, new).unwrap().row.person_id;
        let lead_id = service::use_in_bet(s, person_id, b, TODAY).unwrap().lead_id;
        service::set_fit(s, lead_id, Fit::Yes, "Fit", "", "").unwrap();
        (person_id, lead_id)
    }

    fn make_ready(s: &mut Store, lead_id: i64) {
        let view = service::save_message(s, lead_id, "Hi there, a question.", "").unwrap();
        assert_eq!(view.status, Status::Ready);
    }

    #[test]
    fn opt_out_closes_domain_leads_in_every_profile() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        let a = profile(&mut s, "A");
        let b = profile(&mut s, "B");
        let domain = "kestrelfoods.example";
        let bet_a = bet(&mut s, a, "Orders");
        let bet_b = bet(&mut s, b, "Orders");
        let bet_other = bet(&mut s, b, "Other");
        let (ines, ines_lead) = add_lead(
            &mut s,
            a,
            bet_a,
            person("Ines Fabre", Some(domain), "ines@kestrelfoods.example"),
        );
        make_ready(&mut s, ines_lead);
        let (_owen, owen_lead) = add_lead(
            &mut s,
            b,
            bet_b,
            person("Owen Achterberg", Some(domain), "owen@kestrelfoods.example"),
        );
        make_ready(&mut s, owen_lead);
        service::mark_sent(&mut s, owen_lead, TODAY).unwrap();
        let (_mara, mara_lead) = add_lead(
            &mut s,
            b,
            bet_other,
            person("Mara Lindqvist", Some(domain), "mara@kestrelfoods.example"),
        );

        service::opt_out(&mut s, ines, TODAY).unwrap();

        for id in [ines_lead, owen_lead] {
            let lead = lead_store::lead(s.read(), id).unwrap().unwrap();
            assert_eq!(lead.status, Status::Closed);
            assert_eq!(lead.close_reason.as_deref(), Some("Opted out"));
        }
        let mara = lead_store::lead(s.read(), mara_lead).unwrap().unwrap();
        assert_eq!(mara.status, Status::NotReady);
        let view = service::save_message(&mut s, mara_lead, "Hi Mara, a question.", "").unwrap();
        assert_eq!(view.status, Status::NotReady);
    }

    #[test]
    fn opt_out_free_mail_closes_only_the_same_address() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        let a = profile(&mut s, "A");
        let b = profile(&mut s, "B");
        let email = format!("ines.sample@{}", "gmail.com");
        let other = format!("owen.sample@{}", "gmail.com");
        let bet_a = bet(&mut s, a, "Orders");
        let bet_b = bet(&mut s, b, "Orders");
        let bet_other = bet(&mut s, b, "Other");
        let (ines, ines_lead) = add_lead(&mut s, a, bet_a, person("Ines Fabre", None, &email));
        make_ready(&mut s, ines_lead);
        let (_same, same_lead) = add_lead(&mut s, b, bet_b, person("Ines Fabre", None, &email));
        make_ready(&mut s, same_lead);
        let (_other, other_lead) = add_lead(
            &mut s,
            b,
            bet_other,
            person("Owen Achterberg", None, &other),
        );
        make_ready(&mut s, other_lead);

        service::opt_out(&mut s, ines, TODAY).unwrap();

        for id in [ines_lead, same_lead] {
            let lead = lead_store::lead(s.read(), id).unwrap().unwrap();
            assert_eq!(lead.status, Status::Closed);
            assert_eq!(lead.close_reason.as_deref(), Some("Opted out"));
        }
        assert_eq!(
            lead_store::lead(s.read(), other_lead)
                .unwrap()
                .unwrap()
                .status,
            Status::Ready
        );
    }

    #[test]
    fn shared_domains_are_not_stored_or_used_for_a_company() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        let a = profile(&mut s, "A");
        let first_email = format!("ines.sample@{}", "gmail.com");
        let second_email = format!("ines.other@{}", "gmail.com");
        let first = service::add_contact(
            &mut s,
            a,
            person("Ines Fabre", Some("gmail.com"), &first_email),
        )
        .unwrap();
        let second = service::add_contact(
            &mut s,
            a,
            person("Ines Fabre", Some("gmail.com"), &second_email),
        )
        .unwrap();
        let third = service::add_contact(
            &mut s,
            a,
            person(
                "Owen Achterberg",
                Some("linkedin.com"),
                &format!("owen@{}", "linkedin.com"),
            ),
        )
        .unwrap();
        assert_ne!(first.row.person_id, second.row.person_id);
        assert_eq!(first.domain, None);
        assert_eq!(third.domain, None);
        let companies: i64 = s
            .read()
            .query_row("SELECT count(*) FROM companies", [], |r| r.get(0))
            .unwrap();
        assert_eq!(companies, 0);
    }
}
