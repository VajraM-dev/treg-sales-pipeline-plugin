//! Writes one profile to an Excel file.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use rust_xlsxwriter::{Workbook, XlsxError};

use crate::Result;
use crate::error::{Error, Kind};
pub use crate::model::Scope;
use crate::model::{
    CampaignKind, CampaignState, CheckResult, Company, EventKind, Fit, Lead, LeadView, Person,
    RouteKind, Status,
};
use crate::rules::usd;
use crate::service::{self, Blocked};
use crate::store::{Store, contacts, leads, lookups, profiles};

const CELL_LIMIT: usize = 32_767;

fn failed(error: XlsxError) -> Error {
    Error::new(
        Kind::Failure,
        "storage",
        format!("The Excel file could not be made: {error}"),
    )
}

fn cell_text(value: &str) -> Cow<'_, str> {
    if value.encode_utf16().count() <= CELL_LIMIT {
        return Cow::Borrowed(value);
    }
    let mut used = 0;
    let mut end = 0;
    for (index, ch) in value.char_indices() {
        let width = ch.len_utf16();
        if used + width > CELL_LIMIT - 1 {
            break;
        }
        used += width;
        end = index + ch.len_utf8();
    }
    let mut shortened = String::with_capacity(end + '…'.len_utf8());
    shortened.push_str(&value[..end]);
    shortened.push('…');
    Cow::Owned(shortened)
}

fn write_sheet(
    workbook: &mut Workbook,
    name: &str,
    headers: &[&str],
    rows: &[Vec<String>],
) -> Result<()> {
    let sheet = workbook.add_worksheet();
    sheet.set_name(name).map_err(failed)?;
    for (col, header) in headers.iter().enumerate() {
        let text = cell_text(header);
        sheet
            .write_string(0, col as u16, text.as_ref())
            .map_err(failed)?;
    }
    for (row, cells) in rows.iter().enumerate() {
        for (col, cell) in cells.iter().enumerate() {
            let text = cell_text(cell);
            sheet
                .write_string((row + 1) as u32, col as u16, text.as_ref())
                .map_err(failed)?;
        }
    }
    Ok(())
}

fn status_word(status: Status) -> &'static str {
    match status {
        Status::NotReady => "Not ready",
        Status::Ready => "Ready",
        Status::Waiting => "Waiting",
        Status::Replied => "Replied",
        Status::Meeting => "Meeting",
        Status::Snoozed => "Snoozed",
        Status::Closed => "Closed",
    }
}

fn fit_word(fit: Fit) -> &'static str {
    match fit {
        Fit::Yes => "Yes",
        Fit::Maybe => "Maybe",
        Fit::No => "No",
    }
}

fn check_word(result: CheckResult) -> &'static str {
    match result {
        CheckResult::Valid => "Valid",
        CheckResult::Invalid => "Invalid",
        CheckResult::CatchAll => "Catch-all",
        CheckResult::Risky => "Risky",
        CheckResult::Unknown => "Unknown",
        CheckResult::Unchecked => "Unchecked",
    }
}

fn route_word(kind: RouteKind) -> &'static str {
    match kind {
        RouteKind::Email => "Email",
        RouteKind::Form => "Form",
        RouteKind::Profile => "Profile",
    }
}

fn event_word(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Found => "Found",
        EventKind::Checked => "Checked",
        EventKind::Drafted => "Drafted",
        EventKind::Sent => "Sent",
        EventKind::Reply => "Reply",
        EventKind::Meeting => "Meeting",
        EventKind::Status => "Status change",
        EventKind::Skipped => "Skipped",
        EventKind::Fit => "Fit",
        EventKind::OptOut => "Opted out",
        EventKind::OptOutCorrected => "Opt-out corrected",
        EventKind::Bet => "Campaign",
        EventKind::Budget => "Budget",
        EventKind::Note => "Note",
    }
}

fn campaign_state_word(state: CampaignState) -> &'static str {
    match state {
        CampaignState::Suggested => "Suggested",
        CampaignState::Running => "Running",
        CampaignState::Stopped => "Stopped",
    }
}

fn campaign_kind_word(kind: CampaignKind) -> &'static str {
    match kind {
        CampaignKind::Bet => "Campaign",
        CampaignKind::Release => "Release",
    }
}

fn deal_value(minor: i64, currency: &str) -> String {
    let decimals = match currency.to_ascii_uppercase().as_str() {
        "JPY" | "KRW" | "VND" | "CLP" | "ISK" => 0,
        "KWD" | "BHD" | "OMR" | "JOD" | "TND" => 3,
        _ => 2,
    };
    let sign = if minor < 0 { "-" } else { "" };
    let value = minor.unsigned_abs();
    let amount = match decimals {
        0 => format!("{sign}{value}"),
        3 => format!("{sign}{}.{:03}", value / 1_000, value % 1_000),
        _ => format!("{sign}{}.{:02}", value / 100, value % 100),
    };
    format!("{currency} {amount}")
}

pub fn workbook(s: &mut Store, profile: i64, scope: Scope) -> Result<Vec<u8>> {
    match scope {
        Scope::All => everything(s, profile),
        Scope::Today => today(s, profile),
        Scope::Pipeline => pipeline(s, profile),
    }
}

fn one_sheet(name: &str, headers: &[&str], rows: &[Vec<String>]) -> Result<Vec<u8>> {
    let mut workbook = Workbook::new();
    write_sheet(&mut workbook, name, headers, rows)?;
    workbook.save_to_buffer().map_err(failed)
}

/// The leads that are on the do-not-contact list, whose addresses are left out.
fn blocked_leads(s: &Store, profile: i64, views: &[LeadView]) -> Result<HashSet<i64>> {
    let conn = s.read();
    let blocked = Blocked::load(conn)?;
    let people: HashMap<i64, Person> = contacts::people(conn, profile)?
        .into_iter()
        .map(|person| (person.id, person))
        .collect();
    let companies: HashMap<i64, Company> = contacts::companies(conn, profile)?
        .into_iter()
        .map(|company| (company.id, company))
        .collect();
    let mut ids = HashSet::new();
    for view in views {
        if let Some(person) = people.get(&view.person_id) {
            let company = person.company_id.and_then(|id| companies.get(&id));
            if blocked.person(person, &view.routes, company)? {
                ids.insert(view.lead_id);
            }
        }
    }
    Ok(ids)
}

fn today(s: &mut Store, profile: i64) -> Result<Vec<u8>> {
    let view = service::today(s, profile, crate::today())?;
    let mut rows = Vec::new();
    for (kind, leads) in [
        ("Reply", view.replies),
        ("Follow-up", view.followups),
        ("First message", view.first_messages),
    ] {
        let blocked = blocked_leads(s, profile, &leads)?;
        for lead in leads {
            let (email, message) = if blocked.contains(&lead.lead_id) {
                (None, None)
            } else {
                (lead.email, lead.message)
            };
            let (subject, body, footer) = message
                .map(|message| (message.subject, message.body, message.footer.join("\n")))
                .unwrap_or_default();
            rows.push(vec![
                lead.name,
                lead.role,
                lead.company,
                lead.country,
                email.unwrap_or_default(),
                kind.into(),
                lead.line,
                lead.why_person,
                lead.guess,
                subject,
                body,
                footer,
                lead.bet,
            ]);
        }
    }
    let headers = [
        "Name",
        "Role",
        "Company",
        "Country",
        "Email",
        "Kind",
        "Why now",
        "Why this person",
        "Our guess",
        "Subject",
        "Message",
        "Lines to add",
        "Campaign",
    ];
    one_sheet("Today", &headers, &rows)
}

fn pipeline(s: &mut Store, profile: i64) -> Result<Vec<u8>> {
    let mut leads = service::lead_list(s, profile, None, None, crate::today())?;
    // The board leaves them out too.
    leads.retain(|lead| lead.fit != Fit::No);
    let blocked = blocked_leads(s, profile, &leads)?;
    let mut rows = Vec::with_capacity(leads.len());
    for lead in leads {
        // The usable address comes first in a lead view.
        let route = lead
            .routes
            .iter()
            .find(|route| route.kind == RouteKind::Email)
            .filter(|_| !blocked.contains(&lead.lead_id));
        let (subject, message) = lead
            .message
            .filter(|_| !blocked.contains(&lead.lead_id))
            .map(|message| (message.subject, message.body))
            .unwrap_or_default();
        rows.push(vec![
            lead.name,
            lead.role,
            lead.company,
            lead.country,
            route.map(|route| route.value.clone()).unwrap_or_default(),
            route
                .map(|route| check_word(route.result).to_string())
                .unwrap_or_default(),
            status_word(lead.status).into(),
            lead.missing.unwrap_or(lead.next_step),
            fit_word(lead.fit).into(),
            lead.fit_reason,
            subject,
            message,
            lead.bet,
        ]);
    }
    let headers = [
        "Name",
        "Role",
        "Company",
        "Country",
        "Email",
        "Email check",
        "Status",
        "Next step or what is missing",
        "Fit",
        "Fit reason",
        "Subject",
        "Message",
        "Campaign",
    ];
    one_sheet("Pipeline", &headers, &rows)
}

fn everything(s: &Store, profile: i64) -> Result<Vec<u8>> {
    let conn = s.read();
    if profiles::profile(conn, profile)?.is_none() {
        return Err(Error::new(
            Kind::Failure,
            "not_found",
            "That profile could not be found.",
        ));
    }

    let people = contacts::people(conn, profile)?;
    let companies: HashMap<_, _> = contacts::companies(conn, profile)?
        .into_iter()
        .map(|company| (company.id, company))
        .collect();
    let campaigns = profiles::campaigns(conn, profile)?;
    let campaign_titles: HashMap<i64, String> = campaigns
        .iter()
        .map(|campaign| (campaign.id, campaign.title.clone()))
        .collect();
    let all_leads = leads::leads(conn, profile)?;
    let mut events = leads::events(conn, profile)?;
    // Some events have only a day, so the order they were saved in decides within one day.
    events.sort_by_key(|event| std::cmp::Reverse((crate::service::utc_date(event.at), event.id)));

    let mut latest_lead: HashMap<i64, &Lead> = HashMap::new();
    let mut bets_by_person: HashMap<i64, Vec<String>> = HashMap::new();
    for lead in all_leads.iter().rev() {
        latest_lead.entry(lead.person_id).or_insert(lead);
        if let Some(title) = campaign_titles.get(&lead.campaign_id) {
            bets_by_person
                .entry(lead.person_id)
                .or_default()
                .push(title.clone());
        }
    }

    let contact_headers = [
        "Name",
        "Role",
        "Company",
        "Domain",
        "Industry",
        "Size",
        "City",
        "Country",
        "Email",
        "Email check",
        "Consent",
        "Other routes",
        "Fit",
        "Fit reason",
        "Why this person",
        "Our guess",
        "Status",
        "Deal",
        "Campaigns",
        "Do not contact",
        "Source",
        "Source link",
        "Found on",
    ];
    let blocked = Blocked::load(conn)?;
    let mut all_routes = contacts::routes_by_person(conn, profile)?;
    let mut contact_rows = Vec::with_capacity(people.len());
    for person in &people {
        let company = person.company_id.and_then(|id| companies.get(&id));
        let domain = company.and_then(|c| c.domain.clone());
        let routes = all_routes.remove(&person.id).unwrap_or_default();
        let do_not_contact = blocked.person(person, &routes, company)?;
        let mut emails = Vec::new();
        let mut checks = Vec::new();
        let mut consents = Vec::new();
        let mut other = Vec::new();
        if !do_not_contact {
            for route in routes {
                if route.kind != RouteKind::Email {
                    other.push(format!("{}: {}", route_word(route.kind), route.value));
                    continue;
                }
                emails.push(route.value.clone());
                let mut check = check_word(route.result).to_string();
                if let Some(day) = route.checked_on {
                    check.push_str(&format!(" ({day})"));
                }
                checks.push(check);
                if route.consent_source.is_some() || route.consent_on.is_some() {
                    let source = route.consent_source.as_deref().unwrap_or("");
                    let on = route.consent_on.map(|d| d.to_string()).unwrap_or_default();
                    consents.push(match (source.is_empty(), on.is_empty()) {
                        (false, false) => format!("{source} ({on})"),
                        (false, true) => source.to_string(),
                        (true, false) => format!("on {on}"),
                        (true, true) => String::new(),
                    });
                }
            }
        }
        let lead = latest_lead.get(&person.id).copied();
        let deal = match lead {
            Some(lead) => match (lead.deal_minor, lead.deal_currency.as_deref()) {
                (Some(minor), Some(currency)) => deal_value(minor, currency),
                _ => String::new(),
            },
            None => String::new(),
        };
        contact_rows.push(vec![
            person.name.clone(),
            person.role.clone(),
            company.map(|c| c.name.clone()).unwrap_or_default(),
            domain.unwrap_or_default(),
            company.map(|c| c.industry.clone()).unwrap_or_default(),
            company.map(|c| c.size.clone()).unwrap_or_default(),
            person.city.clone(),
            person.country.clone(),
            emails.join("; "),
            checks.join("; "),
            consents.join("; "),
            other.join("; "),
            lead.map(|l| fit_word(l.fit).to_string())
                .unwrap_or_default(),
            lead.map(|l| l.fit_reason.clone()).unwrap_or_default(),
            lead.map(|l| l.why_person.clone()).unwrap_or_default(),
            lead.map(|l| l.guess.clone()).unwrap_or_default(),
            lead.map(|l| status_word(l.status).to_string())
                .unwrap_or_else(|| "No campaign".into()),
            deal,
            bets_by_person
                .get(&person.id)
                .map(|titles| titles.join("; "))
                .unwrap_or_default(),
            if do_not_contact {
                "Yes".into()
            } else {
                String::new()
            },
            person.source_label.clone(),
            person.source_url.clone(),
            person.found_on.to_string(),
        ]);
    }

    let lead_person: HashMap<i64, i64> = all_leads
        .iter()
        .map(|lead| (lead.id, lead.person_id))
        .collect();
    let lead_campaign: HashMap<i64, i64> = all_leads
        .iter()
        .map(|lead| (lead.id, lead.campaign_id))
        .collect();
    let person_names: HashMap<i64, &str> = people
        .iter()
        .map(|person| (person.id, person.name.as_str()))
        .collect();
    let history_headers = [
        "Time",
        "Person",
        "Campaign",
        "What happened",
        "Details",
        "Undone",
    ];
    let mut history_rows = Vec::with_capacity(events.len());
    for event in &events {
        let person_id = event
            .person_id
            .or_else(|| event.lead_id.and_then(|id| lead_person.get(&id).copied()));
        let person_name = person_id
            .and_then(|id| person_names.get(&id).copied())
            .unwrap_or("");
        let bet = event
            .lead_id
            .and_then(|id| lead_campaign.get(&id))
            .and_then(|id| campaign_titles.get(id))
            .map(String::as_str)
            .unwrap_or("");
        history_rows.push(vec![
            event.at.to_string(),
            person_name.to_string(),
            bet.to_string(),
            event_word(event.kind).to_string(),
            event.text.clone(),
            if event.undone {
                "Yes".into()
            } else {
                String::new()
            },
        ]);
    }

    let bet_headers = [
        "Title",
        "Kind",
        "State",
        "Segment",
        "Problem",
        "Buyer",
        "Offer",
        "Proof",
        "Countries",
        "Evidence",
        "Created",
        "Budget approved",
        "Charged",
        "Reserved",
        "Left",
    ];
    let mut bet_rows = Vec::with_capacity(campaigns.len());
    for campaign in &campaigns {
        let budget = lookups::latest_budget(conn, campaign.id)?;
        let charged = lookups::charged_micro(conn, campaign.id)?;
        let reserved = lookups::reserved_micro(conn, campaign.id)?;
        let (approved, left) = match budget {
            // After its plan ended, the limit is only what was charged.
            Some(budget) if crate::service::plans::gave_and_ended(conn, &budget)? => {
                (String::new(), usd(0))
            }
            Some(budget) => (
                usd(budget.limit_micro),
                usd((budget.limit_micro - charged - reserved).max(0)),
            ),
            None => (String::new(), String::new()),
        };
        bet_rows.push(vec![
            campaign.title.clone(),
            campaign_kind_word(campaign.kind).into(),
            campaign_state_word(campaign.state).into(),
            campaign.segment.clone(),
            campaign.problem.clone(),
            campaign.buyer.clone(),
            campaign.offer.clone(),
            campaign.proof.clone(),
            campaign.countries.join(", "),
            campaign.evidence.clone(),
            campaign.created_at.to_string(),
            approved,
            usd(charged),
            usd(reserved),
            left,
        ]);
    }

    let mut workbook = Workbook::new();
    write_sheet(&mut workbook, "Contacts", &contact_headers, &contact_rows)?;
    write_sheet(&mut workbook, "History", &history_headers, &history_rows)?;
    write_sheet(&mut workbook, "Campaigns", &bet_headers, &bet_rows)?;
    workbook.save_to_buffer().map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Campaign, Company, Event, Lead, Person, Profile, ProfileKind, Route};
    use crate::store::contacts::{insert_company, insert_person, insert_route};
    use crate::store::leads::{insert_event, insert_lead};
    use crate::store::profiles::{insert_campaign, insert_profile};
    use jiff::Timestamp;
    use jiff::civil::date;
    use std::io::{Cursor, Read};
    use zip::ZipArchive;

    #[test]
    fn workbook_has_three_sheets_and_no_formulas() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let mut s = Store::open(&path).unwrap();
        let long_text = format!("😀{}🚀tail", "a".repeat(32_764));
        let profile = s
            .write(|tx| {
                let profile = insert_profile(
                    tx,
                    &Profile {
                        id: 0,
                        name: "=1+1".into(),
                        kind: ProfileKind::Agency,
                        sender_name: "Alex Sample".into(),
                        signature: "=1+1".into(),
                        postal_address: "1 Sample Street".into(),
                        weekly_target: 20,
                        calendar_url: None,
                        is_current: true,
                    },
                )?;
                let campaign = insert_campaign(
                    tx,
                    &Campaign {
                        id: 0,
                        profile_id: profile,
                        kind: CampaignKind::Bet,
                        title: "=1+1".into(),
                        state: CampaignState::Running,
                        segment: "=1+1".into(),
                        problem: String::new(),
                        buyer: String::new(),
                        offer: String::new(),
                        proof: String::new(),
                        countries: vec!["Ireland".into()],
                        evidence: String::new(),
                        created_at: Timestamp::from_second(1_800_000_000).unwrap(),
                    },
                )?;
                let company = insert_company(
                    tx,
                    &Company {
                        id: 0,
                        profile_id: profile,
                        name: "=1+1".into(),
                        domain: Some("sample.example".into()),
                        industry: "=1+1".into(),
                        size: "10".into(),
                        city: "Dublin".into(),
                        country: "Ireland".into(),
                    },
                )?;
                let person = insert_person(
                    tx,
                    &Person {
                        id: 0,
                        profile_id: profile,
                        company_id: Some(company),
                        name: "=1+1".into(),
                        role: "=1+1".into(),
                        city: "Dublin".into(),
                        country: "Ireland".into(),
                        source_label: "=1+1".into(),
                        source_url: "https://sample.example/team".into(),
                        found_on: date(2027, 1, 4),
                    },
                )?;
                insert_route(
                    tx,
                    &Route {
                        id: 0,
                        person_id: person,
                        kind: RouteKind::Email,
                        value: "sample@sample.example".into(),
                        result: CheckResult::Valid,
                        checked_on: Some(date(2027, 1, 5)),
                        consent_source: Some("=1+1".into()),
                        consent_on: Some(date(2027, 1, 5)),
                    },
                )?;
                insert_route(
                    tx,
                    &Route {
                        id: 0,
                        person_id: person,
                        kind: RouteKind::Email,
                        value: "opted@sample.example".into(),
                        result: CheckResult::Valid,
                        checked_on: Some(date(2027, 1, 5)),
                        consent_source: None,
                        consent_on: None,
                    },
                )?;
                insert_route(
                    tx,
                    &Route {
                        id: 0,
                        person_id: person,
                        kind: RouteKind::Form,
                        value: "https://sample.example/contact".into(),
                        result: CheckResult::Unchecked,
                        checked_on: None,
                        consent_source: None,
                        consent_on: None,
                    },
                )?;
                let other_company = insert_company(
                    tx,
                    &Company {
                        id: 0,
                        profile_id: profile,
                        name: "Other Co".into(),
                        domain: Some("other.example".into()),
                        industry: String::new(),
                        size: String::new(),
                        city: String::new(),
                        country: "Ireland".into(),
                    },
                )?;
                let other_person = insert_person(
                    tx,
                    &Person {
                        id: 0,
                        profile_id: profile,
                        company_id: Some(other_company),
                        name: "Other Person".into(),
                        role: String::new(),
                        city: String::new(),
                        country: "Ireland".into(),
                        source_label: "Other source".into(),
                        source_url: "https://other.example/team".into(),
                        found_on: date(2027, 1, 4),
                    },
                )?;
                insert_route(
                    tx,
                    &Route {
                        id: 0,
                        person_id: other_person,
                        kind: RouteKind::Email,
                        value: "kept@other.example".into(),
                        result: CheckResult::Valid,
                        checked_on: Some(date(2027, 1, 5)),
                        consent_source: None,
                        consent_on: None,
                    },
                )?;
                let lead = insert_lead(
                    tx,
                    &Lead {
                        id: 0,
                        campaign_id: campaign,
                        person_id: person,
                        status: Status::Ready,
                        status_since: date(2027, 1, 6),
                        fit: Fit::Yes,
                        fit_reason: "=1+1".into(),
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
                insert_event(
                    tx,
                    &Event {
                        id: 0,
                        profile_id: profile,
                        person_id: Some(person),
                        lead_id: Some(lead),
                        kind: EventKind::Note,
                        text: "=1+1".into(),
                        at: Timestamp::from_second(1_800_000_000).unwrap(),
                        before_json: None,
                        undone: false,
                    },
                )?;
                insert_event(
                    tx,
                    &Event {
                        id: 0,
                        profile_id: profile,
                        person_id: Some(person),
                        lead_id: Some(lead),
                        kind: EventKind::Reply,
                        text: long_text.clone(),
                        at: Timestamp::from_second(1_800_000_001).unwrap(),
                        before_json: None,
                        undone: false,
                    },
                )?;
                crate::store::suppression::add(tx, "opted@sample.example", "optout")?;
                Ok(profile)
            })
            .unwrap();
        let bytes = workbook(&mut s, profile, Scope::All).unwrap();
        let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut workbook_xml = String::new();
        let mut all_xml = String::new();
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).unwrap();
            let name = entry.name().unwrap().into_owned();
            if !name.ends_with(".xml") {
                continue;
            }
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            if name == "xl/workbook.xml" {
                workbook_xml = text.clone();
            }
            if name.starts_with("xl/worksheets/sheet") {
                assert!(
                    !text.contains("<f>") && !text.contains("<f ") && !text.contains("<f/"),
                    "{name} contains a formula cell"
                );
            }
            all_xml.push_str(&text);
        }
        for sheet in ["Contacts", "History", "Campaigns"] {
            assert!(
                workbook_xml.contains(&format!("name=\"{sheet}\"")),
                "{sheet}"
            );
        }
        assert!(all_xml.contains("=1+1"));
        assert!(!all_xml.contains("sample@sample.example"));
        assert!(!all_xml.contains("opted@sample.example"));
        assert!(!all_xml.contains("https://sample.example/contact"));
        assert!(all_xml.contains("kept@other.example"));
        let shortened = format!("😀{}…", "a".repeat(32_764));
        assert!(all_xml.contains(&shortened));
        assert!(!all_xml.contains("🚀"));
    }

    #[test]
    fn deal_values_use_minor_units() {
        assert_eq!(deal_value(120_000, "EUR"), "EUR 1200.00");
        assert_eq!(deal_value(500, "JPY"), "JPY 500");
    }
}
