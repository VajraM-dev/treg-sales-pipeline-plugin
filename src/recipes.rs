//! Named lookup sequences: what they cost, and running them within a budget.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::Date;
use rusqlite::Transaction;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::model::{
    Campaign, CheckResult, Company, Fit, Lead, Lookup, LookupState, Person, Route, RouteKind,
    Signal, Status,
};
use crate::rules::{normalize_domain, parse_usd};
use crate::store::{Store, contacts, leads as lead_store, lookups, suppression};
use crate::treg::{Method, Price, Treg};
use crate::{Error, Kind, Result};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Estimate {
    pub likely_micro: i64,
    pub max_micro: i64,
    pub calls: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RunReport {
    pub saved: u32,
    pub empty: u32,
    pub skipped: u32,
    pub held: u32,
    pub unmapped: u32,
    pub charged_micro: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct RecipeFile {
    recipes: Vec<RecipeDef>,
}

#[derive(Debug, Clone, Deserialize)]
struct RecipeDef {
    id: String,
    #[serde(default)]
    title: String,
    steps: Vec<StepDef>,
}

#[derive(Debug, Clone, Deserialize)]
struct StepDef {
    id: String,
    endpoint: String,
    #[serde(default)]
    method: Option<String>,
    for_each: String,
    #[serde(default = "one_call")]
    max_calls: u32,
    rows: u32,
    max_usd: String,
    body: Value,
    save: String,
    #[serde(default)]
    list: Option<String>,
    #[serde(default)]
    map: BTreeMap<String, String>,
    #[serde(default)]
    label: Option<String>,
}

fn one_call() -> u32 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Save {
    Company,
    Signal,
    Person,
    Email,
    EmailCheck,
}

fn usage(message: impl Into<String>) -> Error {
    Error::new(Kind::Usage, "usage", message)
}

fn budget_missing() -> Error {
    Error::new(
        Kind::NeedsPerson,
        "budget_missing",
        "Approve a budget for this bet first.",
    )
}

fn budget_exceeded() -> Error {
    Error::new(
        Kind::NeedsPerson,
        "budget_exceeded",
        "The approved budget is not enough for this lookup.",
    )
}

fn parse_recipes(text: &str) -> Result<RecipeFile> {
    serde_json::from_str(text).map_err(|_| usage("The recipe file could not be read."))
}

fn find_recipe<'a>(file: &'a RecipeFile, id: &str) -> Result<&'a RecipeDef> {
    file.recipes
        .iter()
        .find(|recipe| recipe.id == id)
        .ok_or_else(|| {
            Error::new(
                Kind::Failure,
                "not_found",
                "There is no recipe with that name.",
            )
        })
}

fn step_method(step: &StepDef) -> Result<Method> {
    match step
        .method
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_uppercase)
        .as_deref()
    {
        None | Some("POST") => Ok(Method::Post),
        Some("GET") => Ok(Method::Get),
        _ => Err(usage("A lookup can only be sent or fetched.")),
    }
}

fn save_kind(step: &StepDef) -> Result<Save> {
    match step.save.as_str() {
        "company" => Ok(Save::Company),
        "signal" => Ok(Save::Signal),
        "person" => Ok(Save::Person),
        "email" => Ok(Save::Email),
        "email_check" => Ok(Save::EmailCheck),
        _ => Err(usage(
            "The recipe asks to save something that is not known.",
        )),
    }
}

fn validate_step(step: &StepDef) -> Result<()> {
    let method = step_method(step)?;
    if !matches!(step.for_each.as_str(), "bet" | "company" | "person") {
        return Err(usage(
            "The recipe asks to repeat over something that is not known.",
        ));
    }
    save_kind(step)?;
    parse_usd(&step.max_usd)?;
    if step.rows == 0 {
        return Err(usage("A lookup must allow at least one row."));
    }
    if step.max_calls == 0 {
        return Err(usage("A lookup must allow at least one call."));
    }
    if step.endpoint.trim().is_empty() {
        return Err(usage("The recipe has a lookup without an endpoint."));
    }
    let body = step
        .body
        .as_object()
        .ok_or_else(|| usage("A lookup body must be a list of named values."))?;
    if let Some(limit) = body.get("limit").and_then(Value::as_u64)
        && limit != u64::from(step.rows)
    {
        return Err(usage("The recipe asks for more rows than it allows."));
    }
    if method == Method::Get {
        for value in body.values() {
            match value {
                Value::String(text) if text == "{bet.countries}" => {
                    return Err(usage(
                        "Each field of a GET lookup body must be text, a number or true or false.",
                    ));
                }
                Value::String(_) | Value::Number(_) | Value::Bool(_) => {}
                _ => {
                    return Err(usage(
                        "Each field of a GET lookup body must be text, a number or true or false.",
                    ));
                }
            }
        }
    }
    Ok(())
}

fn price_steps(t: &dyn Treg, recipe: &RecipeDef) -> Result<Vec<Price>> {
    let mut prices = Vec::with_capacity(recipe.steps.len());
    for step in &recipe.steps {
        let ceiling = parse_usd(&step.max_usd)?;
        prices.push(t.price(&step.endpoint, step.rows, ceiling)?);
    }
    Ok(prices)
}

pub fn estimate(t: &dyn Treg, recipe: &str, bet: &Campaign, rows: u32) -> Result<Estimate> {
    let _ = (bet, rows);
    let file = parse_recipes(include_str!("../data/recipes.json"))?;
    let recipe = find_recipe(&file, recipe)?;
    for step in &recipe.steps {
        validate_step(step)?;
    }
    let prices = price_steps(t, recipe)?;
    let mut estimate = Estimate {
        likely_micro: 0,
        max_micro: 0,
        calls: 0,
    };
    for (step, price) in recipe.steps.iter().zip(prices) {
        let calls = step.max_calls;
        estimate.calls = estimate.calls.saturating_add(calls);
        estimate.likely_micro = estimate
            .likely_micro
            .saturating_add(price.likely_micro.saturating_mul(i64::from(calls)));
        estimate.max_micro = estimate
            .max_micro
            .saturating_add(price.max_micro.saturating_mul(i64::from(calls)));
    }
    Ok(estimate)
}

/// Uses the recipes built into the program.
pub fn run(
    s: &mut Store,
    t: &dyn Treg,
    recipe: &str,
    campaign_id: i64,
    rows: u32,
    today: Date,
) -> Result<RunReport> {
    run_from(
        include_str!("../data/recipes.json"),
        s,
        t,
        recipe,
        campaign_id,
        rows,
        today,
    )
}

/// The same as `run`, with the text of a recipe file, so tests do not depend on the built-in one.
pub fn run_from(
    recipes: &str,
    s: &mut Store,
    t: &dyn Treg,
    recipe: &str,
    campaign_id: i64,
    rows: u32,
    today: Date,
) -> Result<RunReport> {
    let _ = rows;
    let file = parse_recipes(recipes)?;
    let recipe = find_recipe(&file, recipe)?;
    for step in &recipe.steps {
        validate_step(step)?;
    }
    let campaign = crate::store::profiles::campaign(s.read(), campaign_id)?
        .ok_or_else(|| Error::new(Kind::Failure, "not_found", "That bet could not be found."))?;
    if lookups::latest_budget(s.read(), campaign_id)?.is_none() {
        return Err(budget_missing());
    }
    let prices = price_steps(t, recipe)?;
    let info = RunInfo {
        recipe,
        campaign: &campaign,
        today,
    };
    let mut report = RunReport::default();
    for (step, price) in recipe.steps.iter().zip(prices) {
        run_step(s, t, &info, step, price, &mut report)?;
    }
    Ok(report)
}

struct RunInfo<'a> {
    recipe: &'a RecipeDef,
    campaign: &'a Campaign,
    today: Date,
}

#[derive(Debug, Clone)]
struct PersonTarget {
    person: Person,
    company: Option<Company>,
    email: Option<String>,
    routes: Vec<Route>,
}

#[derive(Debug, Clone)]
enum Target {
    Bet,
    Company(Company),
    Person(Box<PersonTarget>),
}

impl Target {
    fn company(&self) -> Option<&Company> {
        match self {
            Target::Company(company) => Some(company),
            Target::Person(person) => person.company.as_ref(),
            Target::Bet => None,
        }
    }

    fn person(&self) -> Option<&Person> {
        match self {
            Target::Person(person) => Some(&person.person),
            _ => None,
        }
    }

    fn email(&self) -> Option<&str> {
        match self {
            Target::Person(person) => person.email.as_deref(),
            _ => None,
        }
    }

    fn person_id(&self) -> Option<i64> {
        self.person().map(|person| person.id)
    }

    fn company_id(&self) -> Option<i64> {
        self.company().map(|company| company.id)
    }
}

fn person_blocked(conn: &rusqlite::Connection, target: &PersonTarget) -> Result<bool> {
    let mut values: Vec<&str> = target
        .routes
        .iter()
        .filter(|route| route.kind == RouteKind::Email)
        .map(|route| route.value.as_str())
        .collect();
    if let Some(email) = target.email.as_deref()
        && !values.contains(&email)
    {
        values.push(email);
    }
    if let Some(domain) = target
        .company
        .as_ref()
        .and_then(|company| company.domain.as_deref())
    {
        values.push(domain);
    }
    if values.is_empty() {
        return Ok(false);
    }
    suppression::hit(conn, &values)
}

fn targets_for_step(
    conn: &rusqlite::Connection,
    step: &StepDef,
    save: Save,
    campaign: &Campaign,
    report: &mut RunReport,
) -> Result<Vec<Target>> {
    match step.for_each.as_str() {
        "bet" => Ok(vec![Target::Bet]),
        "company" => {
            let mut targets = Vec::new();
            for company in contacts::campaign_companies(conn, campaign.id)? {
                if let Some(domain) = company.domain.as_deref()
                    && !domain.trim().is_empty()
                    && suppression::hit(conn, &[domain.trim()])?
                {
                    report.skipped = report.skipped.saturating_add(1);
                    continue;
                }
                targets.push(Target::Company(company));
            }
            Ok(targets)
        }
        "person" => {
            let mut targets = Vec::new();
            for lead in lead_store::leads_in_campaign(conn, campaign.id)? {
                if lead.fit == Fit::No {
                    continue;
                }
                let Some(person) = contacts::person(conn, lead.person_id)? else {
                    continue;
                };
                let company = match person.company_id {
                    Some(id) => contacts::company(conn, id)?,
                    None => None,
                };
                let routes = contacts::routes(conn, person.id)?;
                let email = match save {
                    Save::Email => {
                        if routes.iter().any(|route| route.kind == RouteKind::Email) {
                            continue;
                        }
                        None
                    }
                    Save::EmailCheck => {
                        let Some(route) = routes.iter().find(|route| {
                            route.kind == RouteKind::Email && route.result == CheckResult::Unchecked
                        }) else {
                            continue;
                        };
                        Some(route.value.clone())
                    }
                    _ => routes
                        .iter()
                        .find(|route| route.kind == RouteKind::Email)
                        .map(|route| route.value.clone()),
                };
                let target = PersonTarget {
                    person,
                    company,
                    email,
                    routes,
                };
                if person_blocked(conn, &target)? {
                    report.skipped = report.skipped.saturating_add(1);
                    continue;
                }
                targets.push(Target::Person(Box::new(target)));
            }
            Ok(targets)
        }
        _ => Ok(Vec::new()),
    }
}

fn bet_field(campaign: &Campaign, name: &str) -> Option<String> {
    match name {
        "id" => Some(campaign.id.to_string()),
        "profile_id" => Some(campaign.profile_id.to_string()),
        "kind" => Some(campaign.kind.as_str().to_string()),
        "title" => Some(campaign.title.clone()),
        "state" => Some(campaign.state.as_str().to_string()),
        "segment" => Some(campaign.segment.clone()),
        "problem" => Some(campaign.problem.clone()),
        "buyer" => Some(campaign.buyer.clone()),
        "offer" => Some(campaign.offer.clone()),
        "proof" => Some(campaign.proof.clone()),
        "evidence" => Some(campaign.evidence.clone()),
        "created_at" => Some(campaign.created_at.to_string()),
        _ => None,
    }
}

fn placeholder(key: &str, campaign: &Campaign, target: &Target) -> Option<String> {
    match key {
        "bet.countries" => {
            if campaign.countries.is_empty() {
                None
            } else {
                Some(campaign.countries.join(", "))
            }
        }
        "company.name" => target.company().map(|company| company.name.clone()),
        "company.domain" => target.company().and_then(|company| company.domain.clone()),
        "person.name" => target.person().map(|person| person.name.clone()),
        "person.email" => target.email().map(str::to_string),
        _ => key
            .strip_prefix("bet.")
            .and_then(|name| bet_field(campaign, name)),
    }
}

fn render_string(
    text: &str,
    campaign: &Campaign,
    target: &Target,
    method: Method,
) -> Option<Value> {
    if text == "{bet.countries}" {
        if method == Method::Get || campaign.countries.is_empty() {
            return None;
        }
        return Some(Value::Array(
            campaign
                .countries
                .iter()
                .cloned()
                .map(Value::String)
                .collect(),
        ));
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let value = placeholder(&after[..end], campaign, target)?;
        out.push_str(&value);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    if out.trim().is_empty() {
        None
    } else {
        Some(Value::String(out))
    }
}

fn render_value(
    value: &Value,
    campaign: &Campaign,
    target: &Target,
    method: Method,
) -> Option<Value> {
    match value {
        Value::String(text) => render_string(text, campaign, target, method),
        Value::Number(_) | Value::Bool(_) => Some(value.clone()),
        Value::Array(items) => {
            if matches!(method, Method::Get) {
                return None;
            }
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(render_value(item, campaign, target, method)?);
            }
            Some(Value::Array(out))
        }
        Value::Object(fields) => {
            if matches!(method, Method::Get) {
                return None;
            }
            let mut out = serde_json::Map::new();
            for (name, item) in fields {
                out.insert(name.clone(), render_value(item, campaign, target, method)?);
            }
            Some(Value::Object(out))
        }
        Value::Null => None,
    }
}

fn render_body(
    step: &StepDef,
    campaign: &Campaign,
    target: &Target,
    method: Method,
) -> Option<Value> {
    let fields = step.body.as_object()?;
    let mut out = serde_json::Map::new();
    for (name, value) in fields {
        out.insert(name.clone(), render_value(value, campaign, target, method)?);
    }
    Some(Value::Object(out))
}

fn make_key(
    campaign_id: i64,
    method: Method,
    endpoint: &str,
    body: &Value,
    date: Option<Date>,
) -> String {
    let method = match method {
        Method::Post => "POST",
        Method::Get => "GET",
    };
    let input = Value::Array(vec![
        Value::from(campaign_id),
        Value::String(method.to_string()),
        Value::String(endpoint.to_string()),
        body.clone(),
    ]);
    let mut bytes = serde_json::to_vec(&input).unwrap_or_default();
    if let Some(date) = date {
        bytes.push(b'|');
        bytes.extend_from_slice(date.to_string().as_bytes());
    }
    let digest = Sha256::digest(&bytes);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest.iter() {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 15) as usize] as char);
    }
    out
}

fn within_a_day(at: Timestamp) -> bool {
    Timestamp::now().as_second().saturating_sub(at.as_second()) <= 24 * 60 * 60
}

fn run_step(
    s: &mut Store,
    t: &dyn Treg,
    info: &RunInfo<'_>,
    step: &StepDef,
    price: Price,
    report: &mut RunReport,
) -> Result<()> {
    let method = step_method(step)?;
    let save = save_kind(step)?;
    let targets = targets_for_step(s.read(), step, save, info.campaign, report)?;
    for target in targets {
        let Some(body) = render_body(step, info.campaign, &target, method) else {
            report.skipped = report.skipped.saturating_add(1);
            continue;
        };
        let date = (save == Save::Signal).then_some(info.today);
        let key = make_key(info.campaign.id, method, &step.endpoint, &body, date);
        let existing = lookups::lookup_by_key(s.read(), &key)?;
        let mut old_cap = 0i64;
        let mut existing_id = 0i64;
        if let Some(lookup) = existing {
            match lookup.state {
                LookupState::Done | LookupState::Empty | LookupState::Failed => continue,
                LookupState::Held => {
                    if !within_a_day(lookup.at) {
                        continue;
                    }
                    old_cap = lookup.cap_micro;
                    existing_id = lookup.id;
                }
                LookupState::Pending => {
                    old_cap = lookup.cap_micro;
                    existing_id = lookup.id;
                }
            }
        }

        let budget =
            lookups::latest_budget(s.read(), info.campaign.id)?.ok_or_else(budget_missing)?;
        let spent = lookups::charged_micro(s.read(), info.campaign.id)?;
        let reserved = lookups::reserved_micro(s.read(), info.campaign.id)?;
        let other_reserved = reserved.saturating_sub(old_cap);
        let total = spent
            .checked_add(other_reserved)
            .and_then(|value| value.checked_add(price.max_micro));
        if total.is_none_or(|value| value > budget.limit_micro) {
            return Err(budget_exceeded());
        }

        let mut record = Lookup {
            id: existing_id,
            campaign_id: info.campaign.id,
            recipe: info.recipe.id.clone(),
            step: step.id.clone(),
            endpoint: step.endpoint.clone(),
            idem_key: key.clone(),
            request_json: body.clone(),
            cap_micro: price.max_micro,
            charged_micro: None,
            state: LookupState::Pending,
            call_id: None,
            company_id: target.company_id(),
            person_id: target.person_id(),
            result_json: None,
            at: Timestamp::now(),
        };
        let lookup_id = s.write(|tx| {
            if record.id == 0 {
                lookups::insert_lookup(tx, &record)
            } else {
                lookups::update_lookup(tx, &record)?;
                Ok(record.id)
            }
        })?;
        record.id = lookup_id;

        match t.call(method, &step.endpoint, &body, price.max_micro, &key) {
            Ok(reply) => {
                if let Some(charged) = reply.charged_micro {
                    let call_id = reply.call_id.clone();
                    let result = reply.result.clone();
                    let outcome = s.write(|tx| {
                        let outcome = save_result(tx, info, step, save, &target, &result)?;
                        record.state = if outcome.empty {
                            LookupState::Empty
                        } else {
                            LookupState::Done
                        };
                        record.charged_micro = Some(charged);
                        record.call_id = Some(call_id.clone());
                        record.result_json = Some(result.clone());
                        record.at = Timestamp::now();
                        lookups::update_lookup(tx, &record)?;
                        Ok(outcome)
                    })?;
                    report.charged_micro = report.charged_micro.saturating_add(charged);
                    if outcome.empty {
                        report.empty = report.empty.saturating_add(1);
                    } else {
                        report.saved = report.saved.saturating_add(outcome.saved);
                        report.unmapped = report.unmapped.saturating_add(outcome.unmapped);
                    }
                } else {
                    record.state = LookupState::Held;
                    record.call_id = Some(reply.call_id);
                    record.charged_micro = None;
                    record.result_json = None;
                    record.at = Timestamp::now();
                    s.write(|tx| lookups::update_lookup(tx, &record))?;
                    report.held = report.held.saturating_add(1);
                }
            }
            Err(error) if error.code == "treg_missing" => {
                record.state = LookupState::Failed;
                record.charged_micro = Some(0);
                record.result_json = None;
                record.at = Timestamp::now();
                let _ = s.write(|tx| lookups::update_lookup(tx, &record));
                return Err(error);
            }
            Err(error) => {
                let known_failure = matches!(error.code, "lookup_held" | "treg_failed");
                record.state = LookupState::Held;
                record.charged_micro = None;
                record.result_json = None;
                record.at = Timestamp::now();
                s.write(|tx| lookups::update_lookup(tx, &record))?;
                if known_failure {
                    report.held = report.held.saturating_add(1);
                    continue;
                }
                return Err(error);
            }
        }
    }
    Ok(())
}

#[derive(Debug, Default)]
struct SaveOutcome {
    empty: bool,
    saved: u32,
    unmapped: u32,
}

enum Rows {
    Empty,
    Some(Vec<Value>),
}

fn extract_rows(step: &StepDef, result: &Value) -> Rows {
    if let Some(list) = &step.list {
        let Some(value) = result.pointer(list) else {
            return Rows::Empty;
        };
        match value {
            Value::Null => Rows::Empty,
            Value::Array(items) if items.is_empty() => Rows::Empty,
            Value::Array(items) => Rows::Some(items.clone()),
            other => Rows::Some(vec![other.clone()]),
        }
    } else if result.is_null() {
        Rows::Empty
    } else {
        Rows::Some(vec![result.clone()])
    }
}

fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => {
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_string())
        }
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

fn required_str(row: &Value, map: &BTreeMap<String, String>, name: &str) -> Option<String> {
    map.get(name)
        .and_then(|pointer| row.pointer(pointer))
        .and_then(scalar_text)
}

fn optional_str(row: &Value, map: &BTreeMap<String, String>, name: &str) -> Option<String> {
    required_str(row, map, name)
}

fn parse_date(text: &str) -> Option<Date> {
    let text = text.trim();
    let head = text.get(..10)?;
    if let Some(next) = text[10..].chars().next()
        && !matches!(next, 'T' | 't' | ' ')
    {
        return None;
    }
    head.parse::<Date>().ok()
}

fn country_name(value: &str) -> String {
    if value.trim().is_empty() {
        return String::new();
    }
    let code = value.trim().to_ascii_uppercase();
    let name = match code.as_str() {
        "IE" | "IRL" => "Ireland",
        "GB" | "UK" | "GBR" => "United Kingdom",
        "US" | "USA" => "United States",
        "FR" | "FRA" => "France",
        "DE" | "DEU" => "Germany",
        "ES" | "ESP" => "Spain",
        "IT" | "ITA" => "Italy",
        "NL" | "NLD" => "Netherlands",
        "BE" | "BEL" => "Belgium",
        "LU" | "LUX" => "Luxembourg",
        "AT" | "AUT" => "Austria",
        "CH" | "CHE" => "Switzerland",
        "PT" | "PRT" => "Portugal",
        "SE" | "SWE" => "Sweden",
        "FI" | "FIN" => "Finland",
        "DK" | "DNK" => "Denmark",
        "NO" | "NOR" => "Norway",
        "IS" | "ISL" => "Iceland",
        "PL" | "POL" => "Poland",
        "CZ" | "CZE" => "Czechia",
        "SK" | "SVK" => "Slovakia",
        "HU" | "HUN" => "Hungary",
        "RO" | "ROU" => "Romania",
        "BG" | "BGR" => "Bulgaria",
        "GR" | "GRC" => "Greece",
        "HR" | "HRV" => "Croatia",
        "SI" | "SVN" => "Slovenia",
        "EE" | "EST" => "Estonia",
        "LV" | "LVA" => "Latvia",
        "LT" | "LTU" => "Lithuania",
        "MT" | "MLT" => "Malta",
        "CY" | "CYP" => "Cyprus",
        "IN" | "IND" => "India",
        "AU" | "AUS" => "Australia",
        "NZ" | "NZL" => "New Zealand",
        "CA" | "CAN" => "Canada",
        "MX" | "MEX" => "Mexico",
        "BR" | "BRA" => "Brazil",
        "AR" | "ARG" => "Argentina",
        "ZA" | "ZAF" => "South Africa",
        "SG" | "SGP" => "Singapore",
        "JP" | "JPN" => "Japan",
        "CN" | "CHN" => "China",
        "HK" | "HKG" => "Hong Kong",
        "KR" | "KOR" => "South Korea",
        "TW" | "TWN" => "Taiwan",
        "AE" | "ARE" => "United Arab Emirates",
        "IL" | "ISR" => "Israel",
        "TR" | "TUR" => "Turkey",
        "SA" | "SAU" => "Saudi Arabia",
        _ => return value.to_string(),
    };
    name.to_string()
}

fn save_result(
    tx: &Transaction,
    info: &RunInfo<'_>,
    step: &StepDef,
    save: Save,
    target: &Target,
    result: &Value,
) -> Result<SaveOutcome> {
    if matches!(save, Save::Email | Save::EmailCheck) {
        return save_email(tx, step, save, target, result, info.today);
    }
    let rows = match extract_rows(step, result) {
        Rows::Empty => {
            return Ok(SaveOutcome {
                empty: true,
                ..SaveOutcome::default()
            });
        }
        Rows::Some(rows) => rows,
    };
    let mut outcome = SaveOutcome::default();
    for row in &rows {
        let result = match save {
            Save::Company => save_company(tx, step, info.campaign, row)?,
            Save::Signal => save_signal(tx, step, target, row, info.today)?,
            Save::Person => save_person(
                tx,
                step,
                info.recipe,
                info.campaign,
                target,
                row,
                info.today,
            )?,
            Save::Email | Save::EmailCheck => true,
        };
        if result {
            outcome.saved = outcome.saved.saturating_add(1);
        } else {
            outcome.unmapped = outcome.unmapped.saturating_add(1);
        }
    }
    Ok(outcome)
}

fn save_email(
    tx: &Transaction,
    step: &StepDef,
    save: Save,
    target: &Target,
    result: &Value,
    today: Date,
) -> Result<SaveOutcome> {
    let rows = match extract_rows(step, result) {
        Rows::Empty => {
            return Ok(SaveOutcome {
                empty: true,
                ..SaveOutcome::default()
            });
        }
        Rows::Some(rows) => rows,
    };
    let single = rows.len() == 1;
    let mut outcome = SaveOutcome::default();
    let mut saw_empty = false;
    for row in &rows {
        let name = match save {
            Save::Email => "email",
            Save::EmailCheck => "result",
            _ => return Ok(outcome),
        };
        let Some(pointer) = step.map.get(name) else {
            outcome.unmapped = outcome.unmapped.saturating_add(1);
            continue;
        };
        let Some(value) = row.pointer(pointer) else {
            saw_empty = true;
            if single {
                return Ok(SaveOutcome {
                    empty: true,
                    ..SaveOutcome::default()
                });
            }
            continue;
        };
        if value.is_null()
            || matches!(value, Value::Array(items) if items.is_empty())
            || matches!(value, Value::String(text) if text.trim().is_empty())
        {
            saw_empty = true;
            if single {
                return Ok(SaveOutcome {
                    empty: true,
                    ..SaveOutcome::default()
                });
            }
            continue;
        }
        let Some(text) = scalar_text(value) else {
            outcome.unmapped = outcome.unmapped.saturating_add(1);
            continue;
        };
        match save {
            Save::Email => {
                let Some(person) = target.person() else {
                    outcome.unmapped = outcome.unmapped.saturating_add(1);
                    continue;
                };
                let routes = contacts::routes(tx, person.id)?;
                if routes
                    .iter()
                    .any(|route| route.kind == RouteKind::Email && route.value == text)
                {
                    outcome.saved = outcome.saved.saturating_add(1);
                    continue;
                }
                contacts::insert_route(
                    tx,
                    &Route {
                        id: 0,
                        person_id: person.id,
                        kind: RouteKind::Email,
                        value: text,
                        result: CheckResult::Unchecked,
                        checked_on: None,
                        consent_source: None,
                        consent_on: None,
                    },
                )?;
                outcome.saved = outcome.saved.saturating_add(1);
            }
            Save::EmailCheck => {
                let Some(person) = target.person() else {
                    outcome.unmapped = outcome.unmapped.saturating_add(1);
                    continue;
                };
                let Some(email) = target.email().map(str::to_string) else {
                    outcome.unmapped = outcome.unmapped.saturating_add(1);
                    continue;
                };
                let routes = contacts::routes(tx, person.id)?;
                let Some(mut route) = routes.into_iter().find(|route| {
                    route.kind == RouteKind::Email
                        && route.value == email
                        && route.result == CheckResult::Unchecked
                }) else {
                    outcome.unmapped = outcome.unmapped.saturating_add(1);
                    continue;
                };
                route.result = check_result(&text);
                route.checked_on = Some(today);
                contacts::update_route(tx, &route)?;
                outcome.saved = outcome.saved.saturating_add(1);
            }
            _ => {}
        }
    }
    if outcome.saved == 0 && outcome.unmapped == 0 && saw_empty {
        outcome.empty = true;
    }
    Ok(outcome)
}

fn check_result(text: &str) -> CheckResult {
    match text.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "valid" => CheckResult::Valid,
        "invalid" => CheckResult::Invalid,
        "catch_all" | "accept_all" => CheckResult::CatchAll,
        "risky" => CheckResult::Risky,
        "unknown" => CheckResult::Unknown,
        _ => CheckResult::Unknown,
    }
}

fn save_company(
    tx: &Transaction,
    step: &StepDef,
    campaign: &Campaign,
    row: &Value,
) -> Result<bool> {
    let Some(name) = required_str(row, &step.map, "name") else {
        return Ok(false);
    };
    let domain = match step.map.get("domain") {
        Some(_) => {
            let Some(raw) = required_str(row, &step.map, "domain") else {
                return Ok(false);
            };
            match normalize_domain(&raw) {
                Ok(domain) => Some(domain),
                Err(_) => return Ok(false),
            }
        }
        None => None,
    };
    let industry = optional_str(row, &step.map, "industry").unwrap_or_default();
    let size = optional_str(row, &step.map, "size").unwrap_or_default();
    let city = optional_str(row, &step.map, "city").unwrap_or_default();
    let country = optional_str(row, &step.map, "country")
        .map(|value| country_name(&value))
        .unwrap_or_default();
    let company_id = match domain.as_deref() {
        Some(domain) => match contacts::company_by_domain(tx, campaign.profile_id, domain)? {
            Some(company) => company.id,
            None => contacts::insert_company(
                tx,
                &Company {
                    id: 0,
                    profile_id: campaign.profile_id,
                    name,
                    domain: Some(domain.to_string()),
                    industry,
                    size,
                    city,
                    country,
                },
            )?,
        },
        None => contacts::insert_company(
            tx,
            &Company {
                id: 0,
                profile_id: campaign.profile_id,
                name,
                domain: None,
                industry,
                size,
                city,
                country,
            },
        )?,
    };
    contacts::link_campaign_company(tx, campaign.id, company_id)?;
    Ok(true)
}

fn save_signal(
    tx: &Transaction,
    step: &StepDef,
    target: &Target,
    row: &Value,
    today: Date,
) -> Result<bool> {
    let Some(company) = target.company() else {
        return Ok(false);
    };
    let Some(fact) = required_str(row, &step.map, "fact") else {
        return Ok(false);
    };
    let Some(url) = required_str(row, &step.map, "url") else {
        return Ok(false);
    };
    if !url.starts_with("https://") || url.len() <= "https://".len() {
        return Ok(false);
    }
    let Some(dated_on) = required_str(row, &step.map, "dated_on")
        .as_deref()
        .and_then(parse_date)
    else {
        return Ok(false);
    };
    let label = optional_str(row, &step.map, "label")
        .or_else(|| step.label.clone())
        .unwrap_or_default();
    let existing = contacts::signals(tx, company.id)?
        .into_iter()
        .any(|signal| signal.url == url && signal.fact == fact);
    if !existing {
        contacts::insert_signal(
            tx,
            &Signal {
                id: 0,
                company_id: company.id,
                fact,
                label,
                url,
                dated_on,
                checked_on: today,
            },
        )?;
    }
    Ok(true)
}

fn save_person(
    tx: &Transaction,
    step: &StepDef,
    recipe: &RecipeDef,
    campaign: &Campaign,
    target: &Target,
    row: &Value,
    today: Date,
) -> Result<bool> {
    let Some(name) = required_str(row, &step.map, "name") else {
        return Ok(false);
    };
    let role = optional_str(row, &step.map, "role").unwrap_or_default();
    let city = optional_str(row, &step.map, "city").unwrap_or_default();
    let country = optional_str(row, &step.map, "country")
        .map(|value| country_name(&value))
        .unwrap_or_default();
    let source_url = optional_str(row, &step.map, "url").unwrap_or_default();
    let source_label = step
        .label
        .clone()
        .filter(|label| !label.trim().is_empty())
        .unwrap_or_else(|| recipe.title.clone());
    let company = target.company();
    let company_id = company.map(|company| company.id);
    let company_name = company
        .map(|company| company.name.clone())
        .unwrap_or_default();
    let person_id = match contacts::person_by_name_and_company(
        tx,
        campaign.profile_id,
        &name,
        &company_name,
    )? {
        Some(mut person) => {
            let mut changed = false;
            if !role.is_empty() {
                person.role = role;
                changed = true;
            }
            if !city.is_empty() {
                person.city = city;
                changed = true;
            }
            if !country.is_empty() {
                person.country = country;
                changed = true;
            }
            if !source_url.is_empty() {
                person.source_url = source_url;
                changed = true;
            }
            if person.source_label.is_empty() && !source_label.is_empty() {
                person.source_label = source_label;
                changed = true;
            }
            if changed {
                contacts::update_person(tx, &person)?;
            }
            person.id
        }
        None => contacts::insert_person(
            tx,
            &Person {
                id: 0,
                profile_id: campaign.profile_id,
                company_id,
                name,
                role,
                city,
                country,
                source_label,
                source_url,
                found_on: today,
            },
        )?,
    };
    if let Some(company) = company {
        contacts::link_campaign_company(tx, campaign.id, company.id)?;
    }
    if lead_store::lead_for(tx, campaign.id, person_id)?.is_none() {
        lead_store::insert_lead(
            tx,
            &Lead {
                id: 0,
                campaign_id: campaign.id,
                person_id,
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
            },
        )?;
    }
    Ok(true)
}
