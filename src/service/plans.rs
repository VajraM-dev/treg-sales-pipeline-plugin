//! One plan for a profile's campaigns, with one budget that a person approves.
//!
//! The `budgets` table still limits every lookup. A plan only writes rows there.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, Transaction};

use crate::Result;
use crate::error::{Error, Kind};
use crate::model::*;
use crate::rules::{self, CountryRules, parse_usd, usd};
use crate::store::{
    Store, contacts as contact_store, leads as lead_store, lookups, plans, profiles,
};

use super::{campaign_or_err, not_found, now, profile_or_err, record_event, usage};

const STEPS: [(&str, &str); 5] = [
    (
        "Find companies",
        "Search for companies in your countries that match each campaign.",
    ),
    (
        "Check the companies",
        "Read each company's website and drop those that do not fit, before paying for people.",
    ),
    (
        "Find the right people",
        "Look up people in the right role, and check that they still work there.",
    ),
    ("Find and check emails", "Only for people who fit."),
    (
        "Write the first emails",
        "One writes, another reviews. You read, edit and send.",
    ),
];

fn plan_or_err(conn: &Connection, id: i64) -> Result<Plan> {
    plans::plan(conn, id)?.ok_or_else(|| not_found("plan"))
}

fn approved_plan(conn: &Connection, id: i64) -> Result<Plan> {
    let plan = plan_or_err(conn, id)?;
    match plan.state {
        PlanState::Approved => Ok(plan),
        PlanState::Draft => Err(Error::new(
            Kind::NeedsPerson,
            "needs_person",
            "A person must approve the plan first.",
        )),
        PlanState::Finished | PlanState::Stopped => Err(ended()),
    }
}

fn ended() -> Error {
    usage("This plan has ended. Create a new one.")
}

/// Whether this budget came from a plan that has ended.
pub(crate) fn gave_and_ended(conn: &Connection, budget: &Budget) -> Result<bool> {
    let Some(id) = budget
        .approved_via
        .strip_prefix("plan ")
        .and_then(|id| id.parse().ok())
    else {
        return Ok(false);
    };
    Ok(plans::plan(conn, id)?.is_some_and(|plan| plan.state != PlanState::Approved))
}

fn total_spent(conn: &Connection, campaign_id: i64) -> Result<i64> {
    Ok(lookups::charged_micro(conn, campaign_id)?
        .saturating_add(lookups::reserved_micro(conn, campaign_id)?))
}

/// What a campaign charged and reserved since the plan was approved. An ended plan keeps the numbers
/// it ended with.
fn spent(conn: &Connection, plan: &Plan, share: &PlanShare) -> Result<(i64, i64)> {
    let Some(approved_at) = plan.approved_at else {
        return Ok((0, 0));
    };
    let mut spent = (total_spent(conn, share.campaign_id)? - share.spent_before_micro).max(0);
    if plan.state != PlanState::Approved {
        spent = spent.min(share.allocated_micro);
    }
    let reserved = lookups::reserved_since(conn, share.campaign_id, approved_at)?.min(spent);
    Ok((spent - reserved, reserved))
}

/// What the campaigns take from the limit: their allocation, or more when one was charged more.
fn taken<'a>(
    conn: &Connection,
    plan: &Plan,
    shares: impl IntoIterator<Item = &'a PlanShare>,
) -> Result<i64> {
    let mut sum = 0i64;
    for share in shares {
        let (charged, reserved) = spent(conn, plan, share)?;
        sum = sum.saturating_add(share.allocated_micro.max(charged + reserved));
    }
    Ok(sum)
}

fn save_budget(tx: &Transaction, plan: &Plan, campaign_id: i64, limit_micro: i64) -> Result<()> {
    lookups::insert_budget(
        tx,
        &Budget {
            id: 0,
            campaign_id,
            limit_micro: limit_micro.max(1),
            approved_via: format!("plan {}", plan.id),
            approved_at: now(),
        },
    )?;
    Ok(())
}

fn save_allocation(tx: &Transaction, plan: &Plan, share: &PlanShare) -> Result<()> {
    plans::save_share(tx, share)?;
    let limit = share
        .spent_before_micro
        .saturating_add(share.allocated_micro);
    save_budget(tx, plan, share.campaign_id, limit)
}

fn set_state(tx: &Transaction, campaign_id: i64, state: CampaignState) -> Result<()> {
    let mut campaign = campaign_or_err(tx, campaign_id)?;
    campaign.state = state;
    profiles::update_campaign(tx, &campaign)
}

fn record(tx: &Transaction, plan: &Plan, kind: EventKind, text: &str) -> Result<()> {
    record_event(tx, plan.profile_id, None, None, kind, text, None)
}

fn view(conn: &Connection, plan: Plan) -> Result<PlanView> {
    let rules = CountryRules::shipped();
    let people: HashMap<i64, Person> = contact_store::people(conn, plan.profile_id)?
        .into_iter()
        .map(|person| (person.id, person))
        .collect();
    let routes = contact_store::routes_by_person(conn, plan.profile_id)?;
    let shares = plans::shares(conn, plan.id)?;
    let mut campaigns = Vec::new();
    for share in &shares {
        let campaign = campaign_or_err(conn, share.campaign_id)?;
        let (charged, reserved) = spent(conn, &plan, share)?;
        let companies = contact_store::campaign_companies(conn, campaign.id)?.len();
        let fits = contact_store::company_fits(conn, campaign.id)?;
        let leads = lead_store::leads_in_campaign(conn, campaign.id)?;
        let ready = leads
            .iter()
            .filter(|lead| lead.fit != Fit::No)
            .filter_map(|lead| people.get(&lead.person_id))
            .filter(|person| {
                routes
                    .get(&person.id)
                    .is_some_and(|routes| rules::usable_email(person, routes, rules).is_some())
            })
            .count();
        campaigns.push(PlanCampaign {
            campaign_id: campaign.id,
            title: campaign.title,
            segment: campaign.segment,
            buyer: campaign.buyer,
            countries: campaign.countries,
            evidence: campaign.evidence,
            allocated_micro: share.allocated_micro,
            charged_micro: charged,
            reserved_micro: reserved,
            left_micro: share.allocated_micro - charged - reserved,
            companies: companies as u32,
            companies_fit: fits.values().filter(|fit| **fit).count() as u32,
            people: leads.len() as u32,
            ready: ready as u32,
        });
    }
    let charged: i64 = campaigns.iter().map(|item| item.charged_micro).sum();
    let reserved: i64 = campaigns.iter().map(|item| item.reserved_micro).sum();
    let allocated: i64 = campaigns.iter().map(|item| item.allocated_micro).sum();
    let limit = plan.limit_micro.unwrap_or(0);
    Ok(PlanView {
        plan_id: plan.id,
        state: plan.state,
        suggested_micro: plan.suggested_micro,
        person_micro: crate::recipes::person_cost()?,
        limit_micro: plan.limit_micro,
        charged_micro: charged,
        reserved_micro: reserved,
        left_micro: limit - charged - reserved,
        unallocated_micro: limit - allocated,
        campaigns,
        steps: plan.steps,
        log: plans::log(conn, plan.id)?,
        summary: plan.summary,
        created_at: plan.created_at,
        approved_at: plan.approved_at,
        ended_at: plan.ended_at,
    })
}

/// The newest plan in any state.
pub fn plan(s: &mut Store, profile: i64) -> Result<Option<PlanView>> {
    let conn = s.read();
    profile_or_err(conn, profile)?;
    plans::newest(conn, profile)?
        .map(|plan| view(conn, plan))
        .transpose()
}

/// A draft for a person to approve. It replaces an older draft and spends nothing.
pub fn create_plan(s: &mut Store, profile: i64, new: NewPlan) -> Result<PlanView> {
    let suggested_micro = parse_usd(new.suggested_usd.trim())?;
    let different: HashSet<i64> = new.campaigns.iter().copied().collect();
    if !(1..=5).contains(&new.campaigns.len()) || different.len() != new.campaigns.len() {
        return Err(usage("Choose 1 to 5 different campaigns."));
    }
    s.write(|tx| {
        profile_or_err(tx, profile)?;
        for id in &new.campaigns {
            if campaign_or_err(tx, *id)?.profile_id != profile {
                return Err(usage("The campaign belongs to another profile."));
            }
        }
        match plans::newest(tx, profile)? {
            Some(old) if old.state == PlanState::Approved => {
                return Err(usage(
                    "A plan is already approved. Finish or stop it before creating a new one.",
                ));
            }
            // Kept, so its number is not used again while someone still looks at it.
            Some(mut old) if old.state == PlanState::Draft => {
                old.state = PlanState::Stopped;
                old.ended_at = Some(now());
                plans::update_plan(tx, &old)?;
                plans::insert_log(tx, old.id, None, "Replaced by a new plan.")?;
            }
            _ => {}
        }
        let mut plan = Plan {
            id: 0,
            profile_id: profile,
            state: PlanState::Draft,
            suggested_micro,
            limit_micro: None,
            steps: (1..)
                .zip(STEPS)
                .map(|(number, (title, detail))| PlanStep {
                    number,
                    title: title.into(),
                    detail: detail.into(),
                    state: StepState::Todo,
                    note: String::new(),
                })
                .collect(),
            summary: String::new(),
            created_at: now(),
            approved_via: None,
            approved_at: None,
            ended_at: None,
        };
        plan.id = plans::insert_plan(tx, &plan)?;
        for campaign_id in new.campaigns {
            plans::save_share(
                tx,
                &PlanShare {
                    plan_id: plan.id,
                    campaign_id,
                    spent_before_micro: 0,
                    allocated_micro: 0,
                },
            )?;
        }
        record(tx, &plan, EventKind::Note, "Created a plan.")?;
        view(tx, plan)
    })
}

/// Starts the campaigns of a draft with half the budget, or sets a new limit for an approved plan.
/// `via` records how the person approved it. Only a person may cause this call.
pub fn approve_plan(s: &mut Store, plan_id: i64, micro: i64, via: &str) -> Result<PlanView> {
    if micro <= 0 {
        return Err(usage("Approve a positive amount."));
    }
    s.write(|tx| {
        let mut plan = plan_or_err(tx, plan_id)?;
        let mut shares = plans::shares(tx, plan.id)?;
        match plan.state {
            PlanState::Draft => {
                let mut each = micro / 2 / shares.len().max(1) as i64;
                if each > 10_000 {
                    each -= each % 10_000; // whole cents are easier to read
                }
                for share in &mut shares {
                    share.spent_before_micro = total_spent(tx, share.campaign_id)?;
                    share.allocated_micro = each;
                    save_allocation(tx, &plan, share)?;
                    set_state(tx, share.campaign_id, CampaignState::Running)?;
                }
                plan.state = PlanState::Approved;
                plan.approved_at = Some(now());
                plans::insert_log(tx, plan.id, None, &format!("Approved {}.", usd(micro)))?;
            }
            PlanState::Approved => {
                let taken = taken(tx, &plan, &shares)?;
                if micro < taken {
                    return Err(usage(&format!(
                        "The budget cannot be below {}, which is already set aside for the campaigns.",
                        usd(taken)
                    )));
                }
                let text = format!("Changed the budget to {}.", usd(micro));
                plans::insert_log(tx, plan.id, None, &text)?;
            }
            PlanState::Finished | PlanState::Stopped => return Err(ended()),
        }
        plan.limit_micro = Some(micro);
        plan.approved_via = Some(via.to_string());
        plans::update_plan(tx, &plan)?;
        record(tx, &plan, EventKind::Budget, "Plan approved.")?;
        view(tx, plan)
    })
}

/// Sets the total for one campaign of the approved plan.
pub fn allocate(s: &mut Store, campaign_id: i64, micro: i64, reason: &str) -> Result<PlanView> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(usage("Give a reason for the change."));
    }
    if micro < 0 {
        return Err(usage("The amount cannot be negative."));
    }
    s.write(|tx| {
        campaign_or_err(tx, campaign_id)?;
        let open = plans::open_plan_of(tx, campaign_id)?
            .ok_or_else(|| usage("This campaign is not part of an open plan."))?;
        let plan = approved_plan(tx, open.id)?;
        let (own, others): (Vec<_>, Vec<_>) = plans::shares(tx, plan.id)?
            .into_iter()
            .partition(|share| share.campaign_id == campaign_id);
        let mut share = own
            .into_iter()
            .next()
            .ok_or_else(|| not_found("campaign"))?;
        let (charged, reserved) = spent(tx, &plan, &share)?;
        if micro < charged + reserved {
            return Err(usage(&format!(
                "This campaign has already used {}, so it cannot get less.",
                usd(charged + reserved)
            )));
        }
        let free = plan.limit_micro.unwrap_or(0) - taken(tx, &plan, &others)?;
        if micro > free {
            return Err(Error::new(
                Kind::NeedsPerson,
                "budget_exceeded",
                format!(
                    "The plan's budget has room for {} here. A person can raise the budget.",
                    usd(free.max(0))
                ),
            ));
        }
        let text = format!(
            "Set aside {} instead of {}: {reason}",
            usd(micro),
            usd(share.allocated_micro)
        );
        share.allocated_micro = micro;
        save_allocation(tx, &plan, &share)?;
        plans::insert_log(tx, plan.id, Some(campaign_id), &text)?;
        view(tx, plan)
    })
}

/// `step` counts from 1. An empty note keeps the saved one.
pub fn plan_step(
    s: &mut Store,
    plan_id: i64,
    step: u32,
    state: StepState,
    note: &str,
) -> Result<PlanView> {
    s.write(|tx| {
        let mut plan = approved_plan(tx, plan_id)?;
        let count = plan.steps.len();
        let item = plan
            .steps
            .iter_mut()
            .find(|item| item.number == step)
            .ok_or_else(|| usage(&format!("Choose a step from 1 to {count}.")))?;
        item.state = state;
        if !note.trim().is_empty() {
            item.note = note.trim().to_string();
        }
        plans::update_plan(tx, &plan)?;
        view(tx, plan)
    })
}

pub fn plan_note(
    s: &mut Store,
    plan_id: i64,
    campaign: Option<i64>,
    text: &str,
) -> Result<PlanView> {
    if text.trim().is_empty() {
        return Err(usage("Write the note first."));
    }
    s.write(|tx| {
        let plan = approved_plan(tx, plan_id)?;
        if let Some(id) = campaign
            && !plans::shares(tx, plan.id)?
                .iter()
                .any(|share| share.campaign_id == id)
        {
            return Err(usage("This campaign is not part of the plan."));
        }
        plans::insert_log(tx, plan.id, campaign, text.trim())?;
        view(tx, plan)
    })
}

/// Ends an approved plan. Each allocation becomes what was used.
fn end(tx: &Transaction, plan: &mut Plan, state: PlanState) -> Result<()> {
    for mut share in plans::shares(tx, plan.id)? {
        let (charged, reserved) = spent(tx, plan, &share)?;
        share.allocated_micro = charged + reserved;
        plans::save_share(tx, &share)?;
        // Without what is reserved. A lookup that ends up cheaper than its ceiling would otherwise
        // leave money that could still be spent.
        let limit = lookups::charged_micro(tx, share.campaign_id)?;
        save_budget(tx, plan, share.campaign_id, limit)?;
        if state == PlanState::Stopped {
            set_state(tx, share.campaign_id, CampaignState::Stopped)?;
        }
    }
    plan.state = state;
    plan.ended_at = Some(now());
    Ok(())
}

/// Nothing more is spent, and the campaigns keep running.
pub fn finish_plan(s: &mut Store, plan_id: i64, summary: &str) -> Result<PlanView> {
    if summary.trim().is_empty() {
        return Err(usage("Write a summary of the results first."));
    }
    s.write(|tx| {
        let mut plan = approved_plan(tx, plan_id)?;
        end(tx, &mut plan, PlanState::Finished)?;
        plan.summary = summary.trim().to_string();
        plans::update_plan(tx, &plan)?;
        plans::insert_log(tx, plan.id, None, "Finished.")?;
        record(tx, &plan, EventKind::Budget, "Plan finished.")?;
        view(tx, plan)
    })
}

/// Stops an approved plan and its campaigns. A draft is only put away, because it started nothing.
pub fn stop_plan(s: &mut Store, plan_id: i64) -> Result<PlanView> {
    s.write(|tx| {
        let mut plan = plan_or_err(tx, plan_id)?;
        match plan.state {
            PlanState::Approved => end(tx, &mut plan, PlanState::Stopped)?,
            PlanState::Draft => {
                plan.state = PlanState::Stopped;
                plan.ended_at = Some(now());
            }
            PlanState::Finished | PlanState::Stopped => return Err(ended()),
        }
        plans::update_plan(tx, &plan)?;
        plans::insert_log(tx, plan.id, None, "Stopped.")?;
        record(tx, &plan, EventKind::Budget, "Plan stopped.")?;
        view(tx, plan)
    })
}

pub fn campaign_companies(s: &mut Store, campaign_id: i64) -> Result<Vec<CampaignCompany>> {
    let conn = s.read();
    campaign_or_err(conn, campaign_id)?;
    contact_store::checked_companies(conn, campaign_id)
}

/// Saves a dated fact about a company in this campaign. The same fact with the same link is saved once.
pub fn add_company_fact(
    s: &mut Store,
    campaign_id: i64,
    company_id: i64,
    new: NewSignal,
) -> Result<()> {
    let (fact, url) = (new.fact.trim(), new.url.trim());
    if fact.is_empty() || !url.starts_with("https://") || url.len() <= "https://".len() {
        return Err(usage(
            "A fact needs its text and a link that starts with https://.",
        ));
    }
    s.write(|tx| {
        campaign_or_err(tx, campaign_id)?;
        contact_store::checked_company(tx, campaign_id, company_id)?
            .ok_or_else(|| not_found("company"))?;
        let known = contact_store::signals(tx, company_id)?
            .iter()
            .any(|signal| signal.url == url && signal.fact == fact);
        if !known {
            contact_store::insert_signal(
                tx,
                &Signal {
                    id: 0,
                    company_id,
                    fact: fact.to_string(),
                    label: new.label.trim().to_string(),
                    url: url.to_string(),
                    dated_on: new.dated_on,
                    checked_on: crate::today(),
                },
            )?;
        }
        Ok(())
    })
}

pub fn set_company_fit(
    s: &mut Store,
    campaign_id: i64,
    company_id: i64,
    yes: bool,
    reason: &str,
) -> Result<CampaignCompany> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(usage("Give a reason for the check."));
    }
    s.write(|tx| {
        campaign_or_err(tx, campaign_id)?;
        contact_store::set_company_fit(tx, campaign_id, company_id, yes, reason)?;
        contact_store::checked_company(tx, campaign_id, company_id)?
            .ok_or_else(|| not_found("company"))
    })
}
