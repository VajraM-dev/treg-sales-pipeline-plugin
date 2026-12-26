//! Every operation. The command line and the dashboard call these and nothing below them.

pub mod bets;
pub mod contacts;
pub mod leads;
pub mod profiles;
pub mod requests;
pub mod today;
pub mod undo;

pub use bets::*;
pub use contacts::*;
pub use leads::*;
pub use profiles::*;
pub use requests::*;
pub use today::*;
pub use undo::*;

use jiff::Timestamp;
use jiff::ToSpan;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Kind};
use crate::model::*;
use crate::rules::{self, CountryRule, CountryRules, Missing};
use crate::store::leads as lead_store;
use crate::store::messages;
use crate::store::profiles as profile_store;
use crate::store::{self, Store, suppression};

pub(crate) fn failure(code: &'static str, message: &str) -> Error {
    Error::new(Kind::Failure, code, message)
}

pub(crate) fn not_found(what: &str) -> Error {
    Error::new(
        Kind::Failure,
        "not_found",
        format!("The {what} could not be found."),
    )
}

pub(crate) fn usage(message: &str) -> Error {
    Error::new(Kind::Usage, "usage", message)
}

pub(crate) fn now() -> Timestamp {
    Timestamp::now()
}

pub(crate) fn utc_date(at: Timestamp) -> Date {
    at.to_zoned_datetime(TimeZone::UTC).date()
}

pub(crate) fn timestamp_for_date(date: Date) -> Timestamp {
    match date.at(0, 0, 0, 0).to_zoned_datetime(TimeZone::UTC) {
        Ok(zoned) => zoned.timestamp(),
        Err(_) => Timestamp::now(),
    }
}

pub(crate) fn profile_or_err(conn: &Connection, id: i64) -> crate::Result<Profile> {
    profile_store::profile(conn, id)?.ok_or_else(|| not_found("profile"))
}

pub(crate) fn campaign_or_err(conn: &Connection, id: i64) -> crate::Result<Campaign> {
    profile_store::campaign(conn, id)?.ok_or_else(|| not_found("bet"))
}

pub(crate) fn person_or_err(conn: &Connection, id: i64) -> crate::Result<Person> {
    crate::store::contacts::person(conn, id)?.ok_or_else(|| not_found("contact"))
}

pub(crate) fn lead_or_err(conn: &Connection, id: i64) -> crate::Result<Lead> {
    lead_store::lead(conn, id)?.ok_or_else(|| not_found("lead"))
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Before {
    pub lead: Option<Lead>,
    pub message: Option<Message>,
}

pub(crate) fn before_state(lead: &Lead, draft: Option<&Message>) -> crate::Result<Value> {
    Ok(serde_json::to_value(Before {
        lead: Some(lead.clone()),
        message: draft.cloned(),
    })?)
}

pub(crate) fn record_event(
    tx: &Transaction,
    profile_id: i64,
    person_id: Option<i64>,
    lead_id: Option<i64>,
    kind: EventKind,
    text: &str,
    before: Option<Value>,
) -> crate::Result<()> {
    record_event_at(
        tx,
        Timestamp::now(),
        profile_id,
        person_id,
        lead_id,
        kind,
        text,
        before,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn record_event_at(
    tx: &Transaction,
    at: Timestamp,
    profile_id: i64,
    person_id: Option<i64>,
    lead_id: Option<i64>,
    kind: EventKind,
    text: &str,
    before: Option<Value>,
) -> crate::Result<()> {
    lead_store::insert_event(
        tx,
        &Event {
            id: 0,
            profile_id,
            person_id,
            lead_id,
            kind,
            text: text.to_string(),
            at,
            before_json: before,
            undone: false,
        },
    )?;
    Ok(())
}

pub(crate) fn bump_revision(tx: &Transaction) -> crate::Result<()> {
    let revision: i64 = store::get_meta(tx, "revision")?
        .and_then(|text| text.parse().ok())
        .unwrap_or(0);
    store::set_meta(tx, "revision", &(revision + 1).to_string())?;
    Ok(())
}

pub(crate) fn usable_rule<'a>(
    person: &Person,
    routes: &[Route],
    rules: &'a CountryRules,
) -> Option<&'a CountryRule> {
    let route = rules::usable_email(person, routes, rules)?;
    rules.rule(&person.country, rules::is_named_address(&route.value))
}

pub(crate) fn explain_missing(missing: &Missing) -> String {
    match missing {
        Missing::Fit => "Missing: a fit".into(),
        Missing::Route => "Missing: an email address".into(),
        Missing::VerifiedEmail => "Missing: verified email".into(),
        Missing::CountryConsent(country) if country.trim().is_empty() => {
            "Missing: their country".into()
        }
        Missing::CountryConsent(country) => {
            format!("{country}: cold email needs consent.")
        }
        Missing::CountryUnknown(country) if country.trim().is_empty() => {
            "Missing: their country".into()
        }
        Missing::CountryUnknown(country) => {
            format!("Check the email rules for {country}.")
        }
        Missing::Source => "Missing: where you found them".into(),
        Missing::Message => "Missing: a message".into(),
    }
}

pub(crate) fn needs_postal(rule: Option<&CountryRule>) -> bool {
    rules::needs_postal_address(rule)
}

pub(crate) fn message_kind(lead: &Lead) -> MessageKind {
    if lead.status == Status::Replied {
        MessageKind::Answer
    } else if lead.sent_count == 0 {
        MessageKind::First
    } else {
        MessageKind::Followup
    }
}

pub(crate) fn message_footer(
    person: &Person,
    rules: &CountryRules,
    profile: &Profile,
    kind: MessageKind,
    usable: Option<&Route>,
) -> Vec<String> {
    if kind == MessageKind::Answer {
        return Vec::new();
    }
    let Some(route) = usable else {
        return Vec::new();
    };
    let rule = rules.rule(&person.country, rules::is_named_address(&route.value));
    let source = if person.source_label.trim().is_empty() {
        person.source_url.as_str()
    } else {
        person.source_label.as_str()
    };
    rules::footer(rule, &profile.sender_name, &profile.postal_address, source)
}

const MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn weekday_short(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Monday => "Mon",
        Weekday::Tuesday => "Tue",
        Weekday::Wednesday => "Wed",
        Weekday::Thursday => "Thu",
        Weekday::Friday => "Fri",
        Weekday::Saturday => "Sat",
        Weekday::Sunday => "Sun",
    }
}

pub(crate) fn format_day_month(date: Date) -> String {
    format!(
        "{} {}",
        date.day(),
        MONTHS_SHORT[(date.month() - 1) as usize]
    )
}

pub(crate) fn format_short_date(date: Date) -> String {
    format!(
        "{} {} {}",
        weekday_short(date.weekday()),
        date.day(),
        MONTHS_SHORT[(date.month() - 1) as usize]
    )
}

fn display_next_step(lead: &Lead, today: Date) -> String {
    if !lead.next_step.trim().is_empty() {
        return lead.next_step.clone();
    }
    match lead.status {
        Status::Ready => "Send first message".to_string(),
        Status::Replied => "Answer today".to_string(),
        Status::Waiting => match lead.due_on {
            None => String::new(),
            Some(due) if lead.sent_count <= 1 => {
                if due == today {
                    "Follow-up 1 of 2, due today".to_string()
                } else if due < today {
                    format!("Follow-up 1 of 2, was due {}", format_short_date(due))
                } else {
                    format!("Follow-up 1 of 2, due {}", format_short_date(due))
                }
            }
            Some(due) if lead.sent_count == 2 => {
                if due == today {
                    "Last follow-up, today".to_string()
                } else if due < today {
                    format!("Last follow-up, was due {}", format_short_date(due))
                } else {
                    format!("Last follow-up, {}", format_short_date(due))
                }
            }
            Some(due) => {
                if due == today {
                    "Wait for a reply, due today".to_string()
                } else if due < today {
                    format!("Wait for a reply, was due {}", format_short_date(due))
                } else {
                    format!("Wait for a reply, due {}", format_short_date(due))
                }
            }
        },
        Status::Meeting => match lead.due_on {
            Some(due) => format!("Call, {}", format_short_date(due)),
            None => "Arrange the meeting".to_string(),
        },
        Status::Snoozed => match lead.due_on {
            Some(due) => format!("Back on {}, or when they reply", format_day_month(due)),
            None => "Back when they reply".to_string(),
        },
        Status::Closed => lead
            .close_reason
            .clone()
            .map(|reason| format!("Closed: {reason}"))
            .unwrap_or_else(|| "Closed".to_string()),
        Status::NotReady => String::new(),
    }
}

fn is_active(status: Status) -> bool {
    matches!(
        status,
        Status::Ready | Status::Waiting | Status::Replied | Status::Meeting | Status::Snoozed
    )
}

pub(crate) fn missing_text(
    lead: &Lead,
    person: &Person,
    routes: &[Route],
    has_draft: bool,
    rules: &CountryRules,
    profile: &Profile,
) -> Option<String> {
    if let Some(missing) = rules::missing(lead, person, routes, has_draft, rules) {
        return Some(explain_missing(&missing));
    }
    let rule = usable_rule(person, routes, rules);
    if needs_postal(rule) && profile.postal_address.trim().is_empty() {
        return Some("Missing: your postal address".into());
    }
    None
}

pub(crate) fn refresh_lead(tx: &Transaction, lead_id: i64, today: Date) -> crate::Result<()> {
    let lead = lead_or_err(tx, lead_id)?;
    let person = person_or_err(tx, lead.person_id)?;
    let routes = load_routes(tx, person.id)?;
    let campaign = campaign_or_err(tx, lead.campaign_id)?;
    let profile = profile_of_campaign(tx, &campaign)?;
    let rules = CountryRules::shipped();
    let has_draft = messages::draft(tx, lead.id)?.is_some();
    let missing = missing_text(&lead, &person, &routes, has_draft, &rules, &profile);
    let suppressed = ready_suppressed(tx, &person, &routes)?;
    match lead.status {
        Status::NotReady => {
            if missing.is_none()
                && !suppressed
                && !company_busy(tx, profile.id, person.company_id, Some(lead.id))?
            {
                let next = rules::change(&lead, Status::Ready, &Detail::None, None, today)?;
                lead_store::update_lead(tx, &next)?;
            }
        }
        Status::Ready => {
            if missing.is_some() || suppressed {
                let next = rules::change(&lead, Status::NotReady, &Detail::None, None, today)?;
                lead_store::update_lead(tx, &next)?;
            }
        }
        Status::Waiting | Status::Replied | Status::Meeting | Status::Snoozed => {
            if rules::usable_email(&person, &routes, &rules).is_none() {
                let next = rules::change(&lead, Status::NotReady, &Detail::None, None, today)?;
                lead_store::update_lead(tx, &next)?;
            }
        }
        Status::Closed => {}
    }
    Ok(())
}

pub(crate) fn refresh_lead_logged(
    tx: &Transaction,
    lead_id: i64,
    today: Date,
) -> crate::Result<()> {
    let before = lead_or_err(tx, lead_id)?;
    refresh_lead(tx, lead_id, today)?;
    let after = lead_or_err(tx, lead_id)?;
    if before.status != after.status {
        let campaign = campaign_or_err(tx, after.campaign_id)?;
        let text = match after.status {
            Status::Ready => "Became ready.",
            Status::NotReady => "Not ready.",
            _ => "Status changed.",
        };
        record_event_at(
            tx,
            timestamp_for_date(today),
            campaign.profile_id,
            Some(after.person_id),
            Some(after.id),
            EventKind::Status,
            text,
            None,
        )?;
    }
    Ok(())
}

pub(crate) fn company_busy(
    conn: &Connection,
    profile_id: i64,
    company_id: Option<i64>,
    exclude_lead: Option<i64>,
) -> crate::Result<bool> {
    let Some(company_id) = company_id else {
        return Ok(false);
    };
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM leads l
         JOIN campaigns c ON c.id = l.campaign_id
         JOIN people p ON p.id = l.person_id
         WHERE c.profile_id = ?1 AND p.company_id = ?2
           AND l.status IN ('ready','waiting','replied','meeting','snoozed')
           AND (?3 IS NULL OR l.id != ?3)",
        params![profile_id, company_id, exclude_lead],
        |r| r.get(0),
    )?;
    Ok(count > 0)
}

pub(crate) fn other_profile_warning(
    conn: &Connection,
    profile_id: i64,
    domain: Option<&str>,
) -> crate::Result<Option<String>> {
    let Some(domain) = domain else {
        return Ok(None);
    };
    if rules::is_shared_domain(domain) {
        return Ok(None);
    }
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM leads l
         JOIN campaigns c ON c.id = l.campaign_id
         JOIN people p ON p.id = l.person_id
         JOIN companies co ON co.id = p.company_id
         WHERE c.profile_id != ?1 AND co.domain = ?2
           AND l.status IN ('ready','waiting','replied','meeting','snoozed')",
        params![profile_id, domain],
        |r| r.get(0),
    )?;
    Ok((count > 0).then(|| "Another profile is already talking to this company.".to_string()))
}

fn visible_event(event: &Event) -> bool {
    !event.undone
        && event.kind != EventKind::Drafted
        && !(event.kind == EventKind::Status && event.text.trim().is_empty())
}

pub(crate) fn sent_title(conn: &Connection, event: &Event) -> String {
    if let Some(lead) = event
        .before_json
        .as_ref()
        .and_then(|value| value.get("lead"))
    {
        let status = lead
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let sent_count = lead.get("sent_count").and_then(Value::as_u64).unwrap_or(0);
        if status == Status::Replied.as_str() {
            return "You sent an answer".into();
        }
        if sent_count == 0 {
            return "You sent the first message".into();
        }
        return format!("You sent follow-up {sent_count}");
    }
    let Some(lead_id) = event.lead_id else {
        return "You sent a message".into();
    };
    let rows: Vec<(MessageKind, Timestamp)> = conn
        .prepare(
            "SELECT kind, sent_at FROM messages
             WHERE lead_id = ?1 AND sent_at IS NOT NULL ORDER BY id",
        )
        .and_then(|mut stmt| {
            let rows = stmt.query_map([lead_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()
        })
        .unwrap_or_default();
    let Some(target) = rows.iter().rposition(|(_, sent_at)| *sent_at == event.at) else {
        return "You sent a message".into();
    };
    let mut followups = 0u32;
    for (kind, _) in rows.iter().take(target + 1) {
        match kind {
            MessageKind::First | MessageKind::Answer => followups = 0,
            MessageKind::Followup => followups += 1,
        }
    }
    match rows[target].0 {
        MessageKind::First => "You sent the first message".into(),
        MessageKind::Answer => "You sent an answer".into(),
        MessageKind::Followup => format!("You sent follow-up {followups}"),
    }
}

pub(crate) fn history_item(
    conn: &Connection,
    event: &Event,
    bet: Option<String>,
) -> crate::Result<HistoryItem> {
    let title = match event.kind {
        EventKind::Found => "Found",
        EventKind::Checked => "Email verified",
        EventKind::Drafted => "Saved a message",
        EventKind::Sent => {
            return Ok(HistoryItem {
                at: event.at,
                bet,
                kind: event.kind,
                title: sent_title(conn, event),
                text: event.text.clone(),
            });
        }
        EventKind::Reply => "They replied",
        EventKind::Meeting => "You set a meeting",
        EventKind::Status => "Status changed",
        EventKind::Skipped => "Skipped for today",
        EventKind::Fit => "Fit updated",
        EventKind::OptOut => "They opted out",
        EventKind::OptOutCorrected => "Opt-out corrected",
        EventKind::Bet => "Bet changed",
        EventKind::Budget => "Budget approved",
        EventKind::Note => "Note",
    }
    .to_string();
    Ok(HistoryItem {
        at: event.at,
        bet,
        kind: event.kind,
        title,
        text: event.text.clone(),
    })
}

/// The lead view shows a short version of each history entry.
fn shorten_history(text: &str) -> String {
    if text.chars().count() <= 80 {
        return text.to_string();
    }
    let mut out: String = text.chars().take(79).collect();
    out.push('…');
    out
}

pub(crate) fn person_history(conn: &Connection, person_id: i64) -> crate::Result<Vec<HistoryItem>> {
    let mut items = Vec::new();
    for event in lead_store::events_for_person(conn, person_id)? {
        if !visible_event(&event) {
            continue;
        }
        let bet = match event.lead_id {
            Some(lead_id) => lead_store::lead(conn, lead_id)?
                .and_then(|lead| {
                    profile_store::campaign(conn, lead.campaign_id)
                        .ok()
                        .flatten()
                })
                .map(|campaign| campaign.title),
            None => None,
        };
        items.push(history_item(conn, &event, bet)?);
    }
    Ok(items)
}

pub(crate) fn view_lead(conn: &Connection, lead_id: i64, today: Date) -> crate::Result<LeadView> {
    let lead = lead_or_err(conn, lead_id)?;
    view_lead_for(conn, &lead, today)
}

pub fn lead(s: &mut Store, lead_id: i64, today: Date) -> crate::Result<LeadView> {
    let conn = s.read();
    let lead = lead_or_err(conn, lead_id)?;
    view_lead_for(conn, &lead, today)
}

pub fn lead_list(
    s: &mut Store,
    profile: i64,
    status: Option<Status>,
    bet: Option<i64>,
    today: Date,
) -> crate::Result<Vec<LeadView>> {
    let conn = s.read();
    profile_or_err(conn, profile)?;
    let mut views = Vec::new();
    for lead in lead_store::leads(conn, profile)? {
        if status.is_some_and(|wanted| lead.status != wanted)
            || bet.is_some_and(|wanted| lead.campaign_id != wanted)
        {
            continue;
        }
        views.push(view_lead_for(conn, &lead, today)?);
    }
    Ok(views)
}

pub(crate) fn view_lead_for(
    conn: &Connection,
    lead: &Lead,
    today: Date,
) -> crate::Result<LeadView> {
    let campaign = campaign_or_err(conn, lead.campaign_id)?;
    let profile = profile_or_err(conn, campaign.profile_id)?;
    let person = person_or_err(conn, lead.person_id)?;
    let routes = crate::store::contacts::routes(conn, person.id)?;
    let company = match person.company_id {
        Some(id) => crate::store::contacts::company(conn, id)?,
        None => None,
    };
    let company_name = company
        .as_ref()
        .map(|company| company.name.clone())
        .unwrap_or_default();
    let signals = match person.company_id {
        Some(id) => crate::store::contacts::signals(conn, id)?,
        None => Vec::new(),
    };
    let signal = signals.first().cloned();
    let reason_now = rules::has_reason_now(&signals, today);
    let rules = CountryRules::shipped();
    let draft = messages::draft(conn, lead.id)?;
    let has_draft = draft.is_some();
    let usable = rules::usable_email(&person, &routes, &rules);
    let missing = if lead.status == Status::NotReady
        || (lead.status != Status::Closed
            && message_kind(lead) != MessageKind::Answer
            && usable.is_none())
    {
        missing_text(lead, &person, &routes, has_draft, &rules, &profile)
    } else {
        None
    };
    let chosen_id = usable.map(|route| route.id);
    let email = usable.map(|route| route.value.clone());
    let rule =
        usable.and_then(|route| rules.rule(&person.country, rules::is_named_address(&route.value)));
    let checks = match rule {
        Some(rule) => {
            let mut checks = rule.conditions.clone();
            if !rule.note.trim().is_empty() {
                checks.push(rule.note.clone());
            }
            checks
        }
        None => Vec::new(),
    };
    let kind = message_kind(lead);
    let message = draft.as_ref().map(|draft| {
        let footer = message_footer(&person, &rules, &profile, kind, usable);
        MessageView {
            kind,
            body: draft.body.clone(),
            fact_text: draft.fact_text.clone(),
            footer,
        }
    });
    let events = lead_store::events_for_lead(conn, lead.id)?;
    let active_events: Vec<&Event> = events.iter().filter(|event| visible_event(event)).collect();
    let newest_reply = active_events
        .iter()
        .find(|event| event.kind == EventKind::Reply);
    let newest_sent_id = active_events
        .iter()
        .filter(|event| event.kind == EventKind::Sent)
        .map(|event| event.id)
        .max();
    let reply = newest_reply
        .filter(|event| newest_sent_id.is_none_or(|sent| event.id > sent))
        .map(|event| ReplyView {
            text: event.text.clone(),
            at: event.at,
        });
    let line = match lead.status {
        Status::Replied => "They replied".to_string(),
        Status::Waiting => match lead.due_on {
            Some(due) if due <= today => {
                if lead.sent_count <= 1 {
                    "No reply after 4 working days".to_string()
                } else {
                    "No reply after 5 working days".to_string()
                }
            }
            _ => "Waiting for a reply".to_string(),
        },
        Status::Ready => {
            if let Some(signal) = &signal
                && !signal.fact.trim().is_empty()
            {
                signal.fact.clone()
            } else if !lead.fit_reason.trim().is_empty() {
                lead.fit_reason.clone()
            } else {
                "Ready to send".to_string()
            }
        }
        Status::Meeting => "Meeting set".to_string(),
        Status::Snoozed => "Snoozed".to_string(),
        Status::Closed => lead
            .close_reason
            .clone()
            .unwrap_or_else(|| "Closed".to_string()),
        Status::NotReady => missing.clone().unwrap_or_else(|| "Not ready".to_string()),
    };
    let next_step = display_next_step(lead, today);
    let mut history = Vec::new();
    for event in &active_events {
        let mut item = history_item(conn, event, Some(campaign.title.clone()))?;
        item.text = shorten_history(&item.text);
        history.push(item);
    }
    let mut routes = routes;
    if let Some(chosen) = chosen_id
        && let Some(position) = routes.iter().position(|route| route.id == chosen)
        && position > 0
    {
        let route = routes.remove(position);
        routes.insert(0, route);
    }
    Ok(LeadView {
        lead_id: lead.id,
        person_id: person.id,
        campaign_id: campaign.id,
        bet: campaign.title,
        name: person.name,
        role: person.role,
        company: company_name,
        city: person.city,
        country: person.country,
        status: lead.status,
        status_since: lead.status_since,
        line,
        next_step,
        due_on: lead.due_on,
        missing,
        fit: lead.fit,
        fit_reason: lead.fit_reason.clone(),
        why_person: lead.why_person.clone(),
        guess: lead.guess.clone(),
        signal,
        reason_now,
        email,
        routes,
        reply,
        message,
        checks,
        close_reason: lead.close_reason.clone(),
        deal_minor: lead.deal_minor,
        deal_currency: lead.deal_currency.clone(),
        history,
    })
}

pub(crate) fn view_contact(conn: &Connection, person_id: i64) -> crate::Result<ContactView> {
    let person = person_or_err(conn, person_id)?;
    let company = match person.company_id {
        Some(id) => crate::store::contacts::company(conn, id)?,
        None => None,
    };
    let routes = crate::store::contacts::routes(conn, person.id)?;
    let person_leads: Vec<Lead> = lead_store::leads(conn, person.profile_id)?
        .into_iter()
        .filter(|lead| lead.person_id == person.id)
        .collect();
    let newest = person_leads.iter().max_by_key(|lead| lead.id);
    let row = contact_row(conn, &person, company.as_ref(), &person_leads)?;
    let signals = match person.company_id {
        Some(id) => crate::store::contacts::signals(conn, id)?,
        None => Vec::new(),
    };
    let events = lead_store::events_for_person(conn, person.id)?;
    let latest_optout = events
        .iter()
        .filter(|event| {
            !event.undone && matches!(event.kind, EventKind::OptOut | EventKind::OptOutCorrected)
        })
        .max_by_key(|event| event.id);
    let opted_out_on = match latest_optout {
        Some(event) if event.kind == EventKind::OptOut => Some(utc_date(event.at)),
        _ => None,
    };
    let domain = company.as_ref().and_then(|c| c.domain.clone());
    let warning = other_profile_warning(conn, person.profile_id, domain.as_deref())?;
    let mut leads = Vec::new();
    let mut ordered: Vec<&Lead> = person_leads.iter().collect();
    ordered.sort_by(|a, b| {
        let ca = profile_store::campaign(conn, a.campaign_id)
            .ok()
            .flatten()
            .map(|c| (c.created_at, c.id));
        let cb = profile_store::campaign(conn, b.campaign_id)
            .ok()
            .flatten()
            .map(|c| (c.created_at, c.id));
        cb.cmp(&ca)
    });
    for lead in ordered {
        let bet = profile_store::campaign(conn, lead.campaign_id)?
            .map(|c| c.title)
            .unwrap_or_default();
        let has_message = !messages::messages(conn, lead.id)?.is_empty();
        leads.push(ContactLead {
            lead_id: lead.id,
            campaign_id: lead.campaign_id,
            bet,
            status: lead.status,
            has_message,
        });
    }
    let history = person_history(conn, person.id)?;
    Ok(ContactView {
        row,
        domain,
        fit: newest.map(|lead| lead.fit),
        fit_reason: newest
            .map(|lead| lead.fit_reason.clone())
            .unwrap_or_default(),
        routes,
        signals,
        source_label: person.source_label,
        source_url: person.source_url,
        found_on: person.found_on,
        opted_out_on,
        warning,
        leads,
        history,
    })
}

pub(crate) fn contact_row(
    conn: &Connection,
    person: &Person,
    company: Option<&Company>,
    person_leads: &[Lead],
) -> crate::Result<ContactRow> {
    let leads = person_leads;
    let mut bet_order: Vec<(Timestamp, i64, String)> = Vec::new();
    for lead in leads {
        if let Some(campaign) = profile_store::campaign(conn, lead.campaign_id)? {
            bet_order.push((campaign.created_at, campaign.id, campaign.title));
        }
    }
    bet_order.sort_by(|a, b| b.cmp(a));
    let bets = bet_order.into_iter().map(|(_, _, title)| title).collect();
    let last: Option<Timestamp> = conn
        .query_row(
            "SELECT m.sent_at FROM messages m JOIN leads l ON l.id = m.lead_id
             WHERE l.person_id = ?1 AND m.sent_at IS NOT NULL
             ORDER BY m.sent_at DESC, m.id DESC LIMIT 1",
            [person.id],
            |r| r.get(0),
        )
        .optional()?;
    let last_contact = last.map(utc_date);
    let routes = crate::store::contacts::routes(conn, person.id)?;
    let blocked = ready_suppressed(conn, person, &routes)?;
    let newest = leads.iter().max_by_key(|lead| lead.id);
    let state = if blocked {
        ContactState::DoNotContact
    } else {
        match newest {
            None => ContactState::NoBet,
            Some(lead) if lead.fit == Fit::No => ContactState::NotAFit,
            Some(lead) => match lead.status {
                Status::NotReady => ContactState::NotReady,
                Status::Ready => ContactState::Ready,
                Status::Waiting => ContactState::Waiting,
                Status::Replied => ContactState::Replied,
                Status::Meeting => ContactState::Meeting,
                Status::Snoozed => ContactState::Snoozed,
                Status::Closed => ContactState::Closed,
            },
        }
    };
    let today = crate::today();
    let old = person.found_on < today - 1.year();
    let suggest_delete = last_contact.is_none() && old;
    Ok(ContactRow {
        person_id: person.id,
        name: person.name.clone(),
        role: person.role.clone(),
        company: company.map(|c| c.name.clone()).unwrap_or_default(),
        industry: company.map(|c| c.industry.clone()).unwrap_or_default(),
        size: company.map(|c| c.size.clone()).unwrap_or_default(),
        city: person.city.clone(),
        country: person.country.clone(),
        bets,
        last_contact,
        state,
        suggest_delete,
    })
}

pub(crate) fn budget_view(
    conn: &Connection,
    campaign_id: i64,
) -> crate::Result<Option<BudgetView>> {
    let Some(budget) = crate::store::lookups::latest_budget(conn, campaign_id)? else {
        return Ok(None);
    };
    let charged = crate::store::lookups::charged_micro(conn, campaign_id)?;
    let reserved = crate::store::lookups::reserved_micro(conn, campaign_id)?;
    Ok(Some(BudgetView {
        campaign_id,
        approved_micro: budget.limit_micro,
        charged_micro: charged,
        reserved_micro: reserved,
        left_micro: budget.limit_micro - charged - reserved,
    }))
}

pub(crate) fn bet_view(conn: &Connection, campaign: &Campaign) -> crate::Result<BetView> {
    let leads = lead_store::leads_in_campaign(conn, campaign.id)?;
    let contacted = leads.iter().filter(|lead| lead.sent_count > 0).count() as u32;
    let replied: i64 = conn.query_row(
        "SELECT count(DISTINCT e.lead_id) FROM events e
         JOIN leads l ON l.id = e.lead_id
         WHERE l.campaign_id = ?1 AND e.kind = 'reply' AND e.undone = 0",
        [campaign.id],
        |r| r.get(0),
    )?;
    let meetings: i64 = conn.query_row(
        "SELECT count(DISTINCT e.lead_id) FROM events e
         JOIN leads l ON l.id = e.lead_id
         WHERE l.campaign_id = ?1 AND e.kind = 'meeting' AND e.undone = 0",
        [campaign.id],
        |r| r.get(0),
    )?;
    let mut stmt = conn.prepare(
        "SELECT e.text FROM events e JOIN leads l ON l.id = e.lead_id
         WHERE l.campaign_id = ?1 AND e.kind = 'reply' AND e.text != '' AND e.undone = 0
         ORDER BY e.id",
    )?;
    let said: Vec<String> = stmt
        .query_map([campaign.id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let verdict = if contacted < 50 {
        Verdict::TooEarly
    } else {
        Verdict::EnoughToReview
    };
    let to_go = 50u32.saturating_sub(contacted);
    Ok(BetView {
        campaign_id: campaign.id,
        title: campaign.title.clone(),
        state: campaign.state,
        segment: campaign.segment.clone(),
        problem: campaign.problem.clone(),
        buyer: campaign.buyer.clone(),
        offer: campaign.offer.clone(),
        proof: campaign.proof.clone(),
        countries: campaign.countries.clone(),
        evidence: campaign.evidence.clone(),
        contacted,
        replied: replied as u32,
        meetings: meetings as u32,
        verdict,
        to_go,
        said,
        budget: budget_view(conn, campaign.id)?,
    })
}

pub(crate) fn profile_of_campaign(
    conn: &Connection,
    campaign: &Campaign,
) -> crate::Result<Profile> {
    profile_or_err(conn, campaign.profile_id)
}

pub(crate) fn load_routes(conn: &Connection, person_id: i64) -> crate::Result<Vec<Route>> {
    crate::store::contacts::routes(conn, person_id)
}

pub(crate) fn suppress_person(tx: &Transaction, person: &Person, kind: &str) -> crate::Result<()> {
    let routes = crate::store::contacts::routes(tx, person.id)?;
    for route in routes {
        if route.kind == RouteKind::Email {
            crate::store::suppression::add(tx, &route.value, kind)?;
        }
    }
    if let Some(company_id) = person.company_id
        && let Some(company) = crate::store::contacts::company(tx, company_id)?
        && let Some(domain) = company.domain.as_deref()
        && !rules::is_shared_domain(domain)
    {
        crate::store::suppression::add(tx, domain, kind)?;
    }
    Ok(())
}

pub(crate) fn active_opt_out(conn: &Connection, person_id: i64) -> crate::Result<bool> {
    let mut latest: Option<Event> = None;
    for event in lead_store::events_for_person(conn, person_id)? {
        if event.undone || !matches!(event.kind, EventKind::OptOut | EventKind::OptOutCorrected) {
            continue;
        }
        if latest.as_ref().is_none_or(|current| event.id > current.id) {
            latest = Some(event);
        }
    }
    Ok(latest.is_some_and(|event| event.kind == EventKind::OptOut))
}

pub(crate) fn company_blocked(
    conn: &Connection,
    name: Option<&str>,
    domain: Option<&str>,
) -> crate::Result<bool> {
    let name = name.map(str::trim).filter(|value| !value.is_empty());
    let domain = domain.map(str::trim).filter(|value| !value.is_empty());
    let mut domains: Vec<String> = Vec::new();
    if let Some(domain) = domain {
        domains.push(domain.to_ascii_lowercase());
    }
    if let Some(name) = name
        && let Ok(normalized) = rules::normalize_domain(name)
        && !rules::is_shared_domain(&normalized)
    {
        domains.push(normalized);
    }
    let mut stmt = conn.prepare("SELECT name, domain FROM companies")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
    })?;
    for row in rows {
        let (other_name, other_domain) = row?;
        let other_name = other_name.trim();
        let other_domain = other_domain.unwrap_or_default();
        let other_domain = other_domain.trim();
        let matches = name.is_some_and(|value| {
            other_name.eq_ignore_ascii_case(value) || other_domain.eq_ignore_ascii_case(value)
        }) || domain.is_some_and(|value| {
            other_domain.eq_ignore_ascii_case(value) || other_name.eq_ignore_ascii_case(value)
        });
        if matches && !other_domain.is_empty() && !rules::is_shared_domain(other_domain) {
            domains.push(other_domain.to_ascii_lowercase());
        }
    }
    domains.sort();
    domains.dedup();
    for value in &domains {
        if suppression::hit(conn, &[value.as_str()])? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn same_company(
    target_name: Option<&str>,
    target_domain: Option<&str>,
    other_name: Option<&str>,
    other_domain: Option<&str>,
) -> bool {
    let target_name = target_name.map(str::trim).filter(|value| !value.is_empty());
    let target_domain = target_domain
        .map(str::trim)
        .filter(|value| !value.is_empty() && !rules::is_shared_domain(value));
    let other_name = other_name.map(str::trim).filter(|value| !value.is_empty());
    let other_domain = other_domain
        .map(str::trim)
        .filter(|value| !value.is_empty() && !rules::is_shared_domain(value));
    if target_name.is_none() && target_domain.is_none() {
        return false;
    }
    if other_name.is_none() && other_domain.is_none() {
        return false;
    }
    if let (Some(left), Some(right)) = (target_domain, other_domain)
        && left.eq_ignore_ascii_case(right)
    {
        return true;
    }
    if let (Some(left), Some(right)) = (target_name, other_name)
        && left.eq_ignore_ascii_case(right)
    {
        return true;
    }
    if let (Some(left), Some(right)) = (target_name, other_domain)
        && left.eq_ignore_ascii_case(right)
    {
        return true;
    }
    if let (Some(left), Some(right)) = (target_domain, other_name)
        && left.eq_ignore_ascii_case(right)
    {
        return true;
    }
    false
}

pub(crate) fn matching_opted_out_person(
    conn: &Connection,
    name: &str,
    company_name: Option<&str>,
    company_domain: Option<&str>,
) -> crate::Result<bool> {
    matching_person(conn, name, company_name, company_domain, true)
}

pub(crate) fn matching_person_exists(
    conn: &Connection,
    name: &str,
    company_name: Option<&str>,
    company_domain: Option<&str>,
) -> crate::Result<bool> {
    matching_person(conn, name, company_name, company_domain, false)
}

fn matching_person(
    conn: &Connection,
    name: &str,
    company_name: Option<&str>,
    company_domain: Option<&str>,
    opted_out_only: bool,
) -> crate::Result<bool> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(false);
    }
    let mut stmt = conn.prepare(
        "SELECT p.id, p.name, c.name, c.domain FROM people p
         LEFT JOIN companies c ON c.id = p.company_id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    let mut rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    for (person_id, other_name, other_company, other_domain) in rows.drain(..) {
        if !other_name.trim().eq_ignore_ascii_case(name) {
            continue;
        }
        if !same_company(
            company_name,
            company_domain,
            other_company.as_deref(),
            other_domain.as_deref(),
        ) {
            continue;
        }
        if !opted_out_only || active_opt_out(conn, person_id)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn ready_suppressed(
    conn: &Connection,
    person: &Person,
    routes: &[Route],
) -> crate::Result<bool> {
    let mut values: Vec<String> = Vec::new();
    for route in routes
        .iter()
        .filter(|route| route.kind == RouteKind::Email && route.result != CheckResult::Invalid)
    {
        let value = route.value.trim();
        if value.is_empty() {
            continue;
        }
        values.push(value.to_string());
        if let Some((_, host)) = value.rsplit_once('@') {
            let domain = host.trim().to_lowercase();
            if !domain.is_empty() && !rules::is_shared_domain(&domain) {
                values.push(domain);
            }
        }
    }
    let company = match person.company_id {
        Some(company_id) => crate::store::contacts::company(conn, company_id)?,
        None => None,
    };
    if let Some(company) = &company
        && let Some(domain) = &company.domain
        && !rules::is_shared_domain(domain)
    {
        values.push(domain.clone());
    }
    if !values.is_empty() {
        let refs: Vec<&str> = values.iter().map(String::as_str).collect();
        if suppression::hit(conn, &refs)? {
            return Ok(true);
        }
    }
    if let Some(company) = &company
        && company_blocked(conn, Some(&company.name), company.domain.as_deref())?
    {
        return Ok(true);
    }
    if active_opt_out(conn, person.id)? {
        return Ok(true);
    }
    let company_name = company.as_ref().map(|company| company.name.as_str());
    let company_domain = company
        .as_ref()
        .and_then(|company| company.domain.as_deref());
    if matching_opted_out_person(conn, &person.name, company_name, company_domain)? {
        return Ok(true);
    }
    Ok(false)
}

pub(crate) fn affected_person_ids(conn: &Connection, target: &Person) -> crate::Result<Vec<i64>> {
    let target_routes = crate::store::contacts::routes(conn, target.id)?;
    let target_emails: Vec<String> = target_routes
        .iter()
        .filter(|route| route.kind == RouteKind::Email)
        .map(|route| route.value.trim().to_lowercase())
        .filter(|value| !value.is_empty())
        .collect();
    let target_domain = match target.company_id {
        Some(company_id) => crate::store::contacts::company(conn, company_id)?
            .and_then(|company| company.domain)
            .map(|domain| domain.trim().to_lowercase())
            .filter(|domain| !domain.is_empty() && !rules::is_shared_domain(domain)),
        None => None,
    };
    let mut ids = std::collections::BTreeSet::new();
    ids.insert(target.id);
    for profile in profile_store::profiles(conn)? {
        for person in crate::store::contacts::people(conn, profile.id)? {
            if person.id == target.id {
                continue;
            }
            let routes = crate::store::contacts::routes(conn, person.id)?;
            let email_match = routes.iter().any(|route| {
                route.kind == RouteKind::Email
                    && target_emails.contains(&route.value.trim().to_lowercase())
            });
            let domain_match = match &target_domain {
                Some(domain) => {
                    let company_match = match person.company_id {
                        Some(company_id) => crate::store::contacts::company(conn, company_id)?
                            .and_then(|company| company.domain)
                            .is_some_and(|other| other.trim().to_lowercase() == *domain),
                        None => false,
                    };
                    company_match
                        || routes.iter().any(|route| {
                            route.kind == RouteKind::Email
                                && route
                                    .value
                                    .trim()
                                    .rsplit_once('@')
                                    .is_some_and(|(_, host)| host.to_lowercase() == *domain)
                        })
                }
                None => false,
            };
            if email_match || domain_match {
                ids.insert(person.id);
            }
        }
    }
    Ok(ids.into_iter().collect())
}

pub(crate) fn opt_out_person_except(
    tx: &Transaction,
    person: &Person,
    today: Date,
    skip_lead: Option<i64>,
) -> crate::Result<()> {
    suppress_person(tx, person, "optout")?;
    record_event_at(
        tx,
        timestamp_for_date(today),
        person.profile_id,
        Some(person.id),
        None,
        EventKind::OptOut,
        "",
        None,
    )?;
    let affected = affected_person_ids(tx, person)?;
    for profile in profile_store::profiles(tx)? {
        for lead in lead_store::leads(tx, profile.id)? {
            if Some(lead.id) == skip_lead
                || !affected.contains(&lead.person_id)
                || !is_active(lead.status)
            {
                continue;
            }
            let next = rules::change(
                &lead,
                Status::Closed,
                &Detail::Lost {
                    reason: "Opted out".into(),
                },
                None,
                today,
            )?;
            lead_store::update_lead(tx, &next)?;
            record_event_at(
                tx,
                timestamp_for_date(today),
                profile.id,
                Some(lead.person_id),
                Some(lead.id),
                EventKind::Status,
                "Opted out",
                None,
            )?;
        }
    }
    Ok(())
}

pub(crate) fn opt_out_person(tx: &Transaction, person: &Person, today: Date) -> crate::Result<()> {
    opt_out_person_except(tx, person, today, None)
}

pub(crate) fn remove_suppressions(tx: &Transaction, person: &Person) -> crate::Result<()> {
    let routes = crate::store::contacts::routes(tx, person.id)?;
    let mut values: Vec<String> = routes
        .into_iter()
        .filter(|route| route.kind == RouteKind::Email)
        .map(|route| route.value)
        .collect();
    if let Some(company_id) = person.company_id
        && let Some(company) = crate::store::contacts::company(tx, company_id)?
        && let Some(domain) = company.domain
        && !rules::is_shared_domain(&domain)
    {
        values.push(domain);
    }
    let refs: Vec<&str> = values.iter().map(String::as_str).collect();
    crate::store::suppression::remove(tx, &refs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service;
    use crate::store::Store;
    use jiff::civil::date;

    const TODAY: Date = date(2027, 1, 12);

    #[test]
    fn undone_events_do_not_count_or_show() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        let profile = service::create_profile(
            &mut s,
            NewProfile {
                name: "A".into(),
                kind: ProfileKind::Agency,
                sender_name: "Alex Sample".into(),
                signature: "Alex Sample".into(),
                postal_address: "1 Sample Street, Dublin, Ireland".into(),
                weekly_target: None,
                calendar_url: None,
            },
        )
        .unwrap()
        .id;
        let bet = service::create_bet(
            &mut s,
            profile,
            NewBet {
                title: "Orders".into(),
                countries: vec!["Ireland".into()],
                ..NewBet::default()
            },
        )
        .unwrap()
        .campaign_id;
        service::approve_budget(&mut s, bet, 1_000_000, "dashboard").unwrap();
        service::set_bet_state(&mut s, bet, CampaignState::Running).unwrap();
        let person = service::add_contact(
            &mut s,
            profile,
            NewContact {
                name: "Ines Fabre".into(),
                role: "Operations Director".into(),
                city: "Dublin".into(),
                country: "Ireland".into(),
                company: "Kestrel Foods".into(),
                domain: Some("kestrelfoods.example".into()),
                industry: String::new(),
                size: String::new(),
                routes: vec![NewRoute {
                    kind: RouteKind::Email,
                    value: "ines@kestrelfoods.example".into(),
                    checked: Some((CheckResult::Valid, date(2027, 1, 11))),
                    consent_source: Some("Asked us to write".into()),
                    consent_on: Some(date(2027, 1, 10)),
                }],
                signals: vec![],
                source_label: "Directory".into(),
                source_url: "https://directory.example/team".into(),
                found_on: date(2027, 1, 8),
            },
        )
        .unwrap()
        .row
        .person_id;
        let lead = service::use_in_bet(&mut s, person, bet, TODAY)
            .unwrap()
            .lead_id;
        service::set_fit(&mut s, lead, Fit::Yes, "Fit", "", "").unwrap();
        service::save_message(&mut s, lead, "Hi, a question.", "").unwrap();
        service::mark_sent(&mut s, lead, TODAY).unwrap();
        service::change_status(
            &mut s,
            lead,
            Status::Replied,
            Detail::Reply {
                kind: ReplyKind::Question,
                text: "How does it work?".into(),
                until: None,
            },
            TODAY,
        )
        .unwrap();

        let state = service::state(&mut s, profile, TODAY).unwrap();
        assert_eq!((state.week.sent, state.week.replies), (1, 1));
        let bets = service::bets(&mut s, profile).unwrap();
        assert_eq!(bets.bets[0].replied, 1);
        assert_eq!(bets.bets[0].said, vec!["How does it work?"]);

        service::undo(&mut s, profile).unwrap();
        let state = service::state(&mut s, profile, TODAY).unwrap();
        assert_eq!((state.week.sent, state.week.replies), (1, 0));
        let bets = service::bets(&mut s, profile).unwrap();
        assert_eq!(bets.bets[0].replied, 0);
        assert!(bets.bets[0].said.is_empty());
        let view = view_lead(s.read(), lead, TODAY).unwrap();
        assert!(view.reply.is_none());
        assert!(
            view.history
                .iter()
                .all(|item| item.kind != EventKind::Reply)
        );
        let contact = service::contact(&mut s, person).unwrap();
        assert!(
            contact
                .history
                .iter()
                .all(|item| item.kind != EventKind::Reply)
        );

        service::undo(&mut s, profile).unwrap();
        let state = service::state(&mut s, profile, TODAY).unwrap();
        assert_eq!(state.week.sent, 0);
        let view = view_lead(s.read(), lead, TODAY).unwrap();
        assert!(view.history.iter().all(|item| item.kind != EventKind::Sent));
        let bets = service::bets(&mut s, profile).unwrap();
        assert_eq!(bets.bets[0].contacted, 0);
    }
    #[test]
    fn a_past_due_followup_says_when_it_was_due() {
        let lead = Lead {
            id: 1,
            campaign_id: 1,
            person_id: 1,
            status: Status::Waiting,
            status_since: date(2026, 12, 18),
            fit: Fit::Yes,
            fit_reason: String::new(),
            why_person: String::new(),
            guess: String::new(),
            next_step: String::new(),
            due_on: Some(date(2026, 12, 24)),
            skip_until: None,
            snoozed_from: None,
            sent_count: 1,
            close_reason: None,
            deal_minor: None,
            deal_currency: None,
        };
        assert_eq!(
            display_next_step(&lead, TODAY),
            "Follow-up 1 of 2, was due Thu 24 Dec"
        );
    }
}
