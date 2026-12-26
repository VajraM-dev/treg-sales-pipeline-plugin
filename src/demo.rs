//! Invented demo data.

use std::collections::HashMap;

use jiff::{ToSpan, civil::Date};
use serde::Deserialize;

use crate::error::{Error, Kind};
use crate::model::{
    CampaignState, CheckResult, Detail, Fit, NewBet, NewContact, NewProfile, NewRoute, NewSignal,
    ReplyKind, RouteKind, Status,
};
use crate::store::{self, Store};
use crate::{Result, service};

#[derive(Deserialize)]
struct DemoFile {
    profile: NewProfile,
    bets: Vec<DemoBet>,
    opportunities: Vec<DemoOpportunity>,
    people: Vec<DemoPerson>,
}

#[derive(Deserialize)]
struct DemoBet {
    key: String,
    title: String,
    state: CampaignState,
    segment: String,
    problem: String,
    buyer: String,
    offer: String,
    proof: String,
    countries: Vec<String>,
    evidence: String,
    budget_micro: Option<i64>,
}

#[derive(Deserialize)]
struct DemoOpportunity {
    text: String,
    url: String,
    days_ago: i64,
}

#[derive(Deserialize)]
struct DemoPerson {
    name: String,
    role: String,
    company: String,
    domain: String,
    industry: String,
    size: String,
    city: String,
    country: String,
    source_label: String,
    source_url: String,
    found_days_ago: i64,
    routes: Vec<DemoRoute>,
    signals: Vec<DemoSignal>,
    leads: Vec<DemoLead>,
}

#[derive(Deserialize)]
struct DemoRoute {
    kind: RouteKind,
    value: String,
    result: CheckResult,
    checked_days_ago: Option<i64>,
    consent_source: Option<String>,
    consent_days_ago: Option<i64>,
}

#[derive(Deserialize)]
struct DemoSignal {
    fact: String,
    label: String,
    url: String,
    days_ago: i64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DemoLead {
    bet: String,
    started_days_ago: Option<i64>,
    fit: Option<Fit>,
    fit_reason: String,
    guess: String,
    why_person: String,
    actions: Vec<DemoAction>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum DemoAction {
    Ready {
        body: String,
        fact_text: String,
        days_ago: i64,
    },
    First {
        body: String,
        fact_text: String,
        days_ago: i64,
    },
    Followup {
        body: String,
        fact_text: String,
        sent_days_ago: Option<i64>,
    },
    Answer {
        body: String,
        fact_text: String,
    },
    Reply {
        reply: ReplyKind,
        text: String,
        days_ago: i64,
    },
    Snooze {
        days_ago: i64,
        until_in_days: i64,
    },
    Meeting {
        days_ago: i64,
        in_days: i64,
    },
    Lost {
        reason: String,
        days_ago: i64,
    },
}

fn ago(today: Date, days: i64) -> Date {
    today.checked_sub(days.days()).unwrap_or(today)
}

fn after(today: Date, days: i64) -> Date {
    today.checked_add(days.days()).unwrap_or(today)
}

/// Fills an empty temporary database and sets `meta.demo` to `1`.
pub fn load(s: &mut Store, today: Date) -> Result<()> {
    let profiles: i64 = s
        .read()
        .query_row("SELECT count(*) FROM profiles", [], |r| r.get(0))?;
    if profiles != 0 {
        return Err(Error::new(
            Kind::Usage,
            "usage",
            "The demo can only fill an empty database.",
        ));
    }

    let file: DemoFile = serde_json::from_str(include_str!("../data/demo.json"))?;
    let DemoFile {
        profile,
        bets: demo_bets,
        opportunities,
        people,
    } = file;

    let profile = service::create_profile(s, profile)?.id;
    service::switch_profile(s, profile)?;

    for opportunity in &opportunities {
        service::add_opportunity(
            s,
            profile,
            &opportunity.text,
            &opportunity.url,
            ago(today, opportunity.days_ago),
        )?;
    }

    let mut bets = HashMap::new();
    for bet in &demo_bets {
        let campaign_id = service::create_bet(
            s,
            profile,
            NewBet {
                title: bet.title.clone(),
                segment: bet.segment.clone(),
                problem: bet.problem.clone(),
                buyer: bet.buyer.clone(),
                offer: bet.offer.clone(),
                proof: bet.proof.clone(),
                countries: bet.countries.clone(),
                evidence: bet.evidence.clone(),
            },
        )?
        .campaign_id;
        bets.insert(bet.key.clone(), campaign_id);
        if let Some(micro) = bet.budget_micro {
            service::approve_budget(s, campaign_id, micro, "dashboard")?;
        }
        match bet.state {
            CampaignState::Running => {
                service::set_bet_state(s, campaign_id, CampaignState::Running)?;
            }
            CampaignState::Stopped => {
                service::set_bet_state(s, campaign_id, CampaignState::Running)?;
                service::set_bet_state(s, campaign_id, CampaignState::Stopped)?;
            }
            CampaignState::Suggested => {}
        }
    }

    for person in &people {
        let new = NewContact {
            name: person.name.clone(),
            role: person.role.clone(),
            city: person.city.clone(),
            country: person.country.clone(),
            company: person.company.clone(),
            domain: Some(person.domain.clone()),
            industry: person.industry.clone(),
            size: person.size.clone(),
            routes: person
                .routes
                .iter()
                .map(|route| {
                    let checked = route
                        .checked_days_ago
                        .map(|days| (route.result, ago(today, days)));
                    NewRoute {
                        kind: route.kind,
                        value: route.value.clone(),
                        checked,
                        consent_source: route.consent_source.clone(),
                        consent_on: route.consent_days_ago.map(|days| ago(today, days)),
                    }
                })
                .collect(),
            signals: person
                .signals
                .iter()
                .map(|signal| NewSignal {
                    fact: signal.fact.clone(),
                    label: signal.label.clone(),
                    url: signal.url.clone(),
                    dated_on: ago(today, signal.days_ago),
                })
                .collect(),
            source_label: person.source_label.clone(),
            source_url: person.source_url.clone(),
            found_on: ago(today, person.found_days_ago),
        };
        let person_id = service::add_contact(s, profile, new)?.row.person_id;

        for lead in &person.leads {
            let Some(&campaign_id) = bets.get(&lead.bet) else {
                return Err(Error::new(
                    Kind::Failure,
                    "usage",
                    "The built-in demo data names an unknown bet.",
                ));
            };
            let started = ago(
                today,
                lead.started_days_ago.unwrap_or(person.found_days_ago),
            );
            let lead_id = service::use_in_bet(s, person_id, campaign_id, started)?.lead_id;
            if let Some(fit) = lead.fit {
                service::set_fit(
                    s,
                    lead_id,
                    fit,
                    &lead.fit_reason,
                    &lead.guess,
                    &lead.why_person,
                )?;
            }
            for action in &lead.actions {
                apply(s, lead_id, action, today)?;
            }
        }
    }

    s.write(|tx| store::set_meta(tx, "demo", "1"))?;
    Ok(())
}

fn apply(s: &mut Store, lead_id: i64, action: &DemoAction, today: Date) -> Result<()> {
    match action {
        DemoAction::Ready {
            body,
            fact_text,
            days_ago,
        } => make_ready(s, lead_id, body, fact_text, ago(today, *days_ago))?,
        DemoAction::First {
            body,
            fact_text,
            days_ago,
        } => {
            let date = ago(today, *days_ago);
            make_ready(s, lead_id, body, fact_text, date)?;
            service::mark_sent(s, lead_id, date)?;
        }
        DemoAction::Followup {
            body,
            fact_text,
            sent_days_ago,
        } => {
            service::save_message(s, lead_id, body, fact_text)?;
            if let Some(days) = sent_days_ago {
                service::mark_sent(s, lead_id, ago(today, *days))?;
            }
        }
        DemoAction::Answer { body, fact_text } => {
            service::save_message(s, lead_id, body, fact_text)?;
        }
        DemoAction::Reply {
            reply,
            text,
            days_ago,
        } => {
            let detail = Detail::Reply {
                kind: *reply,
                text: text.clone(),
                until: None,
            };
            service::change_status(s, lead_id, Status::Replied, detail, ago(today, *days_ago))?;
        }
        DemoAction::Snooze {
            days_ago,
            until_in_days,
        } => {
            let detail = Detail::Snooze {
                until: Some(after(today, *until_in_days)),
            };
            service::change_status(s, lead_id, Status::Snoozed, detail, ago(today, *days_ago))?;
        }
        DemoAction::Meeting { days_ago, in_days } => {
            let detail = Detail::Meeting {
                on: Some(after(today, *in_days)),
            };
            service::change_status(s, lead_id, Status::Meeting, detail, ago(today, *days_ago))?;
        }
        DemoAction::Lost { reason, days_ago } => {
            let detail = Detail::Lost {
                reason: reason.clone(),
            };
            service::change_status(s, lead_id, Status::Closed, detail, ago(today, *days_ago))?;
        }
    }
    Ok(())
}

fn make_ready(s: &mut Store, lead_id: i64, body: &str, fact_text: &str, date: Date) -> Result<()> {
    let view = service::save_message(s, lead_id, body, fact_text)?;
    if view.status != Status::Ready {
        service::change_status(s, lead_id, Status::Ready, Detail::None, date)?;
    }
    Ok(())
}
