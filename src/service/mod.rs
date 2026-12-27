//! Every operation. The command line and the dashboard call these and nothing below them.

pub mod bets;
mod blocked;
pub mod contacts;
pub mod leads;
pub mod plans;
pub mod profiles;
pub mod requests;
pub mod today;
pub mod undo;

pub use bets::*;
pub use contacts::*;
pub use leads::*;
pub use plans::*;
pub use profiles::*;
pub use requests::*;
pub use today::*;
pub use undo::*;

use std::collections::{BTreeSet, HashMap, HashSet};

use jiff::Timestamp;
use jiff::ToSpan;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use rusqlite::{Connection, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Kind};
use crate::model::*;
use crate::rules::{self, CountryRule, CountryRules, Missing};
use crate::store::contacts as contact_store;
use crate::store::leads as lead_store;
use crate::store::messages;
use crate::store::profiles as profile_store;
use crate::store::{Store, suppression};

pub(crate) use blocked::{Blocked, company_of, ready_suppressed, same_people};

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
    profile_store::campaign(conn, id)?.ok_or_else(|| not_found("campaign"))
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
        Missing::ValidEmail => "Missing: another email address, what was found is invalid".into(),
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

/// Starts the history entry for a bounced address, which follows it.
pub(crate) const BOUNCED: &str = "Email bounced: ";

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
    if rules::needs_postal_address(rule) && profile.postal_address.trim().is_empty() {
        return Some("Missing: your postal address".into());
    }
    None
}

/// What Not ready shows, or why a message cannot be sent in another status. A complete lead can still
/// wait for a colleague.
#[allow(clippy::too_many_arguments)]
fn shown_missing(
    lead: &Lead,
    person: &Person,
    routes: &[Route],
    has_draft: bool,
    rules: &CountryRules,
    profile: &Profile,
    colleague: Option<&str>,
    blocked: bool,
) -> Option<String> {
    if blocked && lead.status == Status::NotReady {
        return Some("On the do-not-contact list".into());
    }
    let text = || missing_text(lead, person, routes, has_draft, rules, profile);
    match lead.status {
        Status::NotReady => text()
            .or_else(|| colleague.map(|name| format!("Waiting for {name} at the same company"))),
        Status::Closed => None,
        _ if message_kind(lead) != MessageKind::Answer
            && rules::usable_email(person, routes, rules).is_none() =>
        {
            text()
        }
        _ => None,
    }
}

/// Saves a changed lead. One that is no longer active makes room for a colleague.
pub(crate) fn save_lead(
    tx: &Transaction,
    old: &Lead,
    next: &Lead,
    today: Date,
) -> crate::Result<()> {
    lead_store::update_lead(tx, next)?;
    if is_active(old.status) && !is_active(next.status) {
        let person = person_or_err(tx, next.person_id)?;
        free_company(tx, person.company_id, Some(next.id), today)?;
    }
    Ok(())
}

/// Lets a complete lead at this company become Ready.
pub(crate) fn free_company(
    tx: &Transaction,
    company_id: Option<i64>,
    except: Option<i64>,
    today: Date,
) -> crate::Result<()> {
    let Some(company_id) = company_id else {
        return Ok(());
    };
    for lead in lead_store::leads_at_company(tx, company_id)? {
        if lead.status == Status::NotReady && Some(lead.id) != except {
            refresh_lead_logged(tx, lead.id, today)?;
        }
    }
    Ok(())
}

/// Moves a lead between Not ready and Ready to match what is missing.
pub(crate) fn refresh_lead(tx: &Transaction, lead_id: i64, today: Date) -> crate::Result<()> {
    let lead = lead_or_err(tx, lead_id)?;
    if !matches!(lead.status, Status::NotReady | Status::Ready) {
        return Ok(());
    }
    let person = person_or_err(tx, lead.person_id)?;
    let routes = contact_store::routes(tx, person.id)?;
    let campaign = campaign_or_err(tx, lead.campaign_id)?;
    let profile = profile_of_campaign(tx, &campaign)?;
    let rules = CountryRules::shipped();
    let has_draft = messages::draft(tx, lead.id)?.is_some();
    let ready = missing_text(&lead, &person, &routes, has_draft, rules, &profile).is_none()
        && (lead.status == Status::Ready
            || busy_colleague(tx, person.company_id, lead.id)?.is_none())
        && !ready_suppressed(tx, &person, &routes)?;
    let to = if ready {
        Status::Ready
    } else {
        Status::NotReady
    };
    if to != lead.status {
        let next = rules::change(&lead, to, &Detail::None, None, today)?;
        save_lead(tx, &lead, &next, today)?;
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
    log_move(tx, &before, today)
}

/// Records a move the program made by itself.
pub(crate) fn log_move(tx: &Transaction, before: &Lead, today: Date) -> crate::Result<()> {
    let after = lead_or_err(tx, before.id)?;
    if before.status == after.status {
        return Ok(());
    }
    let text = if after.status == Status::Ready {
        "Became ready."
    } else {
        "Not ready."
    };
    record_event_at(
        tx,
        timestamp_for_date(today),
        campaign_or_err(tx, after.campaign_id)?.profile_id,
        Some(after.person_id),
        Some(after.id),
        EventKind::Status,
        text,
        None,
    )
}

/// Who holds the one active place at this company, apart from this lead.
pub(crate) fn busy_colleague(
    conn: &Connection,
    company_id: Option<i64>,
    lead_id: i64,
) -> crate::Result<Option<String>> {
    let Some(company_id) = company_id else {
        return Ok(None);
    };
    let active = lead_store::leads_at_company(conn, company_id)?
        .into_iter()
        .find(|lead| lead.id != lead_id && is_active(lead.status));
    match active {
        Some(lead) => Ok(Some(person_or_err(conn, lead.person_id)?.name)),
        None => Ok(None),
    }
}

/// The domains of companies that another profile is already talking to.
fn busy_elsewhere(conn: &Connection, profile_id: i64) -> crate::Result<HashSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT co.domain FROM leads l
         JOIN campaigns c ON c.id = l.campaign_id
         JOIN people p ON p.id = l.person_id
         JOIN companies co ON co.id = p.company_id
         WHERE c.profile_id != ?1 AND co.domain IS NOT NULL
           AND l.status IN ('ready','waiting','replied','meeting','snoozed')",
    )?;
    let rows = stmt.query_map([profile_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn other_profile_warning(busy: &HashSet<String>, domain: Option<&str>) -> Option<String> {
    domain
        .filter(|domain| !rules::is_shared_domain(domain) && busy.contains(*domain))
        .map(|_| "Another profile is already talking to this company.".to_string())
}

/// What every lead view of one profile needs, read once.
pub(crate) struct LeadData {
    pub blocked: Blocked,
    busy: HashSet<String>,
}

impl LeadData {
    pub fn load(conn: &Connection, profile_id: i64) -> crate::Result<LeadData> {
        Ok(LeadData {
            blocked: Blocked::load(conn)?,
            busy: busy_elsewhere(conn, profile_id)?,
        })
    }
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
        EventKind::Bet => "Campaign changed",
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
    let profile_id = campaign_or_err(conn, lead.campaign_id)?.profile_id;
    view_lead_for(conn, &lead, today, &LeadData::load(conn, profile_id)?)
}

pub fn lead(s: &mut Store, lead_id: i64, today: Date) -> crate::Result<LeadView> {
    let conn = s.read();
    view_lead(conn, lead_id, today)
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
    let data = LeadData::load(conn, profile)?;
    let mut views = Vec::new();
    for lead in lead_store::leads(conn, profile)? {
        if status.is_some_and(|wanted| lead.status != wanted)
            || bet.is_some_and(|wanted| lead.campaign_id != wanted)
        {
            continue;
        }
        views.push(view_lead_for(conn, &lead, today, &data)?);
    }
    Ok(views)
}

pub(crate) fn view_lead_for(
    conn: &Connection,
    lead: &Lead,
    today: Date,
    data: &LeadData,
) -> crate::Result<LeadView> {
    let campaign = campaign_or_err(conn, lead.campaign_id)?;
    let profile = profile_or_err(conn, campaign.profile_id)?;
    let person = person_or_err(conn, lead.person_id)?;
    let routes = crate::store::contacts::routes(conn, person.id)?;
    let company = company_of(conn, &person)?;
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
    let usable = rules::usable_email(&person, &routes, rules);
    let colleague = match lead.status {
        Status::NotReady => busy_colleague(conn, person.company_id, lead.id)?,
        _ => None,
    };
    let missing = shown_missing(
        lead,
        &person,
        &routes,
        has_draft,
        rules,
        &profile,
        colleague.as_deref(),
        data.blocked.person(&person, &routes, company.as_ref())?,
    );
    let chosen_id = usable.map(|route| route.id);
    let email = usable.map(|route| route.value.clone());
    let rule =
        usable.and_then(|route| rules.rule(&person.country, rules::is_named_address(&route.value)));
    let checks = rule.map(|rule| rule.conditions.clone()).unwrap_or_default();
    let rule_note = rule
        .map(|rule| rule.note.trim().to_string())
        .unwrap_or_default();
    let kind = message_kind(lead);
    let message = draft.as_ref().map(|draft| {
        let footer = message_footer(&person, rules, &profile, kind, usable);
        MessageView {
            kind,
            subject: draft.subject.clone(),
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
    let (industry, size, domain) = company
        .map(|company| (company.industry, company.size, company.domain))
        .unwrap_or_default();
    let warning = other_profile_warning(&data.busy, domain.as_deref());
    let why_person = if lead.why_person.trim().is_empty() {
        lead.fit_reason.clone()
    } else {
        lead.why_person.clone()
    };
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
        why_person,
        guess: lead.guess.clone(),
        industry,
        size,
        domain,
        source_label: person.source_label,
        source_url: person.source_url,
        found_on: person.found_on,
        signals,
        warning,
        signal,
        reason_now,
        email,
        routes,
        reply,
        message,
        checks,
        rule_note,
        close_reason: lead.close_reason.clone(),
        deal_minor: lead.deal_minor,
        deal_currency: lead.deal_currency.clone(),
        history,
    })
}

pub(crate) fn view_contact(conn: &Connection, person_id: i64) -> crate::Result<ContactView> {
    let person = person_or_err(conn, person_id)?;
    let company = company_of(conn, &person)?;
    let routes = contact_store::routes(conn, person.id)?;
    let person_leads = lead_store::leads_for_person(conn, person.id)?;
    let newest = person_leads.last();
    let row = RowData::load(conn, person.profile_id)?.row(
        &person,
        company.as_ref(),
        &person_leads,
        &routes,
    )?;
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
    let warning =
        other_profile_warning(&busy_elsewhere(conn, person.profile_id)?, domain.as_deref());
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
        let has_message = messages::draft(conn, lead.id)?.is_some();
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

/// What the contact rows of one profile need, read once.
pub(crate) struct RowData {
    blocked: Blocked,
    campaigns: HashMap<i64, Campaign>,
    last_sent: HashMap<i64, Timestamp>,
}

impl RowData {
    pub fn load(conn: &Connection, profile_id: i64) -> crate::Result<RowData> {
        Ok(RowData {
            blocked: Blocked::load(conn)?,
            campaigns: profile_store::campaigns(conn, profile_id)?
                .into_iter()
                .map(|campaign| (campaign.id, campaign))
                .collect(),
            last_sent: messages::last_sent(conn, profile_id)?,
        })
    }

    /// `leads` are this person's, oldest first.
    pub fn row(
        &self,
        person: &Person,
        company: Option<&Company>,
        leads: &[Lead],
        routes: &[Route],
    ) -> crate::Result<ContactRow> {
        let mut bets: Vec<&Campaign> = leads
            .iter()
            .filter_map(|lead| self.campaigns.get(&lead.campaign_id))
            .collect();
        bets.sort_by_key(|bet| std::cmp::Reverse((bet.created_at, bet.id)));
        let bets = bets.into_iter().map(|bet| bet.title.clone()).collect();
        let last_contact = self.last_sent.get(&person.id).copied().map(utc_date);
        let blocked = self.blocked.person(person, routes, company)?;
        let newest = leads.last();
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
    let plan_ended = plans::gave_and_ended(conn, &budget)?;
    Ok(Some(BudgetView {
        campaign_id,
        approved_micro: budget.limit_micro,
        charged_micro: charged,
        reserved_micro: reserved,
        // An ended plan leaves nothing to spend. Its budget row still needs a limit above 0.
        left_micro: if plan_ended {
            0
        } else {
            (budget.limit_micro - charged - reserved).max(0)
        },
        plan_ended,
    }))
}

pub(crate) fn bet_view(conn: &Connection, campaign: &Campaign) -> crate::Result<BetView> {
    // `sent_count` starts again when a closed lead is reopened, so sent messages count too.
    let contacted: u32 = conn.query_row(
        "SELECT count(*) FROM leads l WHERE l.campaign_id = ?1 AND (l.sent_count > 0 OR EXISTS
         (SELECT 1 FROM messages m WHERE m.lead_id = l.id AND m.sent_at IS NOT NULL))",
        [campaign.id],
        |r| r.get(0),
    )?;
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

/// A person's addresses, and the domains an opt-out blocks with them: their company's, and those of
/// their addresses.
fn opt_out_keys(
    conn: &Connection,
    person: &Person,
) -> crate::Result<(BTreeSet<String>, BTreeSet<String>)> {
    let emails: BTreeSet<String> = contact_store::routes(conn, person.id)?
        .into_iter()
        .filter(|route| route.kind == RouteKind::Email)
        .map(|route| route.value.trim().to_lowercase())
        .collect();
    let mut domains: BTreeSet<String> = emails
        .iter()
        .filter_map(|email| rules::email_domain(email))
        .collect();
    if let Some(domain) = company_of(conn, person)?.and_then(|company| company.domain)
        && !rules::is_shared_domain(&domain)
    {
        domains.insert(domain.trim().to_lowercase());
    }
    Ok((emails, domains))
}

/// This person, and everyone an opt-out by them stops, in every profile.
pub(crate) fn affected_person_ids(
    conn: &Connection,
    target: &Person,
) -> crate::Result<BTreeSet<i64>> {
    let (emails, domains) = opt_out_keys(conn, target)?;
    let mut ids = BTreeSet::from([target.id]);
    for email in &emails {
        ids.extend(contact_store::people_with_email(conn, email)?);
    }
    if domains.is_empty() {
        return Ok(ids);
    }
    for profile in profile_store::profiles(conn)? {
        for company in contact_store::companies(conn, profile.id)? {
            if company
                .domain
                .is_some_and(|domain| domains.contains(&domain.trim().to_lowercase()))
            {
                ids.extend(contact_store::people_in_company(conn, company.id)?);
            }
        }
        for (person_id, routes) in contact_store::routes_by_person(conn, profile.id)? {
            if routes.iter().any(|route| {
                route.kind == RouteKind::Email
                    && rules::email_domain(&route.value)
                        .is_some_and(|domain| domains.contains(&domain))
            }) {
                ids.insert(person_id);
            }
        }
    }
    Ok(ids)
}

pub(crate) fn opt_out_person_except(
    tx: &Transaction,
    person: &Person,
    today: Date,
    skip_lead: Option<i64>,
) -> crate::Result<()> {
    let (emails, domains) = opt_out_keys(tx, person)?;
    for value in emails.iter().chain(&domains) {
        suppression::add(tx, value, "optout")?;
    }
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
    for person_id in affected_person_ids(tx, person)? {
        for lead in lead_store::leads_for_person(tx, person_id)? {
            if Some(lead.id) == skip_lead || !is_active(lead.status) {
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
            save_lead(tx, &lead, &next, today)?;
            record_event_at(
                tx,
                timestamp_for_date(today),
                campaign_or_err(tx, lead.campaign_id)?.profile_id,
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

/// Every record of this person: the same address, or the same name at the same company.
pub(crate) fn copies_of(conn: &Connection, person: &Person) -> crate::Result<BTreeSet<i64>> {
    let company = company_of(conn, person)?;
    let mut ids = BTreeSet::from([person.id]);
    ids.extend(same_people(
        conn,
        &person.name,
        company.as_ref().map(|company| company.name.as_str()),
        company
            .as_ref()
            .and_then(|company| company.domain.as_deref()),
    )?);
    for email in opt_out_keys(conn, person)?.0 {
        ids.extend(contact_store::people_with_email(conn, &email)?);
    }
    Ok(ids)
}

/// Takes these records of one person off the list. An address that bounced goes back on as a bounce.
pub(crate) fn remove_opt_out(tx: &Transaction, people: &[Person]) -> crate::Result<()> {
    for person in people {
        let (emails, domains) = opt_out_keys(tx, person)?;
        let values: Vec<&str> = emails.iter().chain(&domains).map(String::as_str).collect();
        suppression::remove(tx, &values)?;
    }
    for person in people {
        for event in lead_store::events_for_person(tx, person.id)? {
            if event.kind == EventKind::Note
                && let Some(email) = event.text.strip_prefix(BOUNCED)
            {
                suppression::add(tx, email, "bounce")?;
            }
        }
    }
    Ok(())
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
