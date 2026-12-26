//! Brings in data from version 1.x. The old folder is never changed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::model::*;
use crate::rules::{self, CountryRules};
use crate::store::{Store, suppression};
use crate::{Error, Kind, Result};

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ImportCounts {
    pub profiles: u32,
    pub bets: u32,
    pub companies: u32,
    pub people: u32,
    pub messages: u32,
    pub lookups: u32,
    /// Do-not-contact entries.
    pub blocked: u32,
}

/// The summary shown before anything is written.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ImportPlan {
    pub from: PathBuf,
    pub counts: ImportCounts,
    /// Paid results that fit more than one person, for the user to resolve.
    pub unresolved: Vec<String>,
    /// Music campaigns left for a later version.
    pub music: Vec<String>,
    /// Such as an unknown status that became Not ready.
    pub notes: Vec<String>,
}

/// What was added. A second import of the same folder adds nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ImportReport {
    pub counts: ImportCounts,
    pub unresolved: Vec<String>,
}

fn blocked(message: &str) -> Error {
    Error::new(Kind::Failure, "import_blocked", message)
}

fn registry_error() -> Error {
    blocked("The old registry could not be read, so nothing was changed.")
}

fn folder_error() -> Error {
    blocked("The old data folder could not be read, so nothing was changed.")
}

fn to_timestamp(day: Date) -> Timestamp {
    day.to_zoned_datetime(TimeZone::UTC)
        .map(|zoned| zoned.timestamp())
        .unwrap_or(Timestamp::UNIX_EPOCH)
}

fn parse_date(raw: &str) -> Option<Date> {
    let trimmed = raw.trim();
    let day = if trimmed.len() >= 10 {
        trimmed.get(..10).unwrap_or(trimmed)
    } else {
        trimmed
    };
    day.parse().ok()
}

fn field_text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn field_date(value: &Value, key: &str) -> Option<Date> {
    value
        .get(key)
        .and_then(Value::as_str)
        .and_then(parse_date)
}

fn text_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn old_domain(value: &str) -> String {
    let raw = value.trim();
    rules::normalize_domain(raw)
        .unwrap_or_else(|_| raw.trim_end_matches('.').to_ascii_lowercase())
}

fn history_entries(record: &Value) -> Vec<&Value> {
    record
        .get("history")
        .and_then(Value::as_array)
        .map(|items| items.iter().collect())
        .unwrap_or_default()
}

fn latest_history_date(record: &Value) -> Option<Date> {
    history_entries(record)
        .into_iter()
        .filter_map(|entry| field_date(entry, "date"))
        .max()
}

fn event_history_date(record: &Value, event: &str) -> Option<Date> {
    history_entries(record)
        .into_iter()
        .rev()
        .find(|entry| field_text(entry, "event").eq_ignore_ascii_case(event))
        .and_then(|entry| field_date(entry, "date"))
}

fn touches(record: &Value) -> i64 {
    record
        .get("touches")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0)
}

#[derive(Clone, Default)]
struct Config {
    profile: String,
    campaign: String,
    sender: String,
    signature: String,
    postal_address: String,
    calendar: Option<String>,
    offer: String,
    target: String,
    buyers: String,
    proof: String,
    problem: String,
    countries: Vec<String>,
    evidence: String,
}

fn parse_config(value: &Value, profile: &str, campaign: &str) -> Config {
    let profile_text = field_text(value, "profile");
    let campaign_text = field_text(value, "campaign");
    let calendar = field_text(value, "calendar");
    let evidence = field_text(value, "evidence");
    Config {
        profile: if profile_text.is_empty() {
            profile.to_string()
        } else {
            profile_text
        },
        campaign: if campaign_text.is_empty() {
            campaign.to_string()
        } else {
            campaign_text
        },
        sender: field_text(value, "sender"),
        signature: field_text(value, "signature"),
        postal_address: field_text(value, "postal_address"),
        calendar: if calendar.is_empty() {
            None
        } else {
            Some(calendar)
        },
        offer: field_text(value, "offer"),
        target: field_text(value, "target"),
        buyers: text_list(value.get("buyers")).join(", "),
        proof: text_list(value.get("proof")).join("\n"),
        problem: field_text(value, "problem"),
        countries: text_list(value.get("countries")),
        evidence: if evidence.is_empty() {
            "Imported from version 1".into()
        } else {
            evidence
        },
    }
}

#[derive(Clone)]
struct OldAccount {
    domain: String,
    record: Value,
}

#[derive(Clone)]
struct OldResearch {
    request_id: String,
    domain: String,
    operation: String,
    provider: String,
    charged_micro: Option<i64>,
    day: Option<Date>,
    status: String,
    result: Option<Value>,
    call_id: Option<String>,
}

struct OldCampaign {
    profile: String,
    slug: String,
    config: Config,
    accounts: Vec<OldAccount>,
    research: Vec<OldResearch>,
}

struct OldData {
    salts: Vec<(i64, Vec<u8>)>,
    blocked_keys: Vec<String>,
    campaigns: Vec<OldCampaign>,
    music: Vec<String>,
}

type OldRegistry = (Vec<(i64, Vec<u8>)>, Vec<String>);

fn load_registry(from: &Path) -> Result<OldRegistry> {
    let path = from.join("registry.db");
    let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| registry_error())?;
    let mut salt_stmt = conn
        .prepare("SELECT id, value FROM salt ORDER BY id")
        .map_err(|_| registry_error())?;
    let salts = salt_stmt
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?)))
        .map_err(|_| registry_error())?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| registry_error())?;
    if salts.is_empty() {
        return Err(registry_error());
    }
    let mut guard_stmt = conn
        .prepare("SELECT key, blocked FROM guard ORDER BY key")
        .map_err(|_| registry_error())?;
    let guards = guard_stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<i64>>(1)?.unwrap_or(0),
            ))
        })
        .map_err(|_| registry_error())?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| registry_error())?;
    let blocked_keys = guards
        .into_iter()
        .filter(|(_, blocked)| *blocked != 0)
        .map(|(key, _)| key)
        .collect();
    Ok((salts, blocked_keys))
}

fn load_crm(campaign_dir: &Path) -> Result<(Vec<OldAccount>, Vec<OldResearch>)> {
    let path = campaign_dir.join("crm.db");
    if !path.exists() {
        return Ok((Vec::new(), Vec::new()));
    }
    let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| folder_error())?;
    let mut account_stmt = conn
        .prepare("SELECT domain, record FROM accounts ORDER BY domain")
        .map_err(|_| folder_error())?;
    let account_rows = account_stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|_| folder_error())?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| folder_error())?;
    let mut accounts = Vec::new();
    for (domain, record_text) in account_rows {
        let record: Value =
            serde_json::from_str(&record_text).map_err(|_| folder_error())?;
        if !record.is_object() {
            return Err(folder_error());
        }
        let domain_text = if domain.trim().is_empty() {
            field_text(&record, "domain")
        } else {
            domain
        };
        accounts.push(OldAccount {
            domain: old_domain(&domain_text),
            record,
        });
    }

    let mut research_stmt = conn
        .prepare(
            "SELECT request_id, domain, operation, provider, charged_micro, day, status, result, call_id
             FROM research ORDER BY request_id",
        )
        .map_err(|_| folder_error())?;
    let research_rows = research_stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<i64>>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
            ))
        })
        .map_err(|_| folder_error())?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| folder_error())?;
    let mut research = Vec::new();
    for (request_id, domain, operation, provider, charged, day, status, result, call_id) in
        research_rows
    {
        let result = match result {
            Some(text) if !text.trim().is_empty() => serde_json::from_str(&text).ok(),
            _ => None,
        };
        research.push(OldResearch {
            request_id,
            domain: old_domain(&domain),
            operation: operation.trim().to_ascii_lowercase(),
            provider: provider.unwrap_or_default(),
            charged_micro: charged,
            day: parse_date(&day),
            status: status.trim().to_ascii_lowercase(),
            result,
            call_id: call_id.filter(|text| !text.trim().is_empty()),
        });
    }
    Ok((accounts, research))
}

fn load(from: &Path) -> Result<OldData> {
    if !from.is_dir() {
        return Err(folder_error());
    }
    let (salts, blocked_keys) = load_registry(from)?;
    let mut profile_dirs = Vec::new();
    for entry in std::fs::read_dir(from).map_err(|_| folder_error())? {
        let entry = entry.map_err(|_| folder_error())?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        profile_dirs.push((name.to_string(), path));
    }
    profile_dirs.sort_by(|left, right| left.0.cmp(&right.0));

    let mut campaigns = Vec::new();
    let mut music = Vec::new();
    for (profile, profile_dir) in profile_dirs {
        let mut campaign_dirs = Vec::new();
        for entry in std::fs::read_dir(&profile_dir).map_err(|_| folder_error())? {
            let entry = entry.map_err(|_| folder_error())?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            campaign_dirs.push((name.to_string(), path));
        }
        campaign_dirs.sort_by(|left, right| left.0.cmp(&right.0));
        for (slug, campaign_dir) in campaign_dirs {
            let config_path = campaign_dir.join("config.json");
            if !config_path.is_file() {
                continue;
            }
            let text = std::fs::read_to_string(&config_path).map_err(|_| folder_error())?;
            let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
                .map_err(|_| folder_error())?;
            if !value.is_object() {
                return Err(folder_error());
            }
            let config_profile = field_text(&value, "profile");
            if profile == "music" || config_profile == "music" {
                music.push(format!(
                    "{profile}/{slug} is available in a later version."
                ));
                continue;
            }
            let config = parse_config(&value, &profile, &slug);
            let (accounts, research) = load_crm(&campaign_dir)?;
            campaigns.push(OldCampaign {
                profile: profile.clone(),
                slug,
                config,
                accounts,
                research,
            });
        }
    }
    campaigns.sort_by(|left, right| {
        left.profile
            .cmp(&right.profile)
            .then_with(|| left.slug.cmp(&right.slug))
    });
    music.sort();
    Ok(OldData {
        salts,
        blocked_keys,
        campaigns,
        music,
    })
}

#[derive(Clone, Default)]
struct PersonSpec {
    name: String,
    role: String,
    email: String,
    verification: String,
    verified_date: Option<Date>,
    source_url: String,
    source_label: String,
    is_main: bool,
}

fn parse_person(item: &Value, raw: &Value, is_main: bool) -> Option<PersonSpec> {
    let contact = field_text(item, "contact");
    let name = if contact.is_empty() {
        field_text(item, "name")
    } else {
        contact
    };
    if name.is_empty() {
        return None;
    }
    let source_url = {
        let own = field_text(item, "source_url");
        if own.is_empty() {
            field_text(raw, "source_url")
        } else {
            own
        }
    };
    let source_label = {
        let own = field_text(item, "source_label");
        if own.is_empty() {
            "Imported from version 1".into()
        } else {
            own
        }
    };
    Some(PersonSpec {
        name,
        role: field_text(item, "role"),
        email: field_text(item, "email").to_ascii_lowercase(),
        verification: field_text(item, "verification"),
        verified_date: field_date(item, "verified_date"),
        source_url,
        source_label,
        is_main,
    })
}

fn merge_person(into: &mut PersonSpec, from: PersonSpec) {
    if into.role.is_empty() {
        into.role = from.role;
    }
    if into.email.is_empty() {
        into.email = from.email;
    }
    if into.verification.is_empty() {
        into.verification = from.verification;
    }
    if into.verified_date.is_none() {
        into.verified_date = from.verified_date;
    }
    if into.source_url.is_empty() {
        into.source_url = from.source_url;
    }
    if into.source_label == "Imported from version 1" && !from.source_label.is_empty() {
        into.source_label = from.source_label;
    }
    into.is_main |= from.is_main;
}

fn account_people(raw: &Value) -> Vec<PersonSpec> {
    let mut people = Vec::new();
    let has_top = !field_text(raw, "contact").is_empty();
    if has_top
        && let Some(person) = parse_person(raw, raw, true)
    {
        people.push(person);
    }
    if let Some(items) = raw.get("contacts").and_then(Value::as_array) {
        for item in items {
            let Some(person) = parse_person(item, raw, false) else {
                continue;
            };
            if let Some(existing) = people
                .iter_mut()
                .find(|existing| existing.name.eq_ignore_ascii_case(&person.name))
            {
                merge_person(existing, person);
            } else {
                people.push(person);
            }
        }
    }
    if people.is_empty() {
        return people;
    }
    if has_top {
        for person in &mut people {
            person.is_main = person.name.eq_ignore_ascii_case(&field_text(raw, "contact"));
        }
    } else {
        for (index, person) in people.iter_mut().enumerate() {
            person.is_main = index == 0;
        }
    }
    people
}

fn output_of(result: &Value) -> Option<&Value> {
    result
        .get("result")
        .and_then(|inner| inner.get("output"))
        .or_else(|| result.get("output"))
}

fn check_from_verification(verification: &str, verified_date: Option<Date>) -> (CheckResult, Option<Date>) {
    let result = match verification.trim().to_ascii_lowercase().as_str() {
        "valid" => CheckResult::Valid,
        "invalid" => CheckResult::Invalid,
        "catch_all" | "accept_all" => CheckResult::CatchAll,
        "risky" => CheckResult::Risky,
        "unknown" | "uncertain" => CheckResult::Unknown,
        _ => CheckResult::Unchecked,
    };
    let checked_on = if result == CheckResult::Unchecked {
        None
    } else {
        verified_date
    };
    (result, checked_on)
}

fn verify_result(output: &Value) -> Option<CheckResult> {
    let status = field_text(output, "status").to_ascii_lowercase();
    match status.as_str() {
        "valid" => {
            if output.get("valid").and_then(Value::as_bool) == Some(false) {
                Some(CheckResult::Invalid)
            } else {
                Some(CheckResult::Valid)
            }
        }
        "invalid" => Some(CheckResult::Invalid),
        "catch_all" | "accept_all" => Some(CheckResult::CatchAll),
        "risky" => Some(CheckResult::Risky),
        "unknown" | "uncertain" => Some(CheckResult::Unknown),
        _ => None,
    }
}

fn verify_map(research: &[OldResearch]) -> BTreeMap<String, (CheckResult, Option<Date>)> {
    let mut rows: Vec<&OldResearch> = research
        .iter()
        .filter(|row| row.operation == "verify")
        .collect();
    rows.sort_by(|left, right| {
        left.day
            .cmp(&right.day)
            .then_with(|| left.request_id.cmp(&right.request_id))
    });
    let mut found = BTreeMap::new();
    for row in rows {
        let Some(result) = &row.result else {
            continue;
        };
        let Some(output) = output_of(result) else {
            continue;
        };
        let email = field_text(output, "email").to_ascii_lowercase();
        if email.is_empty() {
            continue;
        }
        let Some(verdict) = verify_result(output) else {
            continue;
        };
        found.insert(email, (verdict, row.day));
    }
    found
}

fn name_tokens(name: &str) -> Vec<String> {
    name.to_ascii_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

fn name_fits_email(email: &str, name: &str) -> bool {
    let local = email.split('@').next().unwrap_or("").to_ascii_lowercase();
    let local_compact: String = local.chars().filter(char::is_ascii_alphanumeric).collect();
    let local_parts: Vec<&str> = local
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect();
    let tokens = name_tokens(name);
    let Some(first) = tokens.first() else {
        return false;
    };
    let last = tokens.last().unwrap_or(first);
    let joined: String = tokens.concat();
    let last_initial = last.chars().next().map(String::from).unwrap_or_default();
    let first_initial = first.chars().next().map(String::from).unwrap_or_default();
    if local_compact == joined
        || local_compact == *first
        || local_compact == *last
        || local_compact == format!("{first}{last}")
        || local_compact == format!("{first_initial}{last}")
    {
        return true;
    }
    if local_parts.len() >= 2 {
        let left = local_parts[0];
        let right = local_parts[local_parts.len() - 1];
        let left_ok = left == first
            || (left.len() == 1 && first.starts_with(left));
        let right_ok = right == last
            || (right.len() == 1 && last.starts_with(right));
        if left_ok && right_ok {
            return true;
        }
        if local_parts.len() > 2 {
            let middle = local_parts[1..local_parts.len() - 1].concat();
            if left_ok && (right_ok || right == middle) {
                return true;
            }
        }
    }
    false
}

#[derive(Default)]
struct AccountResolution {
    routes: Vec<BTreeMap<String, (CheckResult, Option<Date>)>>,
    lookup_person: BTreeMap<String, usize>,
    unresolved: Vec<String>,
}

fn resolve_account(
    account: &OldAccount,
    research: &[OldResearch],
    people: &[PersonSpec],
    verify: &BTreeMap<String, (CheckResult, Option<Date>)>,
) -> AccountResolution {
    let mut resolved = AccountResolution {
        routes: vec![BTreeMap::new(); people.len()],
        ..AccountResolution::default()
    };
    for (index, person) in people.iter().enumerate() {
        if !person.email.is_empty() {
            let (result, checked_on) =
                check_from_verification(&person.verification, person.verified_date);
            resolved.routes[index].insert(person.email.clone(), (result, checked_on));
        }
    }
    let domain = account.domain.trim().to_ascii_lowercase();
    for row in research {
        if row.operation != "email" {
            continue;
        }
        let row_domain = row.domain.trim().to_ascii_lowercase();
        if !row_domain.is_empty() && row_domain != domain {
            continue;
        }
        let Some(result) = &row.result else {
            continue;
        };
        let Some(output) = output_of(result) else {
            continue;
        };
        let email = field_text(output, "email").to_ascii_lowercase();
        if email.is_empty() {
            continue;
        }
        let fits: Vec<usize> = people
            .iter()
            .enumerate()
            .filter(|(_, person)| name_fits_email(&email, &person.name))
            .map(|(index, _)| index)
            .collect();
        let target = if fits.len() == 1 {
            Some(fits[0])
        } else if fits.is_empty() && people.len() == 1 {
            Some(0)
        } else {
            None
        };
        if let Some(index) = target {
            resolved.routes[index]
                .entry(email)
                .or_insert((CheckResult::Unchecked, None));
            resolved
                .lookup_person
                .insert(row.request_id.clone(), index);
        } else {
            let line = if fits.len() > 1 {
                format!("{email} could belong to more than one person at {domain}.")
            } else if people.len() > 1 {
                format!("{email} could not be matched to one person at {domain}.")
            } else {
                format!("{email} could not be matched to a person at {domain}.")
            };
            if !resolved.unresolved.contains(&line) {
                resolved.unresolved.push(line);
            }
        }
    }
    for routes in &mut resolved.routes {
        for (email, value) in routes.iter_mut() {
            if let Some(found) = verify.get(email) {
                *value = *found;
            }
        }
    }
    for row in research {
        if row.operation != "verify" {
            continue;
        }
        let row_domain = row.domain.trim().to_ascii_lowercase();
        if !row_domain.is_empty() && row_domain != domain {
            continue;
        }
        let Some(result) = &row.result else {
            continue;
        };
        let Some(output) = output_of(result) else {
            continue;
        };
        let email = field_text(output, "email").to_ascii_lowercase();
        if email.is_empty() {
            continue;
        }
        let owners: Vec<usize> = resolved
            .routes
            .iter()
            .enumerate()
            .filter(|(_, routes)| routes.contains_key(&email))
            .map(|(index, _)| index)
            .collect();
        if owners.len() == 1 {
            resolved
                .lookup_person
                .insert(row.request_id.clone(), owners[0]);
        }
    }
    resolved
}

#[derive(Clone)]
struct MessageSpec {
    kind: MessageKind,
    body: String,
    created_at: Timestamp,
    sent_at: Option<Timestamp>,
    sent_body: Option<String>,
}

fn message_specs(record: &Value) -> Vec<MessageSpec> {
    let status = field_text(record, "status").to_ascii_lowercase();
    let touched = touches(record);
    let mut specs: Vec<MessageSpec> = Vec::new();
    let mut seen_bodies: BTreeSet<String> = BTreeSet::new();

    for entry in history_entries(record) {
        if !field_text(entry, "event").eq_ignore_ascii_case("contacted") {
            continue;
        }
        let Some(draft) = entry.get("draft") else {
            continue;
        };
        let body = draft
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if body.trim().is_empty() || !seen_bodies.insert(body.clone()) {
            continue;
        }
        let day = field_date(entry, "date")
            .or_else(|| field_date(record, "last_touch"))
            .or_else(|| field_date(record, "first_contact"))
            .unwrap_or_else(crate::today);
        let at = to_timestamp(day);
        let kind = if specs.is_empty() {
            MessageKind::First
        } else {
            MessageKind::Followup
        };
        specs.push(MessageSpec {
            kind,
            body: body.clone(),
            created_at: at,
            sent_at: Some(at),
            sent_body: Some(body),
        });
    }

    let draft_body = record
        .get("draft")
        .and_then(|draft| draft.get("body"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if !draft_body.trim().is_empty() && !seen_bodies.contains(&draft_body) {
        let pre_contact = matches!(
            status.as_str(),
            "drafted" | "ready" | "verified" | "qualified" | "researched" | "monitor" | "archived"
        );
        if touched > 0 && !pre_contact {
            let day = field_date(record, "last_touch")
                .or_else(|| field_date(record, "first_contact"))
                .or_else(|| latest_history_date(record))
                .unwrap_or_else(crate::today);
            let at = to_timestamp(day);
            let kind = if touched <= 1 && specs.is_empty() {
                MessageKind::First
            } else {
                MessageKind::Followup
            };
            specs.push(MessageSpec {
                kind,
                body: draft_body.clone(),
                created_at: at,
                sent_at: Some(at),
                sent_body: Some(draft_body),
            });
        } else {
            let day = event_history_date(record, "draft")
                .or_else(|| latest_history_date(record))
                .or_else(|| field_date(record, "signal_date"))
                .unwrap_or_else(crate::today);
            let kind = if touched == 0 {
                MessageKind::First
            } else {
                MessageKind::Followup
            };
            specs.push(MessageSpec {
                kind,
                body: draft_body,
                created_at: to_timestamp(day),
                sent_at: None,
                sent_body: None,
            });
        }
    }
    specs
}

fn status_mapping(raw: &str) -> (Status, bool) {
    match raw.trim().to_ascii_lowercase().as_str() {
        "researched" | "monitor" | "qualified" | "verified" | "drafted" | "archived" => {
            (Status::NotReady, true)
        }
        "ready" => (Status::Ready, true),
        "contacted" => (Status::Waiting, true),
        "replied" => (Status::Replied, true),
        "discovery held" | "opportunity" | "proposal" => (Status::Meeting, true),
        "won" | "lost" | "closed" => (Status::Closed, true),
        _ => (Status::NotReady, false),
    }
}

fn fit_of(record: &Value) -> (Fit, String) {
    let status = field_text(record, "status").to_ascii_lowercase();
    let disqualifiers = text_list(record.get("disqualifiers"));
    let archive_reason = field_text(record, "archive_reason");
    let reason = if !disqualifiers.is_empty() {
        disqualifiers.join("; ")
    } else {
        archive_reason.clone()
    };
    let low_score_archive = status == "archived"
        && disqualifiers.is_empty()
        && archive_reason.eq_ignore_ascii_case("Score below 50");
    if !reason.trim().is_empty() && !low_score_archive {
        return (Fit::No, reason);
    }
    let score = record.get("score").and_then(Value::as_f64);
    let fit = if status == "archived"
        || status == "monitor"
        || score.is_some_and(|value| value < 70.0)
    {
        Fit::Maybe
    } else {
        Fit::Yes
    };
    let fit_reason = if !reason.trim().is_empty() {
        reason
    } else {
        let fact = field_text(record, "fact");
        let hypothesis = field_text(record, "hypothesis");
        let signal_type = field_text(record, "signal_type");
        if !fact.is_empty() {
            fact
        } else if !hypothesis.is_empty() {
            hypothesis
        } else if !signal_type.is_empty() {
            signal_type
        } else {
            "Imported from version 1".into()
        }
    };
    (fit, fit_reason)
}

fn due_for(record: &Value, status: Status) -> Option<Date> {
    match status {
        Status::Waiting => field_date(record, "next_date").or_else(|| {
            let from = field_date(record, "last_touch")
                .or_else(|| field_date(record, "first_contact"));
            from.and_then(|day| match touches(record) {
                1 => Some(rules::add_working_days(day, 4)),
                2 => Some(rules::add_working_days(day, 5)),
                _ => None,
            })
        }),
        Status::Meeting => field_date(record, "next_date"),
        _ => None,
    }
}

fn close_reason_for(old_status: &str, record: &Value) -> Option<String> {
    let loss_reason = field_text(record, "loss_reason");
    match old_status {
        "won" => None,
        "lost" => Some(if loss_reason.is_empty() {
            "Lost".into()
        } else {
            loss_reason
        }),
        "closed" => Some(if loss_reason.is_empty() {
            "Closed".into()
        } else {
            loss_reason
        }),
        _ => None,
    }
}

fn event_mapping(raw: &str) -> (EventKind, &'static str) {
    match raw {
        "research" | "prospect" => (EventKind::Found, "Researched"),
        "signal" => (EventKind::Checked, "New signal"),
        "verify" | "verification" | "verification recovered" => {
            (EventKind::Checked, "Verified")
        }
        "draft" => (EventKind::Drafted, "Drafted"),
        "approve" => (EventKind::Status, "Approved"),
        "contacted" => (EventKind::Sent, "Message sent"),
        "interested" => (EventKind::Reply, "Reply: interested"),
        "information" => (EventKind::Reply, "Reply: asked for information"),
        "wrong person" => (EventKind::Reply, "Reply: wrong person"),
        "later" => (EventKind::Reply, "Reply: later"),
        "out of office" => (EventKind::Reply, "Reply: out of office"),
        "no" | "not interested" => (EventKind::Reply, "Reply: not interested"),
        "opt-out" | "opt_out" => (EventKind::OptOut, "Opted out"),
        "bounce" => (EventKind::Reply, "Bounced"),
        "discovery held" => (EventKind::Meeting, "Discovery held"),
        "opportunity" => (EventKind::Status, "Opportunity"),
        "proposal" => (EventKind::Status, "Proposal"),
        "won" => (EventKind::Status, "Won"),
        "lost" => (EventKind::Status, "Lost"),
        "closed" => (EventKind::Status, "Closed"),
        "stage" => (EventKind::Status, "Stage changed"),
        "task" => (EventKind::Note, "Task set"),
        "replace" => (EventKind::Note, "Contact replaced"),
        "handoff" => (EventKind::Status, "Handed off"),
        _ => (EventKind::Note, "Note"),
    }
}

fn endpoint_for(operation: &str, provider: &str) -> String {
    match operation {
        "discover" => "treg.companies.search".into(),
        "monitor" => "treg.companies.news".into(),
        "buyer" => "treg.people.search".into(),
        "email" => "treg.people.email.find".into(),
        "verify" => "treg.people.email.verify".into(),
        _ => provider.to_string(),
    }
}

fn lookup_state(raw: &str) -> LookupState {
    match raw {
        "done" => LookupState::Done,
        "pending" => LookupState::Pending,
        "empty" => LookupState::Empty,
        "failed" | "error" | "resolved" => LookupState::Failed,
        "review" | "held" => LookupState::Held,
        _ => LookupState::Failed,
    }
}

fn ensure_profile(tx: &Transaction, name: &str, config: &Config) -> Result<(i64, bool)> {
    if let Some(profile) = crate::store::profiles::profile_by_name(tx, name)? {
        return Ok((profile.id, false));
    }
    let current: i64 = tx.query_row(
        "SELECT count(*) FROM profiles WHERE is_current != 0",
        [],
        |row| row.get(0),
    )?;
    let id = crate::store::profiles::insert_profile(
        tx,
        &Profile {
            id: 0,
            name: name.to_string(),
            kind: ProfileKind::Agency,
            sender_name: config.sender.clone(),
            signature: config.signature.clone(),
            postal_address: config.postal_address.clone(),
            weekly_target: 20,
            calendar_url: config.calendar.clone(),
            is_current: current == 0,
        },
    )?;
    Ok((id, true))
}

fn ensure_campaign(tx: &Transaction, profile_id: i64, campaign: &OldCampaign) -> Result<(i64, bool)> {
    let title = if campaign.config.campaign.is_empty() {
        campaign.slug.clone()
    } else {
        campaign.config.campaign.clone()
    };
    if let Some(existing) =
        crate::store::profiles::campaign_by_title(tx, profile_id, &title)?
    {
        return Ok((existing.id, false));
    }
    let created_day = campaign
        .accounts
        .iter()
        .filter_map(|account| latest_history_date(&account.record))
        .min()
        .or_else(|| {
            campaign
                .accounts
                .iter()
                .filter_map(|account| field_date(&account.record, "signal_date"))
                .min()
        })
        .unwrap_or_else(crate::today);
    let id = crate::store::profiles::insert_campaign(
        tx,
        &Campaign {
            id: 0,
            profile_id,
            kind: CampaignKind::Bet,
            title,
            state: CampaignState::Suggested,
            segment: campaign.config.target.clone(),
            problem: campaign.config.problem.clone(),
            buyer: campaign.config.buyers.clone(),
            offer: campaign.config.offer.clone(),
            proof: campaign.config.proof.clone(),
            countries: campaign.config.countries.clone(),
            evidence: campaign.config.evidence.clone(),
            created_at: to_timestamp(created_day),
        },
    )?;
    Ok((id, true))
}

fn import_suppressions(
    tx: &Transaction,
    old: &OldData,
    counts: &mut ImportCounts,
) -> Result<()> {
    let mut existing = suppression::salts(tx)?;
    let mut salt_ids = BTreeMap::new();
    for (old_id, value) in &old.salts {
        let found = existing
            .iter()
            .find(|salt| &salt.value == value)
            .map(|salt| salt.id);
        let new_id = match found {
            Some(id) => id,
            None => {
                let id = suppression::insert_salt(tx, value)?;
                existing.push(Salt {
                    id,
                    value: value.clone(),
                });
                id
            }
        };
        salt_ids.insert(*old_id, new_id);
    }
    let first_salt = old
        .salts
        .first()
        .and_then(|(id, _)| salt_ids.get(id))
        .copied()
        .or_else(|| existing.first().map(|salt| salt.id))
        .unwrap_or(0);
    for key in &old.blocked_keys {
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM suppressions WHERE key_hash = ?1 LIMIT 1",
                [key],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            suppression::add_hash(tx, key, first_salt, SuppressionKind::OptOut)?;
            counts.blocked += 1;
        }
    }
    Ok(())
}

fn insert_message_if_new(
    tx: &Transaction,
    lead_id: i64,
    spec: &MessageSpec,
    counts: &mut ImportCounts,
) -> Result<()> {
    let exists: Option<i64> = match spec.sent_at {
        Some(sent_at) => tx
            .query_row(
                "SELECT 1 FROM messages
                 WHERE lead_id = ?1 AND body = ?2 AND sent_at = ?3 LIMIT 1",
                params![lead_id, &spec.body, sent_at],
                |row| row.get(0),
            )
            .optional()?,
        None => tx
            .query_row(
                "SELECT 1 FROM messages
                 WHERE lead_id = ?1 AND body = ?2 AND sent_at IS NULL LIMIT 1",
                params![lead_id, &spec.body],
                |row| row.get(0),
            )
            .optional()?,
    };
    if exists.is_some() {
        return Ok(());
    }
    crate::store::messages::insert_message(
        tx,
        &Message {
            id: 0,
            lead_id,
            kind: spec.kind,
            body: spec.body.clone(),
            fact_text: String::new(),
            created_at: spec.created_at,
            sent_at: spec.sent_at,
            sent_body: spec.sent_body.clone(),
        },
    )?;
    counts.messages += 1;
    Ok(())
}

fn insert_history_events(
    tx: &Transaction,
    profile_id: i64,
    person_id: i64,
    lead_id: i64,
    record: &Value,
    fallback_day: Date,
) -> Result<()> {
    for entry in history_entries(record) {
        let raw = field_text(entry, "event").to_ascii_lowercase();
        if raw.is_empty() {
            continue;
        }
        let (kind, title) = event_mapping(&raw);
        let notes = field_text(entry, "notes");
        let text = if notes.is_empty() {
            title.to_string()
        } else {
            notes
        };
        let day = field_date(entry, "date").unwrap_or(fallback_day);
        let at = to_timestamp(day);
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM events
                 WHERE profile_id = ?1 AND lead_id = ?2 AND kind = ?3 AND at = ?4 AND text = ?5
                 LIMIT 1",
                params![profile_id, lead_id, kind, at, &text],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_some() {
            continue;
        }
        crate::store::leads::insert_event(
            tx,
            &Event {
                id: 0,
                profile_id,
                person_id: Some(person_id),
                lead_id: Some(lead_id),
                kind,
                text,
                at,
                before_json: None,
                undone: false,
            },
        )?;
    }
    Ok(())
}

pub fn plan(from: &Path) -> Result<ImportPlan> {
    let old = load(from)?;
    let mut profiles = BTreeSet::new();
    let mut companies = BTreeSet::new();
    let mut people_keys = BTreeSet::new();
    let mut unresolved = BTreeSet::new();
    let mut notes = BTreeSet::new();
    let mut counts = ImportCounts {
        blocked: old.blocked_keys.len() as u32,
        ..ImportCounts::default()
    };
    for campaign in &old.campaigns {
        profiles.insert(campaign.profile.clone());
        counts.bets += 1;
        counts.lookups += campaign.research.len() as u32;
        let verify = verify_map(&campaign.research);
        for account in &campaign.accounts {
            let domain = account.domain.trim().to_ascii_lowercase();
            if domain.is_empty() {
                continue;
            }
            companies.insert((campaign.profile.clone(), domain.clone()));
            let people = account_people(&account.record);
            for person in &people {
                people_keys.insert((
                    campaign.profile.clone(),
                    domain.clone(),
                    person.name.to_lowercase(),
                ));
            }
            let resolved = resolve_account(account, &campaign.research, &people, &verify);
            for line in resolved.unresolved {
                unresolved.insert(line);
            }
            if !people.is_empty() {
                counts.messages += message_specs(&account.record).len() as u32;
            }
            let old_status = field_text(&account.record, "status");
            if !status_mapping(&old_status).1 {
                notes.insert(format!(
                    "{domain}: the old status \"{old_status}\" is not known, so the lead is Not ready."
                ));
            }
        }
    }
    counts.profiles = profiles.len() as u32;
    counts.companies = companies.len() as u32;
    counts.people = people_keys.len() as u32;
    Ok(ImportPlan {
        from: from.to_path_buf(),
        counts,
        unresolved: unresolved.into_iter().collect(),
        music: old.music,
        notes: notes.into_iter().collect(),
    })
}

pub fn apply(s: &mut Store, plan: &ImportPlan) -> Result<ImportReport> {
    let old = load(&plan.from)?;
    let mut unresolved = BTreeSet::new();
    let counts = s.write(|tx| {
        let mut counts = ImportCounts::default();
        import_suppressions(tx, &old, &mut counts)?;

        let mut by_profile: BTreeMap<String, Vec<&OldCampaign>> = BTreeMap::new();
        for campaign in &old.campaigns {
            by_profile
                .entry(campaign.profile.clone())
                .or_default()
                .push(campaign);
        }

        for (profile_name, campaigns) in by_profile {
            let Some(first) = campaigns.first() else {
                continue;
            };
            let (profile_id, added) = ensure_profile(tx, &profile_name, &first.config)?;
            if added {
                counts.profiles += 1;
            }
            for campaign in campaigns {
                let (campaign_id, added) = ensure_campaign(tx, profile_id, campaign)?;
                if added {
                    counts.bets += 1;
                }
                let verify = verify_map(&campaign.research);
                let mut domain_company: BTreeMap<String, i64> = BTreeMap::new();
                let mut lookup_people: BTreeMap<String, i64> = BTreeMap::new();

                for account in &campaign.accounts {
                    let domain = account.domain.trim().to_ascii_lowercase();
                    if domain.is_empty() {
                        continue;
                    }
                    let company_id = match crate::store::contacts::company_by_domain(
                        tx, profile_id, &domain,
                    )? {
                        Some(company) => company.id,
                        None => {
                            let name = {
                                let value = field_text(&account.record, "company");
                                if value.is_empty() {
                                    domain.clone()
                                } else {
                                    value
                                }
                            };
                            let id = crate::store::contacts::insert_company(
                                tx,
                                &Company {
                                    id: 0,
                                    profile_id,
                                    name,
                                    domain: Some(domain.clone()),
                                    industry: field_text(&account.record, "industry"),
                                    size: field_text(&account.record, "size"),
                                    city: field_text(&account.record, "city"),
                                    country: field_text(&account.record, "country"),
                                },
                            )?;
                            counts.companies += 1;
                            id
                        }
                    };
                    crate::store::contacts::link_campaign_company(tx, campaign_id, company_id)?;
                    domain_company.insert(domain.clone(), company_id);

                    let fact = field_text(&account.record, "fact");
                    let signal_url = field_text(&account.record, "source_url");
                    if let Some(signal_date) = field_date(&account.record, "signal_date")
                        && !fact.is_empty()
                        && !signal_url.is_empty()
                    {
                        let exists: Option<i64> = tx
                            .query_row(
                                "SELECT 1 FROM signals
                                 WHERE company_id = ?1 AND url = ?2 AND fact = ?3 LIMIT 1",
                                params![company_id, &signal_url, &fact],
                                |row| row.get(0),
                            )
                            .optional()?;
                        if exists.is_none() {
                            let label = {
                                let value = field_text(&account.record, "signal_type");
                                if value.is_empty() {
                                    "Company news".into()
                                } else {
                                    value
                                }
                            };
                            let checked_on = event_history_date(&account.record, "research")
                                .unwrap_or(signal_date);
                            crate::store::contacts::insert_signal(
                                tx,
                                &Signal {
                                    id: 0,
                                    company_id,
                                    fact: fact.clone(),
                                    label,
                                    url: signal_url.clone(),
                                    dated_on: signal_date,
                                    checked_on,
                                },
                            )?;
                        }
                    }

                    let people_specs = account_people(&account.record);
                    let resolved =
                        resolve_account(account, &campaign.research, &people_specs, &verify);
                    for line in &resolved.unresolved {
                        unresolved.insert(line.clone());
                    }
                    let mut person_ids = Vec::new();
                    let found_on = event_history_date(&account.record, "research")
                        .or_else(|| field_date(&account.record, "signal_date"))
                        .or_else(|| latest_history_date(&account.record))
                        .unwrap_or_else(crate::today);
                    for person in &people_specs {
                        let existing: Option<i64> = if person.email.is_empty() {
                            None
                        } else {
                            tx.query_row(
                                "SELECT p.id FROM people p
                                 JOIN routes r ON r.person_id = p.id
                                 WHERE p.profile_id = ?1 AND r.kind = 'email'
                                   AND lower(r.value) = lower(?2)
                                 ORDER BY p.id LIMIT 1",
                                params![profile_id, &person.email],
                                |row| row.get(0),
                            )
                            .optional()?
                        };
                        let person_id = match existing {
                            Some(id) => id,
                            None => {
                                let by_name: Option<i64> = tx
                                    .query_row(
                                        "SELECT id FROM people
                                         WHERE profile_id = ?1 AND company_id = ?2
                                           AND lower(name) = lower(?3)
                                         ORDER BY id LIMIT 1",
                                        params![profile_id, company_id, &person.name],
                                        |row| row.get(0),
                                    )
                                    .optional()?;
                                match by_name {
                                    Some(id) => id,
                                    None => {
                                        let source_url = if !person.source_url.is_empty() {
                                            person.source_url.clone()
                                        } else if domain.is_empty() {
                                            String::new()
                                        } else {
                                            format!("https://{domain}")
                                        };
                                        let id = crate::store::contacts::insert_person(
                                            tx,
                                            &Person {
                                                id: 0,
                                                profile_id,
                                                company_id: Some(company_id),
                                                name: person.name.clone(),
                                                role: person.role.clone(),
                                                city: field_text(&account.record, "city"),
                                                country: field_text(&account.record, "country"),
                                                source_label: person.source_label.clone(),
                                                source_url,
                                                found_on,
                                            },
                                        )?;
                                        counts.people += 1;
                                        id
                                    }
                                }
                            }
                        };
                        person_ids.push(person_id);
                    }
                    for (request_id, index) in &resolved.lookup_person {
                        if let Some(person_id) = person_ids.get(*index) {
                            lookup_people
                                .entry(request_id.clone())
                                .or_insert(*person_id);
                        }
                    }
                    for (index, routes) in resolved.routes.iter().enumerate() {
                        let Some(person_id) = person_ids.get(index).copied() else {
                            continue;
                        };
                        for (email, (result, checked_on)) in routes {
                            let exists: Option<i64> = tx
                                .query_row(
                                    "SELECT 1 FROM routes
                                     WHERE person_id = ?1 AND kind = 'email'
                                       AND lower(value) = lower(?2) LIMIT 1",
                                    params![person_id, email],
                                    |row| row.get(0),
                                )
                                .optional()?;
                            if exists.is_none() {
                                crate::store::contacts::insert_route(
                                    tx,
                                    &Route {
                                        id: 0,
                                        person_id,
                                        kind: RouteKind::Email,
                                        value: email.clone(),
                                        result: *result,
                                        checked_on: *checked_on,
                                        consent_source: None,
                                        consent_on: None,
                                    },
                                )?;
                            }
                        }
                    }

                    if people_specs.is_empty() {
                        continue;
                    }
                    let main_index = people_specs
                        .iter()
                        .position(|person| person.is_main)
                        .unwrap_or(0);
                    let old_status = field_text(&account.record, "status").to_ascii_lowercase();
                    let mapped_status = status_mapping(&old_status).0;
                    let (fit, fit_reason) = fit_of(&account.record);
                    let status_since = latest_history_date(&account.record)
                        .or_else(|| field_date(&account.record, "last_touch"))
                        .or_else(|| field_date(&account.record, "first_contact"))
                        .or_else(|| field_date(&account.record, "signal_date"))
                        .unwrap_or_else(crate::today);
                    let message_specs = message_specs(&account.record);
                    let has_draft = message_specs.iter().any(|spec| spec.sent_at.is_none());
                    let why_person = field_text(&account.record, "hypothesis");
                    let next_step = field_text(&account.record, "next_action");
                    let sent_count = touches(&account.record).clamp(0, 3) as u32;
                    let city = field_text(&account.record, "city");
                    let country = field_text(&account.record, "country");
                    let close_reason = close_reason_for(&old_status, &account.record);
                    let rules = CountryRules::shipped();

                    for (index, person_spec) in people_specs.iter().enumerate() {
                        let mut status = if index == main_index {
                            mapped_status
                        } else {
                            Status::NotReady
                        };
                        let mut due_on = due_for(&account.record, status);
                        let person_id = person_ids[index];
                        if status == Status::Ready {
                            let temp = Lead {
                                id: 0,
                                campaign_id,
                                person_id,
                                status: Status::Ready,
                                status_since,
                                fit,
                                fit_reason: fit_reason.clone(),
                                why_person: why_person.clone(),
                                guess: String::new(),
                                next_step: next_step.clone(),
                                due_on,
                                skip_until: None,
                                snoozed_from: None,
                                sent_count,
                                close_reason: None,
                                deal_minor: None,
                                deal_currency: None,
                            };
                            let temp_person = Person {
                                id: person_id,
                                profile_id,
                                company_id: Some(company_id),
                                name: person_spec.name.clone(),
                                role: person_spec.role.clone(),
                                city: city.clone(),
                                country: country.clone(),
                                source_label: person_spec.source_label.clone(),
                                source_url: person_spec.source_url.clone(),
                                found_on,
                            };
                            let routes_vec: Vec<Route> = resolved.routes[index]
                                .iter()
                                .map(|(email, (result, checked_on))| Route {
                                    id: 0,
                                    person_id,
                                    kind: RouteKind::Email,
                                    value: email.clone(),
                                    result: *result,
                                    checked_on: *checked_on,
                                    consent_source: None,
                                    consent_on: None,
                                })
                                .collect();
                            if rules::missing(
                                &temp,
                                &temp_person,
                                &routes_vec,
                                has_draft,
                                &rules,
                            )
                            .is_some()
                            {
                                status = Status::NotReady;
                                due_on = None;
                            }
                        }
                        let existing_lead =
                            crate::store::leads::lead_for(tx, campaign_id, person_id)?;
                        let lead_id = match existing_lead {
                            Some(lead) => lead.id,
                            None => crate::store::leads::insert_lead(
                                tx,
                                &Lead {
                                    id: 0,
                                    campaign_id,
                                    person_id,
                                    status,
                                    status_since,
                                    fit,
                                    fit_reason: fit_reason.clone(),
                                    why_person: why_person.clone(),
                                    guess: String::new(),
                                    next_step: next_step.clone(),
                                    due_on,
                                    skip_until: None,
                                    snoozed_from: None,
                                    sent_count,
                                    close_reason: if status == Status::Closed {
                                        close_reason.clone()
                                    } else {
                                        None
                                    },
                                    deal_minor: None,
                                    deal_currency: None,
                                },
                            )?,
                        };
                        if index == main_index {
                            for spec in &message_specs {
                                insert_message_if_new(tx, lead_id, spec, &mut counts)?;
                            }
                            insert_history_events(
                                tx,
                                profile_id,
                                person_id,
                                lead_id,
                                &account.record,
                                status_since,
                            )?;
                        }
                    }
                }

                for row in &campaign.research {
                    if crate::store::lookups::lookup_by_key(tx, &row.request_id)?.is_some() {
                        continue;
                    }
                    let domain = row.domain.trim().to_ascii_lowercase();
                    let charged = row.charged_micro;
                    let result_json = row.result.as_ref().map(|value| {
                        value
                            .get("result")
                            .cloned()
                            .unwrap_or_else(|| value.clone())
                    });
                    crate::store::lookups::insert_lookup(
                        tx,
                        &Lookup {
                            id: 0,
                            campaign_id,
                            recipe: "import".into(),
                            step: row.operation.clone(),
                            endpoint: endpoint_for(&row.operation, &row.provider),
                            idem_key: row.request_id.clone(),
                            request_json: json!({
                                "domain": row.domain,
                                "operation": row.operation,
                                "provider": row.provider,
                            }),
                            cap_micro: charged.unwrap_or(0).max(0),
                            charged_micro: charged,
                            state: lookup_state(&row.status),
                            call_id: row.call_id.clone(),
                            company_id: domain_company.get(&domain).copied(),
                            person_id: lookup_people.get(&row.request_id).copied(),
                            result_json,
                            at: to_timestamp(row.day.unwrap_or_else(crate::today)),
                        },
                    )?;
                    counts.lookups += 1;
                }
            }
        }
        Ok(counts)
    })?;
    Ok(ImportReport {
        counts,
        unresolved: unresolved.into_iter().collect(),
    })
}
