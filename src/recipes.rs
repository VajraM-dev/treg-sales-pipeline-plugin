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
    Campaign, CampaignState, CheckResult, Company, EventKind, Fit, Lead, Lookup, LookupState,
    Person, PlanState, Route, RouteKind, Signal, Status, SuppressionKind,
};
use crate::rules::{is_shared_domain, normalize_domain, parse_usd, url_host};
use crate::service::{Blocked, company_of};
use crate::store::{Store, contacts, leads as lead_store, lookups, plans, suppression};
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
        "Approve a budget for this campaign first.",
    )
}

fn budget_exceeded() -> Error {
    Error::new(
        Kind::NeedsPerson,
        "budget_exceeded",
        "The approved budget is not enough for this lookup.",
    )
}

/// Everything saved before this stays saved.
fn budget_used_up(report: &RunReport) -> Error {
    let micro = report.charged_micro.max(0).unsigned_abs();
    let mut charged = format!("{}.{:06}", micro / 1_000_000, micro % 1_000_000);
    // Keep at least two decimals.
    while charged.ends_with('0') && charged.len() > charged.find('.').unwrap_or(0) + 3 {
        charged.pop();
    }
    Error::new(
        Kind::NeedsPerson,
        "budget_exceeded",
        format!(
            "The approved budget is used up. This run was charged ${charged} and saved {} results, which are kept.",
            report.saved
        ),
    )
}

/// The bet was stopped while this run was going. Everything saved before that stays saved.
fn bet_stopped(report: &RunReport) -> Error {
    Error::new(
        Kind::Usage,
        "usage",
        format!(
            "The campaign was stopped. This run saved {} results so far, which are kept.",
            report.saved
        ),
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
    let _ = bet;
    if rows == 0 {
        return Err(usage("A lookup must allow at least one row."));
    }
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
        let calls = match step.for_each.as_str() {
            "bet" => step.max_calls,
            "company" | "person" => rows.saturating_mul(step.max_calls),
            _ => 0,
        };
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

/// A guess at what it costs to find one person who is ready to write to: the highest price of the
/// lookups in a plan, when every second company gives one person with a good address.
pub fn person_cost() -> Result<i64> {
    let file = parse_recipes(include_str!("../data/recipes.json"))?;
    let mut sum = 0;
    for id in ["find_companies", "find_people", "find_emails"] {
        for step in &find_recipe(&file, id)?.steps {
            let price = parse_usd(&step.max_usd)?;
            sum += match step.for_each.as_str() {
                "bet" => price / i64::from(step.rows.max(1)),
                _ => price,
            };
        }
    }
    Ok(sum * 2)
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
    let file = parse_recipes(recipes)?;
    let recipe = find_recipe(&file, recipe)?;
    for step in &recipe.steps {
        validate_step(step)?;
    }
    if rows == 0 {
        return Err(usage("A lookup must allow at least one row."));
    }
    let campaign = crate::store::profiles::campaign(s.read(), campaign_id)?.ok_or_else(|| {
        Error::new(
            Kind::Failure,
            "not_found",
            "That campaign could not be found.",
        )
    })?;
    if campaign.state != CampaignState::Running {
        return Err(usage("Start the campaign first."));
    }
    if lookups::latest_budget(s.read(), campaign_id)?.is_none() {
        return Err(budget_missing());
    }
    let prices = price_steps(t, recipe)?;
    let info = RunInfo {
        recipe,
        campaign: &campaign,
        today,
        rows,
    };
    let mut report = RunReport::default();
    let mut made_any = false;
    for (step, price) in recipe.steps.iter().zip(prices) {
        run_step(s, t, &info, step, price, &mut report, &mut made_any)?;
    }
    Ok(report)
}

struct RunInfo<'a> {
    recipe: &'a RecipeDef,
    campaign: &'a Campaign,
    today: Date,
    rows: u32,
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

    /// How many addresses of this person are dead, or `None` without any.
    fn dead_emails(&self) -> Option<String> {
        let Target::Person(person) = self else {
            return None;
        };
        let dead = person
            .routes
            .iter()
            .filter(|route| route.kind == RouteKind::Email && route.result == CheckResult::Invalid)
            .count();
        (dead > 0).then(|| format!("{dead} dead"))
    }

    fn person_id(&self) -> Option<i64> {
        self.person().map(|person| person.id)
    }

    fn company_id(&self) -> Option<i64> {
        self.company().map(|company| company.id)
    }
}

fn targets_for_step(
    conn: &rusqlite::Connection,
    step: &StepDef,
    save: Save,
    campaign: &Campaign,
    report: &mut RunReport,
) -> Result<Vec<Target>> {
    let blocked = Blocked::load(conn)?;
    let fits = contacts::company_fits(conn, campaign.id)?;
    // A plan pays only for companies and people that were checked and fit.
    let checked_only = plans::open_plan_of(conn, campaign.id)?
        .is_some_and(|plan| plan.state == PlanState::Approved);
    match step.for_each.as_str() {
        "bet" => Ok(vec![Target::Bet]),
        "company" => {
            let mut targets = Vec::new();
            for company in contacts::campaign_companies(conn, campaign.id)? {
                let fits = fits.get(&company.id).copied().unwrap_or(!checked_only);
                if !fits || blocked.company(Some(&company.name), company.domain.as_deref())? {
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
                if checked_only && lead.fit_reason.trim().is_empty() {
                    report.skipped = report.skipped.saturating_add(1);
                    continue;
                }
                let Some(person) = contacts::person(conn, lead.person_id)? else {
                    continue;
                };
                let company = company_of(conn, &person)?;
                let routes = contacts::routes(conn, person.id)?;
                let email = match save {
                    Save::Email => {
                        // Someone whose addresses are all dead needs another one.
                        if routes.iter().any(|route| {
                            route.kind == RouteKind::Email && route.result != CheckResult::Invalid
                        }) {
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
                let not_a_fit = target
                    .company
                    .as_ref()
                    .is_some_and(|company| fits.get(&company.id) == Some(&false));
                if not_a_fit
                    || blocked.person(&target.person, &target.routes, target.company.as_ref())?
                {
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
        "company.country_code" => target
            .company()
            .and_then(|company| country_code(&company.country))
            .map(str::to_string),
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
    if text == "{bet.titles}" {
        let titles: Vec<Value> = campaign
            .buyer
            .split(',')
            .flat_map(|part| part.split(" or "))
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map(Value::from)
            .collect();
        return (method == Method::Post && !titles.is_empty()).then_some(Value::Array(titles));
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

const COMPANY_COUNTRY: &str = "{company.country_code}";

fn render_body(
    step: &StepDef,
    campaign: &Campaign,
    target: &Target,
    method: Method,
) -> Option<Value> {
    let fields = step.body.as_object()?;
    let mut out = serde_json::Map::new();
    for (name, value) in fields {
        // Not every company has a known country, and the lookup works without it.
        if value == COMPANY_COUNTRY
            && placeholder("company.country_code", campaign, target).is_none()
        {
            continue;
        }
        out.insert(name.clone(), render_value(value, campaign, target, method)?);
    }
    Some(Value::Object(out))
}

fn make_key(
    campaign_id: i64,
    method: Method,
    endpoint: &str,
    body: &Value,
    extra: Option<&str>,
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
    if let Some(extra) = extra {
        bytes.push(b'|');
        bytes.extend_from_slice(extra.as_bytes());
    }
    crate::hex(&Sha256::digest(&bytes))
}

fn within_a_day(at: Timestamp) -> bool {
    Timestamp::now().as_second().saturating_sub(at.as_second()) <= 24 * 60 * 60
}

enum Prepared {
    Skip,
    ExpiredHeld,
    Call(Box<Lookup>, bool),
    BudgetExceeded,
    Stopped,
}

fn run_step(
    s: &mut Store,
    t: &dyn Treg,
    info: &RunInfo<'_>,
    step: &StepDef,
    price: Price,
    report: &mut RunReport,
    made_any: &mut bool,
) -> Result<()> {
    let method = step_method(step)?;
    let save = save_kind(step)?;
    let targets = targets_for_step(s.read(), step, save, info.campaign, report)?;
    let limited = matches!(step.for_each.as_str(), "company" | "person");
    let mut calls_made = 0u32;
    for target in targets {
        if limited && calls_made >= info.rows {
            break;
        }
        let Some(body) = render_body(step, info.campaign, &target, method) else {
            report.skipped = report.skipped.saturating_add(1);
            continue;
        };
        // Another key asks again: for news every day, and for an email after each address that died.
        let extra = match save {
            Save::Signal => Some(info.today.to_string()),
            Save::Email => target.dead_emails(),
            _ => None,
        };
        let key = make_key(
            info.campaign.id,
            method,
            &step.endpoint,
            &body,
            extra.as_deref(),
        );
        let prepared = s.write(|tx| {
            let mut record;
            let mut old_cap = 0i64;
            let mut retried = false;
            if let Some(lookup) = lookups::lookup_by_key(tx, &key)? {
                match lookup.state {
                    LookupState::Done | LookupState::Empty => return Ok(Prepared::Skip),
                    LookupState::Failed => {
                        if lookup.charged_micro == Some(0) {
                            record = lookup;
                        } else {
                            return Ok(Prepared::Skip);
                        }
                    }
                    LookupState::Held => {
                        if !within_a_day(lookup.at) {
                            return Ok(Prepared::Skip);
                        }
                        old_cap = lookup.cap_micro;
                        retried = true;
                        record = lookup;
                    }
                    LookupState::Pending => {
                        if !within_a_day(lookup.at) {
                            let mut held = lookup;
                            held.state = LookupState::Held;
                            lookups::update_lookup(tx, &held)?;
                            return Ok(Prepared::ExpiredHeld);
                        }
                        old_cap = lookup.cap_micro;
                        retried = true;
                        record = lookup;
                    }
                }
            } else {
                record = Lookup {
                    id: 0,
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
            }
            record.campaign_id = info.campaign.id;
            record.recipe = info.recipe.id.clone();
            record.step = step.id.clone();
            record.endpoint = step.endpoint.clone();
            record.idem_key = key.clone();
            record.request_json = body.clone();
            record.cap_micro = price.max_micro;
            record.charged_micro = None;
            record.state = LookupState::Pending;
            record.call_id = None;
            record.company_id = target.company_id();
            record.person_id = target.person_id();
            record.result_json = None;

            let current = crate::store::profiles::campaign(tx, info.campaign.id)?;
            if current.is_none_or(|campaign| campaign.state != CampaignState::Running) {
                return Ok(Prepared::Stopped);
            }
            let budget =
                lookups::latest_budget(tx, info.campaign.id)?.ok_or_else(budget_missing)?;
            let spent = lookups::charged_micro(tx, info.campaign.id)?;
            let reserved = lookups::reserved_micro(tx, info.campaign.id)?;
            let other_reserved = reserved.saturating_sub(old_cap);
            let total = spent
                .checked_add(other_reserved)
                .and_then(|value| value.checked_add(price.max_micro));
            if total.is_none_or(|value| value > budget.limit_micro) {
                return Ok(Prepared::BudgetExceeded);
            }
            if record.id == 0 {
                record.id = lookups::insert_lookup(tx, &record)?;
            } else {
                lookups::update_lookup(tx, &record)?;
            }
            Ok(Prepared::Call(Box::new(record), retried))
        })?;
        let (record, retried) = match prepared {
            Prepared::Skip => continue,
            Prepared::ExpiredHeld => {
                report.held = report.held.saturating_add(1);
                continue;
            }
            Prepared::Call(record, retried) => (*record, retried),
            Prepared::BudgetExceeded => {
                return Err(if *made_any {
                    budget_used_up(report)
                } else {
                    budget_exceeded()
                });
            }
            Prepared::Stopped => return Err(bet_stopped(report)),
        };
        calls_made = calls_made.saturating_add(1);
        *made_any = true;
        let mut record = record;

        match t.call(method, &step.endpoint, &body, price.max_micro, &key) {
            Ok(reply) => {
                if reply.http_status >= 400 {
                    // 409 and 410 mean the call with this key is still running or its answer is
                    // gone. A charge of 0 is not proof that nothing was charged, so keep it held
                    // with its cap reserved.
                    if matches!(reply.http_status, 409 | 410) {
                        record.state = LookupState::Held;
                        record.charged_micro = reply.charged_micro.filter(|&charge| charge > 0);
                        record.call_id = Some(reply.call_id);
                        record.result_json = None;
                        s.write(|tx| lookups::update_lookup(tx, &record))?;
                        if let Some(charged) = record.charged_micro {
                            report.charged_micro = report.charged_micro.saturating_add(charged);
                        }
                        report.held = report.held.saturating_add(1);
                        continue;
                    }
                    let charged = reply.charged_micro;
                    // An unknown charge stays held, so its cap keeps counting against the budget.
                    record.state = if charged.is_some() {
                        LookupState::Failed
                    } else {
                        LookupState::Held
                    };
                    record.charged_micro = charged;
                    record.call_id = Some(reply.call_id);
                    record.result_json = None;
                    s.write(|tx| lookups::update_lookup(tx, &record))?;
                    if let Some(charged) = charged {
                        report.charged_micro = report.charged_micro.saturating_add(charged);
                    } else {
                        report.held = report.held.saturating_add(1);
                    }
                    continue;
                }
                // A retried call that returns a stored answer can report a charge of 0 even
                // though the first call was charged; the real charge is unknown, so record the cap.
                let charged = match reply.charged_micro {
                    Some(0) if retried => Some(record.cap_micro),
                    other => other,
                };
                if let Some(charged) = charged {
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
                        lookups::update_lookup(tx, &record)?;
                        Ok(outcome)
                    })?;
                    report.charged_micro = report.charged_micro.saturating_add(charged);
                    if outcome.empty {
                        report.empty = report.empty.saturating_add(1);
                    } else {
                        report.saved = report.saved.saturating_add(outcome.saved);
                        report.skipped = report.skipped.saturating_add(outcome.skipped);
                        report.unmapped = report.unmapped.saturating_add(outcome.unmapped);
                    }
                } else {
                    record.state = LookupState::Held;
                    record.call_id = Some(reply.call_id);
                    record.charged_micro = None;
                    record.result_json = None;
                    s.write(|tx| lookups::update_lookup(tx, &record))?;
                    report.held = report.held.saturating_add(1);
                }
            }
            Err(error) if error.code == "treg_missing" => {
                record.state = LookupState::Failed;
                record.charged_micro = Some(0);
                record.result_json = None;
                let _ = s.write(|tx| lookups::update_lookup(tx, &record));
                return Err(error);
            }
            Err(error) => {
                let known_failure = matches!(error.code, "lookup_held" | "treg_failed");
                record.state = LookupState::Held;
                record.charged_micro = None;
                record.result_json = None;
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
    skipped: u32,
    unmapped: u32,
}

#[derive(Debug)]
enum RowOutcome {
    Saved,
    Skipped,
    Unmapped,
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

/// A map entry can list several places, separated by `|`, because providers name fields differently.
fn required_str(row: &Value, map: &BTreeMap<String, String>, name: &str) -> Option<String> {
    map.get(name)?
        .split('|')
        .filter_map(|pointer| row.pointer(pointer).and_then(scalar_text))
        .find(|text| !text.trim().is_empty())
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

const COUNTRIES: &[(&[&str], &str)] = &[
    (&["IE", "IRL"], "Ireland"),
    (&["GB", "UK", "GBR"], "United Kingdom"),
    (&["US", "USA"], "United States"),
    (&["FR", "FRA"], "France"),
    (&["DE", "DEU"], "Germany"),
    (&["ES", "ESP"], "Spain"),
    (&["IT", "ITA"], "Italy"),
    (&["NL", "NLD"], "Netherlands"),
    (&["BE", "BEL"], "Belgium"),
    (&["LU", "LUX"], "Luxembourg"),
    (&["AT", "AUT"], "Austria"),
    (&["CH", "CHE"], "Switzerland"),
    (&["PT", "PRT"], "Portugal"),
    (&["SE", "SWE"], "Sweden"),
    (&["FI", "FIN"], "Finland"),
    (&["DK", "DNK"], "Denmark"),
    (&["NO", "NOR"], "Norway"),
    (&["IS", "ISL"], "Iceland"),
    (&["PL", "POL"], "Poland"),
    (&["CZ", "CZE"], "Czechia"),
    (&["SK", "SVK"], "Slovakia"),
    (&["HU", "HUN"], "Hungary"),
    (&["RO", "ROU"], "Romania"),
    (&["BG", "BGR"], "Bulgaria"),
    (&["GR", "GRC"], "Greece"),
    (&["HR", "HRV"], "Croatia"),
    (&["SI", "SVN"], "Slovenia"),
    (&["EE", "EST"], "Estonia"),
    (&["LV", "LVA"], "Latvia"),
    (&["LT", "LTU"], "Lithuania"),
    (&["MT", "MLT"], "Malta"),
    (&["CY", "CYP"], "Cyprus"),
    (&["IN", "IND"], "India"),
    (&["AU", "AUS"], "Australia"),
    (&["NZ", "NZL"], "New Zealand"),
    (&["CA", "CAN"], "Canada"),
    (&["MX", "MEX"], "Mexico"),
    (&["BR", "BRA"], "Brazil"),
    (&["AR", "ARG"], "Argentina"),
    (&["ZA", "ZAF"], "South Africa"),
    (&["SG", "SGP"], "Singapore"),
    (&["JP", "JPN"], "Japan"),
    (&["CN", "CHN"], "China"),
    (&["HK", "HKG"], "Hong Kong"),
    (&["KR", "KOR"], "South Korea"),
    (&["TW", "TWN"], "Taiwan"),
    (&["AE", "ARE"], "United Arab Emirates"),
    (&["IL", "ISR"], "Israel"),
    (&["TR", "TUR"], "Turkey"),
    (&["SA", "SAU"], "Saudi Arabia"),
];

fn known_country(value: &str) -> Option<&'static str> {
    let value = value.trim();
    COUNTRIES
        .iter()
        .find(|(codes, name)| {
            name.eq_ignore_ascii_case(value)
                || codes.iter().any(|code| code.eq_ignore_ascii_case(value))
        })
        .map(|(_, name)| *name)
}

/// The two-letter code, which is what lookups expect.
fn country_code(value: &str) -> Option<&'static str> {
    let name = known_country(value)?;
    COUNTRIES
        .iter()
        .find(|(_, known)| *known == name)
        .and_then(|(codes, _)| codes.first().copied())
}

fn country_name(value: &str) -> String {
    known_country(value).map_or_else(|| value.trim().to_string(), str::to_string)
}

/// The city and country in a line such as "Dublin, County Dublin, Ireland, Europe". Only a country that
/// is written out counts, so nothing is guessed.
fn place(location: &str) -> (String, String) {
    const CONTINENTS: [&str; 7] = [
        "Africa",
        "Antarctica",
        "Asia",
        "Europe",
        "North America",
        "Oceania",
        "South America",
    ];
    let mut parts: Vec<&str> = location.split(',').map(str::trim).collect();
    if parts.last().is_some_and(|last| CONTINENTS.contains(last)) {
        parts.pop();
    }
    let country = parts
        .last()
        .filter(|last| last.len() > 3)
        .and_then(|last| known_country(last));
    match country {
        Some(country) if parts.len() > 1 => (parts[0].to_string(), country.to_string()),
        Some(country) => (String::new(), country.to_string()),
        None => (String::new(), String::new()),
    }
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
        let row_outcome = match save {
            Save::Company => save_company(tx, step, info.campaign, row)?,
            Save::Signal => {
                if save_signal(tx, step, target, row, info.today)? {
                    RowOutcome::Saved
                } else {
                    RowOutcome::Unmapped
                }
            }
            Save::Person => save_person(tx, step, info.campaign, target, row, info.today)?,
            Save::Email | Save::EmailCheck => RowOutcome::Saved,
        };
        match row_outcome {
            RowOutcome::Saved => outcome.saved = outcome.saved.saturating_add(1),
            RowOutcome::Skipped => outcome.skipped = outcome.skipped.saturating_add(1),
            RowOutcome::Unmapped => outcome.unmapped = outcome.unmapped.saturating_add(1),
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
                let text = text.to_lowercase();
                let routes = contacts::routes(tx, person.id)?;
                let known = routes.iter().find(|route| {
                    route.kind == RouteKind::Email && route.value.eq_ignore_ascii_case(&text)
                });
                if known.is_some_and(|route| route.result == CheckResult::Invalid)
                    || suppression::kind(tx, &[&text])? == Some(SuppressionKind::Bounce)
                {
                    outcome.skipped = outcome.skipped.saturating_add(1);
                    continue;
                }
                if known.is_some() {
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
                refresh_person_leads(tx, person, today)?;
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
                        && route.value.eq_ignore_ascii_case(&email)
                        && route.result == CheckResult::Unchecked
                }) else {
                    outcome.unmapped = outcome.unmapped.saturating_add(1);
                    continue;
                };
                let result = check_result(&text);
                route.result = result;
                route.checked_on = Some(today);
                contacts::update_route(tx, &route)?;
                let leads = refresh_person_leads(tx, person, today)?;
                if result == CheckResult::Valid {
                    record_checked(tx, person, &leads, today)?;
                }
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

fn refresh_person_leads(tx: &Transaction, person: &Person, today: Date) -> Result<Vec<Lead>> {
    let leads = lead_store::leads_for_person(tx, person.id)?;
    for lead in &leads {
        crate::service::refresh_lead(tx, lead.id, today)?;
    }
    Ok(leads)
}

fn record_checked(tx: &Transaction, person: &Person, leads: &[Lead], today: Date) -> Result<()> {
    crate::service::record_event_at(
        tx,
        crate::service::timestamp_for_date(today),
        person.profile_id,
        Some(person.id),
        leads.first().map(|lead| lead.id),
        EventKind::Checked,
        "",
        None,
    )?;
    Ok(())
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

/// True when the country is known and is not one of the campaign's.
fn other_country(campaign: &Campaign, country: &str) -> bool {
    let country = country_name(country);
    !country.is_empty()
        && !campaign.countries.is_empty()
        && !campaign
            .countries
            .iter()
            .any(|wanted| country_name(wanted).eq_ignore_ascii_case(&country))
}

fn save_company(
    tx: &Transaction,
    step: &StepDef,
    campaign: &Campaign,
    row: &Value,
) -> Result<RowOutcome> {
    let Some(name) = required_str(row, &step.map, "name") else {
        return Ok(RowOutcome::Unmapped);
    };
    let domain = match step.map.get("domain") {
        Some(_) => {
            let Some(raw) = required_str(row, &step.map, "domain") else {
                return Ok(RowOutcome::Unmapped);
            };
            let Ok(domain) = normalize_domain(&raw) else {
                return Ok(RowOutcome::Unmapped);
            };
            if is_shared_domain(&domain) {
                return Ok(RowOutcome::Unmapped);
            }
            Some(domain)
        }
        None => None,
    };
    if Blocked::load(tx)?.company(Some(&name), domain.as_deref())? {
        return Ok(RowOutcome::Skipped);
    }
    let industry = optional_str(row, &step.map, "industry").unwrap_or_default();
    let size = optional_str(row, &step.map, "size").unwrap_or_default();
    let city = optional_str(row, &step.map, "city").unwrap_or_default();
    let country = optional_str(row, &step.map, "country")
        .map(|value| country_name(&value))
        .unwrap_or_default();
    if other_country(campaign, &country) {
        return Ok(RowOutcome::Skipped);
    }
    let known = contacts::match_company(tx, campaign.profile_id, &name, domain.as_deref())?;
    let company_id = match known {
        Some(company) => company.id,
        None => contacts::insert_company(
            tx,
            &Company {
                id: 0,
                profile_id: campaign.profile_id,
                name,
                domain,
                industry,
                size,
                city,
                country,
            },
        )?,
    };
    contacts::link_campaign_company(tx, campaign.id, company_id)?;
    Ok(RowOutcome::Saved)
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
    campaign: &Campaign,
    target: &Target,
    row: &Value,
    today: Date,
) -> Result<RowOutcome> {
    let Some(name) = required_str(row, &step.map, "name") else {
        return Ok(RowOutcome::Unmapped);
    };
    // A provider can answer with people from other companies.
    let employer = optional_str(row, &step.map, "company_domain")
        .and_then(|domain| normalize_domain(&domain).ok());
    let target_domain = target.company().and_then(|company| company.domain.as_ref());
    if employer.is_some() && target_domain.is_some() && employer.as_ref() != target_domain {
        return Ok(RowOutcome::Unmapped);
    }
    let role = optional_str(row, &step.map, "role").unwrap_or_default();
    let (place_city, place_country) =
        place(&optional_str(row, &step.map, "location").unwrap_or_default());
    let city = optional_str(row, &step.map, "city").unwrap_or(place_city);
    let country =
        optional_str(row, &step.map, "country").map_or(place_country, |value| country_name(&value));
    let source_url = optional_str(row, &step.map, "url").unwrap_or_default();
    let source_label = source_label_for(&source_url);
    let company = target.company();
    let company_id = company.map(|company| company.id);
    let existing = match company {
        Some(company) => contacts::person_in_company(tx, company.id, &name)?,
        None => None,
    };
    let known_country = match &existing {
        Some(person) if country.is_empty() => &person.country,
        _ => &country,
    };
    if other_country(campaign, known_country) {
        return Ok(RowOutcome::Skipped);
    }
    let mut is_new = false;
    let person_id = match existing {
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
                person.source_label = source_label.clone();
                changed = true;
            }
            if changed {
                contacts::update_person(tx, &person)?;
            }
            person.id
        }
        None => {
            is_new = true;
            contacts::insert_person(
                tx,
                &Person {
                    id: 0,
                    profile_id: campaign.profile_id,
                    company_id,
                    name,
                    role,
                    city,
                    country,
                    source_label: source_label.clone(),
                    source_url,
                    found_on: today,
                },
            )?
        }
    };
    if let Some(company) = company {
        contacts::link_campaign_company(tx, campaign.id, company.id)?;
    }
    let lead_id = match lead_store::lead_for(tx, campaign.id, person_id)? {
        Some(lead) => lead.id,
        None => lead_store::insert_lead(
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
        )?,
    };
    if is_new {
        crate::service::record_event_at(
            tx,
            crate::service::timestamp_for_date(today),
            campaign.profile_id,
            Some(person_id),
            Some(lead_id),
            EventKind::Found,
            &source_label,
            None,
        )?;
    }
    Ok(RowOutcome::Saved)
}

fn source_label_for(url: &str) -> String {
    match url_host(url) {
        host if host.is_empty() => "a business contact directory".to_string(),
        host if host == "linkedin.com" || host.ends_with(".linkedin.com") => {
            "your LinkedIn profile".to_string()
        }
        host => host,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier, Mutex};

    use jiff::civil::date;
    use rusqlite::params;
    use serde_json::json;

    use crate::model::{
        CampaignKind, CheckResult, Fit, NewBet, NewContact, NewProfile, NewRoute, ProfileKind,
        RouteKind,
    };
    use crate::service;
    use crate::store::{Store, lookups, suppression};
    use crate::treg::Reply;

    const TODAY: Date = date(2027, 1, 12);
    const CAP: i64 = 100_000;

    const RECIPES: &str = r#"{"recipes":[
      {"id":"emails","title":"Find emails","steps":[
        {"id":"find","endpoint":"treg.people.email.find","for_each":"person","max_calls":1,"rows":1,"max_usd":"0.10",
         "body":{"full_name":"{person.name}","domain":"{company.domain}"},
         "save":"email","map":{"email":"/output/email"}}]},
      {"id":"checks","title":"Check emails","steps":[
        {"id":"verify","endpoint":"treg.people.email.verify","for_each":"person","max_calls":1,"rows":1,"max_usd":"0.10",
         "body":{"email":"{person.email}"},
         "save":"email_check","map":{"result":"/output/status"}}]},
      {"id":"emails_other","title":"Find emails other","steps":[
        {"id":"find","endpoint":"treg.people.email.find","for_each":"person","max_calls":1,"rows":1,"max_usd":"0.10",
         "body":{"full_name":"{person.name}","domain":"{company.domain}","source":"other"},
         "save":"email","map":{"email":"/output/email"}}]}]}"#;

    #[derive(Debug, Clone)]
    struct RecordedCall {
        body: Value,
        key: String,
    }

    #[derive(Debug, Clone)]
    enum Answer {
        Reply {
            result: Value,
            charged: Option<i64>,
            status: u16,
        },
        Fail(&'static str, &'static str),
    }

    fn price(likely: i64, max: i64) -> Price {
        Price {
            likely_micro: likely,
            max_micro: max,
            free_left: None,
        }
    }

    struct Fake {
        prices: Price,
        answers: Mutex<VecDeque<Answer>>,
        calls: Mutex<Vec<RecordedCall>>,
        priced: AtomicUsize,
    }

    impl Fake {
        fn new(prices: Price, answers: Vec<Answer>) -> Fake {
            Fake {
                prices,
                answers: Mutex::new(answers.into()),
                calls: Mutex::new(Vec::new()),
                priced: AtomicUsize::new(0),
            }
        }

        fn constant() -> Fake {
            Fake::new(price(CAP, CAP), Vec::new())
        }

        fn calls(&self) -> Vec<RecordedCall> {
            self.calls.lock().unwrap().clone()
        }

        fn call_count(&self) -> usize {
            self.calls.lock().unwrap().len()
        }

        fn priced_count(&self) -> usize {
            self.priced.load(Ordering::SeqCst)
        }
    }

    impl Treg for Fake {
        fn call(
            &self,
            _method: Method,
            _endpoint: &str,
            body: &Value,
            _cap: i64,
            idem_key: &str,
        ) -> Result<Reply> {
            let number = {
                let mut calls = self.calls.lock().unwrap();
                calls.push(RecordedCall {
                    body: body.clone(),
                    key: idem_key.to_string(),
                });
                calls.len()
            };
            let answer = self
                .answers
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Answer::Reply {
                    result: json!({"output": {"email": "found@company0.example"}}),
                    charged: Some(4_000),
                    status: 200,
                });
            match answer {
                Answer::Reply {
                    result,
                    charged,
                    status,
                } => Ok(Reply {
                    result,
                    charged_micro: charged,
                    call_id: format!("call-{number}"),
                    http_status: status,
                }),
                Answer::Fail(code, message) => Err(Error::new(Kind::Failure, code, message)),
            }
        }

        fn price(&self, _endpoint: &str, _rows: u32, _ceiling: i64) -> Result<Price> {
            self.priced.fetch_add(1, Ordering::SeqCst);
            Ok(self.prices.clone())
        }

        fn check(&self) -> Result<String> {
            Ok("treg test".into())
        }
    }

    fn db() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        (dir, s)
    }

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

    fn running_bet(s: &mut Store, profile: i64, budget: i64) -> i64 {
        let id = service::create_bet(
            s,
            profile,
            NewBet {
                title: "Orders".into(),
                buyer: "Head of operations".into(),
                countries: vec!["Ireland".into()],
                ..NewBet::default()
            },
        )
        .unwrap()
        .campaign_id;
        service::approve_budget(s, id, budget, "dashboard").unwrap();
        service::set_bet_state(s, id, CampaignState::Running).unwrap();
        id
    }

    fn add_person(
        s: &mut Store,
        profile: i64,
        bet: i64,
        name: &str,
        domain: &str,
        email: Option<(&str, CheckResult)>,
    ) -> (i64, i64) {
        let routes = match email {
            Some((email, result)) => vec![NewRoute {
                kind: RouteKind::Email,
                value: email.into(),
                checked: (result != CheckResult::Unchecked).then_some((result, date(2027, 1, 11))),
                consent_source: Some("Asked us to write".into()),
                consent_on: Some(date(2027, 1, 10)),
            }],
            None => Vec::new(),
        };
        let contact = NewContact {
            name: name.into(),
            role: "Operations Director".into(),
            city: "Dublin".into(),
            country: "Ireland".into(),
            company: domain.into(),
            domain: Some(domain.into()),
            industry: String::new(),
            size: String::new(),
            routes,
            signals: Vec::new(),
            source_label: "Directory".into(),
            source_url: "https://directory.example/people".into(),
            found_on: date(2027, 1, 8),
        };
        let person = service::add_contact(s, profile, contact)
            .unwrap()
            .row
            .person_id;
        let lead = service::use_in_bet(s, person, bet, TODAY).unwrap().lead_id;
        service::set_fit(s, lead, Fit::Yes, "Fit", "", "").unwrap();
        (person, lead)
    }

    fn run(s: &mut Store, t: &dyn Treg, recipe: &str, bet: i64, rows: u32) -> Result<RunReport> {
        run_from(RECIPES, s, t, recipe, bet, rows, TODAY)
    }

    #[test]
    fn someone_with_only_dead_addresses_is_looked_up_again_for_another_one() {
        let (_dir, mut s) = db();
        let p = profile(&mut s, "A");
        let bet = running_bet(&mut s, p, 1_000_000);
        let (person, _) = add_person(&mut s, p, bet, "Owen Achterberg", "company0.example", None);
        let answer = |email: &str| Answer::Reply {
            result: json!({"output": {"email": email}}),
            charged: Some(4_000),
            status: 200,
        };
        let first = "found@company0.example";
        let answers = vec![answer(first), answer(first)];
        let treg = Fake::new(price(CAP, CAP), answers);
        run(&mut s, &treg, "emails", bet, 5).unwrap();
        run(&mut s, &treg, "emails", bet, 5).unwrap();
        assert_eq!(treg.call_count(), 1, "the address may still work");

        service::mark_bounced(&mut s, person, first, TODAY).unwrap();
        let report = run(&mut s, &treg, "emails", bet, 5).unwrap();
        assert_eq!((report.saved, report.skipped), (0, 1));
        run(&mut s, &treg, "emails", bet, 5).unwrap();
        assert_eq!(
            treg.call_count(),
            2,
            "the same question is not paid for twice"
        );
        let routes = contacts::routes(s.read(), person).unwrap();
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].result, CheckResult::Invalid);
    }

    #[test]
    fn a_held_lookup_keeps_its_first_time_and_is_not_retried_after_a_day() {
        let (_dir, mut s) = db();
        let p = profile(&mut s, "A");
        let bet = running_bet(&mut s, p, 1_000_000);
        add_person(&mut s, p, bet, "Owen Achterberg", "company0.example", None);
        let timeout = Fake::new(
            price(CAP, CAP),
            vec![Answer::Fail("lookup_held", "treg did not answer in time.")],
        );
        let report = run(&mut s, &timeout, "emails", bet, 5).unwrap();
        assert_eq!(report.held, 1);
        assert_eq!(timeout.call_count(), 1);
        let lookup = lookups::lookups(s.read(), bet).unwrap().remove(0);
        assert_eq!(lookup.state, LookupState::Held);

        // The first call was 23 hours ago: a retry is allowed with the same key.
        let at_23 = Timestamp::from_second(Timestamp::now().as_second() - 23 * 60 * 60).unwrap();
        s.write(|tx| {
            tx.execute(
                "UPDATE lookups SET at = ?1 WHERE id = ?2",
                params![at_23, lookup.id],
            )?;
            Ok(())
        })
        .unwrap();
        let still_held = Fake::new(
            price(CAP, CAP),
            vec![Answer::Reply {
                result: json!({}),
                charged: None,
                status: 200,
            }],
        );
        let report = run(&mut s, &still_held, "emails", bet, 5).unwrap();
        assert_eq!(report.held, 1);
        assert_eq!(still_held.call_count(), 1);
        assert_eq!(still_held.calls()[0].key, lookup.idem_key);
        let retried = lookups::lookups(s.read(), bet).unwrap().remove(0);
        assert_eq!(retried.state, LookupState::Held);
        assert_eq!(retried.at, at_23, "a retry must keep the first call time");

        // 25 hours after the first call the same key must not be sent again.
        let at_25 = Timestamp::from_second(Timestamp::now().as_second() - 25 * 60 * 60).unwrap();
        s.write(|tx| {
            tx.execute(
                "UPDATE lookups SET at = ?1 WHERE id = ?2",
                params![at_25, retried.id],
            )?;
            Ok(())
        })
        .unwrap();
        let success = Fake::constant();
        let _ = run(&mut s, &success, "emails", bet, 5).unwrap();
        assert_eq!(success.call_count(), 0);
    }

    #[test]
    fn the_budget_check_and_pending_save_are_one_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let bet = {
            let mut s = Store::open(&path).unwrap();
            let p = profile(&mut s, "A");
            let bet = running_bet(&mut s, p, CAP);
            add_person(&mut s, p, bet, "Owen Achterberg", "company0.example", None);
            add_person(&mut s, p, bet, "Ines Fabre", "company1.example", None);
            bet
        };
        let fake = Arc::new(Fake::constant());
        let barrier = Arc::new(Barrier::new(2));
        let results: Vec<_> = [
            ("emails", "Owen Achterberg"),
            ("emails_other", "Ines Fabre"),
        ]
        .into_iter()
        .map(|(recipe, _)| {
            let path = path.clone();
            let fake = Arc::clone(&fake);
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                let mut s = Store::open(&path).unwrap();
                barrier.wait();
                run_from(RECIPES, &mut s, &*fake, recipe, bet, 1, TODAY)
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert_eq!(
            results
                .iter()
                .filter(|result| matches!(result, Err(error) if error.code == "budget_exceeded"))
                .count(),
            1
        );
        assert_eq!(fake.call_count(), 1);
        let s = Store::open(&path).unwrap();
        assert_eq!(lookups::lookups(s.read(), bet).unwrap().len(), 1);
    }

    #[test]
    fn estimate_multiplies_by_the_number_of_companies_or_people() {
        let fake = Fake::new(price(7_000, 9_000), Vec::new());
        let bet = Campaign {
            id: 1,
            profile_id: 1,
            kind: CampaignKind::Bet,
            title: "Orders".into(),
            state: CampaignState::Running,
            segment: String::new(),
            problem: String::new(),
            buyer: String::new(),
            offer: String::new(),
            proof: String::new(),
            countries: Vec::new(),
            evidence: String::new(),
            created_at: Timestamp::now(),
        };

        let people = estimate(&fake, "find_people", &bet, 4).unwrap();
        assert_eq!(
            (people.likely_micro, people.max_micro, people.calls),
            (28_000, 36_000, 4)
        );
        let emails = estimate(&fake, "find_emails", &bet, 3).unwrap();
        assert_eq!(
            (emails.likely_micro, emails.max_micro, emails.calls),
            (42_000, 54_000, 6)
        );
        let companies = estimate(&fake, "find_companies", &bet, 3).unwrap();
        assert_eq!(
            (companies.likely_micro, companies.max_micro, companies.calls),
            (7_000, 9_000, 1)
        );
        assert_eq!(fake.priced_count(), 4);

        let error = estimate(&fake, "find_people", &bet, 0).unwrap_err();
        assert_eq!(error.kind, Kind::Usage);
        assert_eq!(fake.priced_count(), 4);
    }

    #[test]
    fn a_run_handles_at_most_rows_targets_that_need_a_call() {
        let (_dir, mut s) = db();
        let p = profile(&mut s, "A");
        let bet = running_bet(&mut s, p, 1_000_000);
        add_person(&mut s, p, bet, "Blocked Person", "blocked.example", None);
        s.write(|tx| suppression::add(tx, "blocked.example", "optout"))
            .unwrap();
        add_person(&mut s, p, bet, "Owen Achterberg", "company0.example", None);
        add_person(&mut s, p, bet, "Ines Fabre", "company1.example", None);

        let fake = Fake::constant();
        let first = run(&mut s, &fake, "emails", bet, 1).unwrap();
        assert_eq!((first.saved, first.skipped), (1, 1));
        assert_eq!(fake.call_count(), 1);
        assert_eq!(fake.calls()[0].body["full_name"], "Owen Achterberg");

        let second = run(&mut s, &fake, "emails", bet, 1).unwrap();
        assert_eq!((second.saved, second.skipped), (1, 1));
        assert_eq!(fake.call_count(), 2);
        assert_eq!(fake.calls()[1].body["full_name"], "Ines Fabre");

        let third = run(&mut s, &fake, "emails", bet, 1).unwrap();
        assert_eq!(third.saved, 0);
        assert_eq!(fake.call_count(), 2);
    }

    #[test]
    fn an_http_error_reply_is_failed_and_saves_nothing() {
        let (_dir, mut s) = db();
        let p = profile(&mut s, "A");
        let bet = running_bet(&mut s, p, 1_000_000);
        add_person(&mut s, p, bet, "Owen Achterberg", "company0.example", None);
        let fake = Fake::new(
            price(CAP, CAP),
            vec![Answer::Reply {
                result: json!({"output": {"email": "found@company0.example"}}),
                charged: Some(4_000),
                status: 500,
            }],
        );
        let report = run(&mut s, &fake, "emails", bet, 5).unwrap();
        assert_eq!(
            (
                report.saved,
                report.empty,
                report.held,
                report.charged_micro
            ),
            (0, 0, 0, 4_000)
        );
        let lookup = lookups::lookups(s.read(), bet).unwrap().remove(0);
        assert_eq!(
            (
                lookup.state,
                lookup.charged_micro,
                lookup.call_id.as_deref()
            ),
            (LookupState::Failed, Some(4_000), Some("call-1"))
        );
        assert!(
            contacts::routes(s.read(), lookup.person_id.unwrap())
                .unwrap()
                .is_empty()
        );
        run(&mut s, &fake, "emails", bet, 5).unwrap();
        assert_eq!(fake.call_count(), 1, "a charged failure must not retry");

        // An unknown charge stays held, so its cap still counts against the budget.
        let (_dir2, mut s) = db();
        let p = profile(&mut s, "A");
        let bet = running_bet(&mut s, p, 1_000_000);
        add_person(&mut s, p, bet, "Owen Achterberg", "company0.example", None);
        let unknown = Fake::new(
            price(CAP, CAP),
            vec![Answer::Reply {
                result: json!({}),
                charged: None,
                status: 500,
            }],
        );
        let report = run(&mut s, &unknown, "emails", bet, 5).unwrap();
        assert_eq!((report.held, report.charged_micro), (1, 0));
        let lookup = lookups::lookups(s.read(), bet).unwrap().remove(0);
        assert_eq!(
            (lookup.state, lookup.charged_micro),
            (LookupState::Held, None)
        );
        assert_eq!(lookups::reserved_micro(s.read(), bet).unwrap(), CAP);

        // A failure that cost nothing may be retried with the same key.
        let (_dir3, mut s) = db();
        let p = profile(&mut s, "A");
        let bet = running_bet(&mut s, p, 1_000_000);
        add_person(&mut s, p, bet, "Owen Achterberg", "company0.example", None);
        let free_failure = Fake::new(
            price(CAP, CAP),
            vec![
                Answer::Reply {
                    result: json!({}),
                    charged: Some(0),
                    status: 503,
                },
                Answer::Reply {
                    result: json!({"output": {"email": "found@company0.example"}}),
                    charged: Some(4_000),
                    status: 200,
                },
            ],
        );
        let report = run(&mut s, &free_failure, "emails", bet, 5).unwrap();
        assert_eq!((report.saved, report.held), (0, 0));
        let lookup = lookups::lookups(s.read(), bet).unwrap().remove(0);
        assert_eq!(
            (lookup.state, lookup.charged_micro),
            (LookupState::Failed, Some(0))
        );
        let report = run(&mut s, &free_failure, "emails", bet, 5).unwrap();
        assert_eq!(report.saved, 1);
        let calls = free_failure.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].key, calls[1].key);
        let lookup = lookups::lookups(s.read(), bet).unwrap().remove(0);
        assert_eq!(
            (lookup.state, lookup.charged_micro),
            (LookupState::Done, Some(4_000))
        );
    }

    #[test]
    fn a_saved_person_source_label_comes_from_the_url() {
        const PEOPLE: &str = r#"{"recipes":[
          {"id":"people","title":"Find people","steps":[
            {"id":"search","endpoint":"treg.people.search","for_each":"bet","max_calls":1,"rows":5,"max_usd":"0.10",
             "body":{"q":"{bet.buyer}","limit":5},"save":"person","list":"/output/people",
             "map":{"name":"/full_name","url":"/linkedin_url"}}]}]}"#;
        let (_dir, mut s) = db();
        let p = profile(&mut s, "A");
        let bet = running_bet(&mut s, p, 1_000_000);
        let fake = Fake::new(
            price(CAP, CAP),
            vec![Answer::Reply {
                result: json!({"output": {"people": [
                    {"full_name": "Lena Moss", "linkedin_url": "https://www.linkedin.com/in/lena"},
                    {"full_name": "Tom Okafor", "linkedin_url": "https://profiles.example/tom"},
                    {"full_name": "Ada Silva"}
                ]}}),
                charged: Some(4_000),
                status: 200,
            }],
        );
        let report = run_from(PEOPLE, &mut s, &fake, "people", bet, 5, TODAY).unwrap();
        assert_eq!(report.saved, 3);
        let labels: BTreeMap<String, String> = contacts::people(s.read(), p)
            .unwrap()
            .into_iter()
            .map(|person| (person.name, person.source_label))
            .collect();
        assert_eq!(labels["Lena Moss"], "your LinkedIn profile");
        assert_eq!(labels["Tom Okafor"], "profiles.example");
        assert_eq!(labels["Ada Silva"], "a business contact directory");
    }

    #[test]
    fn a_run_needs_a_started_bet_and_keeps_what_was_saved_when_the_budget_runs_out() {
        let (_dir, mut s) = db();
        let p = profile(&mut s, "A");
        let bet = service::create_bet(
            &mut s,
            p,
            NewBet {
                title: "Orders".into(),
                ..NewBet::default()
            },
        )
        .unwrap()
        .campaign_id;
        service::approve_budget(&mut s, bet, 1_000_000, "dashboard").unwrap();
        let fake = Fake::constant();
        let error = run(&mut s, &fake, "emails", bet, 5).unwrap_err();
        assert_eq!(error.code, "usage");
        assert_eq!(error.message, "Start the campaign first.");
        assert_eq!(fake.call_count(), 0);

        let (_dir, mut s) = db();
        let p = profile(&mut s, "A");
        let bet = running_bet(&mut s, p, 103_000);
        add_person(&mut s, p, bet, "Owen Achterberg", "company0.example", None);
        add_person(&mut s, p, bet, "Ines Fabre", "company1.example", None);
        let fake = Fake::constant();
        let error = run(&mut s, &fake, "emails", bet, 5).unwrap_err();
        assert_eq!(fake.call_count(), 1);
        assert_eq!(error.code, "budget_exceeded");
        assert!(
            error.message.contains("charged $0.004 and saved 1"),
            "{}",
            error.message
        );
        assert_eq!(lookups::lookups(s.read(), bet).unwrap().len(), 1);
    }

    struct StopAfterFirstCall<'a> {
        inner: &'a Fake,
        path: std::path::PathBuf,
        bet: i64,
        stopped: AtomicUsize,
    }

    impl Treg for StopAfterFirstCall<'_> {
        fn call(
            &self,
            method: Method,
            endpoint: &str,
            body: &Value,
            cap: i64,
            key: &str,
        ) -> Result<Reply> {
            if self.stopped.fetch_add(1, Ordering::SeqCst) == 0 {
                let mut other = Store::open(&self.path).unwrap();
                service::set_bet_state(&mut other, self.bet, CampaignState::Stopped).unwrap();
            }
            self.inner.call(method, endpoint, body, cap, key)
        }

        fn price(&self, endpoint: &str, rows: u32, ceiling: i64) -> Result<Price> {
            self.inner.price(endpoint, rows, ceiling)
        }

        fn check(&self) -> Result<String> {
            self.inner.check()
        }
    }

    #[test]
    fn a_run_checks_the_bet_state_before_every_call() {
        let (dir, mut s) = db();
        let path = dir.path().join("pipeline.db");
        let p = profile(&mut s, "A");
        let bet = running_bet(&mut s, p, 1_000_000);
        add_person(&mut s, p, bet, "Owen Achterberg", "company0.example", None);
        add_person(&mut s, p, bet, "Ines Fabre", "company1.example", None);
        let inner = Fake::constant();
        let stopper = StopAfterFirstCall {
            inner: &inner,
            path,
            bet,
            stopped: AtomicUsize::new(0),
        };
        let error = run(&mut s, &stopper, "emails", bet, 5).unwrap_err();
        assert_eq!(error.code, "usage");
        assert!(error.message.contains("stopped"), "{}", error.message);
        assert!(error.message.contains('1'), "{}", error.message);
        assert_eq!(inner.call_count(), 1);
        let saved = lookups::lookups(s.read(), bet).unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].state, LookupState::Done);
        assert_eq!(
            contacts::routes(s.read(), saved[0].person_id.unwrap())
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn a_409_or_410_reply_stays_held_with_the_cap_reserved() {
        for status in [409u16, 410] {
            let (_dir, mut s) = db();
            let p = profile(&mut s, "A");
            let bet = running_bet(&mut s, p, 1_000_000);
            add_person(&mut s, p, bet, "Owen Achterberg", "company0.example", None);
            let fake = Fake::new(
                price(CAP, CAP),
                vec![Answer::Reply {
                    result: json!({}),
                    charged: Some(0),
                    status,
                }],
            );
            let report = run(&mut s, &fake, "emails", bet, 5).unwrap();
            assert_eq!(
                (report.saved, report.held, report.charged_micro),
                (0, 1, 0),
                "{status}"
            );
            let lookup = lookups::lookups(s.read(), bet).unwrap().remove(0);
            assert_eq!(lookup.state, LookupState::Held, "{status}");
            assert_eq!(lookup.charged_micro, None, "{status}");
            assert_eq!(
                lookups::reserved_micro(s.read(), bet).unwrap(),
                CAP,
                "{status}"
            );
        }
    }

    #[test]
    fn a_retried_lookup_with_a_zero_charge_records_the_cap() {
        for prior in [LookupState::Held, LookupState::Pending] {
            let (_dir, mut s) = db();
            let p = profile(&mut s, "A");
            let bet = running_bet(&mut s, p, 1_000_000);
            add_person(&mut s, p, bet, "Owen Achterberg", "company0.example", None);
            let first = Fake::new(
                price(CAP, CAP),
                vec![Answer::Reply {
                    result: json!({}),
                    charged: None,
                    status: 200,
                }],
            );
            let report = run(&mut s, &first, "emails", bet, 5).unwrap();
            assert_eq!(report.held, 1, "{prior:?}");
            let lookup = lookups::lookups(s.read(), bet).unwrap().remove(0);
            assert_eq!(lookup.state, LookupState::Held);
            s.write(|tx| {
                tx.execute(
                    "UPDATE lookups SET state = ?1 WHERE id = ?2",
                    params![prior.as_str(), lookup.id],
                )?;
                Ok(())
            })
            .unwrap();
            let second = Fake::new(
                price(CAP, CAP),
                vec![Answer::Reply {
                    result: json!({"output": {"email": "found@company0.example"}}),
                    charged: Some(0),
                    status: 200,
                }],
            );
            let report = run(&mut s, &second, "emails", bet, 5).unwrap();
            assert_eq!(report.saved, 1, "{prior:?}");
            assert_eq!(report.charged_micro, CAP, "{prior:?}");
            let after = lookups::lookups(s.read(), bet).unwrap().remove(0);
            assert_eq!(after.state, LookupState::Done, "{prior:?}");
            assert_eq!(after.charged_micro, Some(CAP), "{prior:?}");
        }
    }

    #[test]
    fn companies_are_read_from_each_provider_format_and_only_in_the_bets_countries() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        let profile = crate::service::create_profile(
            &mut s,
            crate::model::NewProfile {
                name: "A".into(),
                kind: crate::model::ProfileKind::Agency,
                sender_name: String::new(),
                signature: String::new(),
                postal_address: String::new(),
                weekly_target: None,
                calendar_url: None,
            },
        )
        .unwrap();
        let bet = crate::service::create_bet(
            &mut s,
            profile.id,
            crate::model::NewBet {
                title: "Tours".into(),
                segment: "tour operator".into(),
                problem: String::new(),
                buyer: String::new(),
                offer: String::new(),
                proof: String::new(),
                countries: vec!["Ireland".into()],
                evidence: String::new(),
            },
        )
        .unwrap();
        let campaign = crate::store::profiles::campaign(s.read(), bet.campaign_id)
            .unwrap()
            .unwrap();
        let file = parse_recipes(include_str!("../data/recipes.json")).unwrap();
        let step = &find_recipe(&file, "find_companies").unwrap().steps[0];
        let rows = serde_json::json!([
            {"summary": {"name": "Kestrel Tours", "industry": "travel", "staff": {"total": 12}},
             "link": {"domain": "kestrel.example"},
             "location": {"headquarter": {"city": "Cork", "country": "Ireland"}}},
            {"company_data": {"company_name": "Alder Tours", "company_domain": "alder.example",
             "company_primary_address": {"city": "Dublin", "country": "IE"}}},
            {"company_name": "Larkspur Trips", "company_domain": "larkspur.example"},
            {"name": "Bluefen Travel", "domain": "bluefen.example", "country": "FR"}
        ]);
        let outcomes: Vec<String> = s
            .write(|tx| {
                rows.as_array()
                    .unwrap()
                    .iter()
                    .map(|row| Ok(format!("{:?}", save_company(tx, step, &campaign, row)?)))
                    .collect()
            })
            .unwrap();
        assert_eq!(outcomes, ["Saved", "Saved", "Saved", "Skipped"]);
        let saved = contacts::companies(s.read(), profile.id).unwrap();
        let mut saved: Vec<_> = saved
            .iter()
            .map(|c| {
                (
                    c.domain.as_deref().unwrap(),
                    c.city.as_str(),
                    c.country.as_str(),
                )
            })
            .collect();
        saved.sort();
        assert_eq!(
            saved,
            [
                ("alder.example", "Dublin", "Ireland"),
                ("kestrel.example", "Cork", "Ireland"),
                ("larkspur.example", "", "")
            ]
        );
    }

    #[test]
    fn a_place_gives_a_country_only_when_it_is_written_out() {
        for (line, city, country) in [
            (
                "Dublin, County Dublin, Ireland, Europe",
                "Dublin",
                "Ireland",
            ),
            ("Ireland, Europe", "", "Ireland"),
            (
                "London, England, United Kingdom",
                "London",
                "United Kingdom",
            ),
            ("Greater Adelaide Area", "", ""),
            ("Gary, IN", "", ""),
            ("", "", ""),
        ] {
            assert_eq!(
                place(line),
                (city.to_string(), country.to_string()),
                "{line}"
            );
        }
    }
}
