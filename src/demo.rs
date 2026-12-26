//! Invented demo data.

use std::collections::HashMap;

use jiff::{ToSpan, civil::Date};
use serde::Deserialize;

use crate::error::{Error, Kind};
use crate::model::{
    CampaignState, CheckResult, Detail, Fit, Lookup, LookupState, NewBet, NewContact, NewProfile,
    NewRoute, NewSignal, ReplyKind, RouteKind, Status,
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
    save_lookups(s, &bets, today)?;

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
                    "The built-in demo data names an unknown campaign.",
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

fn save_lookups(s: &mut Store, bets: &HashMap<String, i64>, today: Date) -> Result<()> {
    use serde_json::json;

    let rows = [
        (
            "orders",
            "find_companies",
            "companies",
            "treg.companies.search",
            "demo-orders-companies",
            18,
            1_500_000,
            Some(1_250_000),
            LookupState::Done,
            json!({"q": "Distributors with 50 to 400 staff", "limit": 10}),
            Some(
                json!({"output": {"companies": [{"name": "Kestrel Foods", "domain": "kestrelfoods.example"}]}}),
            ),
        ),
        (
            "orders",
            "find_people",
            "people",
            "treg.people.search",
            "demo-orders-people",
            15,
            1_500_000,
            Some(1_070_000),
            LookupState::Done,
            json!({"company_domain": "kestrelfoods.example", "limit": 5}),
            Some(json!({"output": {"people": [{"full_name": "Owen Achterberg"}]}})),
        ),
        (
            "orders",
            "find_emails",
            "find",
            "treg.people.email.find",
            "demo-orders-email",
            12,
            1_000_000,
            Some(800_000),
            LookupState::Done,
            json!({"full_name": "Owen Achterberg", "domain": "kestrelfoods.example"}),
            Some(json!({"output": {"email": "owen@kestrelfoods.example"}})),
        ),
        (
            "orders",
            "find_emails",
            "verify",
            "treg.people.email.verify",
            "demo-orders-verify",
            2,
            40_000,
            None,
            LookupState::Pending,
            json!({"email": "mara@harbourpine.example"}),
            None,
        ),
        (
            "travel",
            "find_companies",
            "companies",
            "treg.companies.search",
            "demo-travel-companies",
            22,
            2_500_000,
            Some(2_400_000),
            LookupState::Done,
            json!({"q": "Travel firms with 50 to 300 staff", "limit": 10}),
            Some(
                json!({"output": {"companies": [{"name": "Bluefen Travel", "domain": "bluefen.example"}]}}),
            ),
        ),
        (
            "travel",
            "find_people",
            "people",
            "treg.people.search",
            "demo-travel-people",
            19,
            2_500_000,
            Some(2_150_000),
            LookupState::Done,
            json!({"company_domain": "bluefen.example", "limit": 5}),
            Some(json!({"output": {"people": [{"full_name": "Ines Fabre"}]}})),
        ),
        (
            "travel",
            "find_emails",
            "find",
            "treg.people.email.find",
            "demo-travel-email",
            16,
            2_500_000,
            Some(1_900_000),
            LookupState::Done,
            json!({"full_name": "Ines Fabre", "domain": "bluefen.example"}),
            Some(json!({"output": {"email": "ines@bluefen.example"}})),
        ),
    ];
    s.write(|tx| {
        for (
            bet,
            recipe,
            step,
            endpoint,
            idem_key,
            days_ago,
            cap_micro,
            charged_micro,
            state,
            request_json,
            result_json,
        ) in rows
        {
            let Some(&campaign_id) = bets.get(bet) else {
                continue;
            };
            let lookup = Lookup {
                id: 0,
                campaign_id,
                recipe: recipe.into(),
                step: step.into(),
                endpoint: endpoint.into(),
                idem_key: idem_key.into(),
                request_json,
                cap_micro,
                charged_micro,
                state,
                call_id: (state == LookupState::Done).then(|| format!("demo-{idem_key}")),
                company_id: None,
                person_id: None,
                result_json,
                at: service::timestamp_for_date(ago(today, days_ago)),
            };
            store::lookups::insert_lookup(tx, &lookup)?;
        }
        Ok(())
    })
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
    service::save_message(s, lead_id, body, fact_text)?;
    service::change_status(s, lead_id, Status::Ready, Detail::None, date)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        ContactFilter, ContactState, LeadView, StateView, Status, TodayView, Verdict,
    };
    use crate::rules::{self, CountryRules, Permission};
    use crate::service;
    use crate::store::Store;
    use jiff::civil::date;
    use std::collections::HashSet;

    const TODAY: Date = date(2027, 1, 12);

    fn loaded(today: Date) -> (tempfile::TempDir, Store, i64) {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        crate::demo::load(&mut s, today).unwrap();
        let profile: i64 = s
            .read()
            .query_row("SELECT id FROM profiles WHERE is_current = 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        (dir, s, profile)
    }

    fn lead_dates(lead: &LeadView) -> Vec<Date> {
        let mut dates = vec![lead.status_since];
        if let Some(signal) = &lead.signal {
            dates.push(signal.dated_on);
            dates.push(signal.checked_on);
        }
        for route in &lead.routes {
            if let Some(date) = route.checked_on {
                dates.push(date);
            }
            if let Some(date) = route.consent_on {
                dates.push(date);
            }
        }
        for item in &lead.history {
            dates.push(item.at.to_zoned_datetime(jiff::tz::TimeZone::UTC).date());
        }
        dates
    }

    fn check_example_link(link: &str) {
        let rest = link
            .strip_prefix("https://")
            .or_else(|| link.strip_prefix("http://"))
            .expect("link has a scheme");
        let host = rest
            .split(['/', ':', '?', '#'])
            .next()
            .unwrap()
            .to_lowercase();
        assert!(host.ends_with(".example"), "link outside .example: {link}");
    }

    fn check_example_email(email: &str) {
        let (_, domain) = email.rsplit_once('@').expect("email has an @");
        assert!(
            domain.to_lowercase().ends_with(".example"),
            "email outside .example: {email}"
        );
    }

    fn check_strings(value: &serde_json::Value) {
        match value {
            serde_json::Value::String(text) => {
                for token in text.split(|c: char| {
                    c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '[' | ']' | '"' | '\'')
                }) {
                    if token.starts_with("https://") || token.starts_with("http://") {
                        check_example_link(token.trim_end_matches('.'));
                    }
                    if token.contains('@') && token.contains('.') {
                        check_example_email(token.trim_end_matches('.'));
                    }
                }
            }
            serde_json::Value::Array(items) => items.iter().for_each(check_strings),
            serde_json::Value::Object(map) => map.values().for_each(check_strings),
            _ => {}
        }
    }

    #[test]
    fn the_demo_state_and_profile_are_invented() {
        let (_dir, mut s, profile) = loaded(TODAY);
        let state: StateView = service::state(&mut s, profile, TODAY).unwrap();
        assert!(state.demo);
        assert_eq!(state.profile.name, "Demo agency");
        assert_eq!(state.profile.kind, crate::model::ProfileKind::Agency);
        assert_eq!(state.profile.id, profile);
    }

    #[test]
    fn today_has_the_mockup_queues_with_messages() {
        let (_dir, mut s, profile) = loaded(TODAY);
        let today: TodayView = service::today(&mut s, profile, TODAY).unwrap();
        assert_eq!(today.date, TODAY);
        assert_eq!(today.replies.len(), 1);
        assert_eq!(today.followups.len(), 1);
        assert_eq!(today.first_messages.len(), 2);
        for lead in today
            .replies
            .iter()
            .chain(&today.followups)
            .chain(&today.first_messages)
        {
            let message = lead
                .message
                .as_ref()
                .expect("every queue lead has a message");
            assert!(!message.body.trim().is_empty(), "{}", lead.name);
        }
    }

    #[test]
    fn board_has_a_card_in_every_status() {
        let (_dir, mut s, profile) = loaded(TODAY);
        let board = service::board(&mut s, profile).unwrap();
        let seen: HashSet<Status> = board.cards.iter().map(|card| card.status).collect();
        for status in [
            Status::NotReady,
            Status::Ready,
            Status::Waiting,
            Status::Replied,
            Status::Meeting,
            Status::Snoozed,
            Status::Closed,
        ] {
            assert!(seen.contains(&status), "the board has no {status:?} card");
        }
    }

    #[test]
    fn bets_show_saved_contacted_counts_suggested_and_opportunities() {
        let (_dir, mut s, profile) = loaded(TODAY);
        let bets = service::bets(&mut s, profile).unwrap();
        assert!(!bets.opportunities.is_empty());
        let running: Vec<_> = bets
            .bets
            .iter()
            .filter(|bet| bet.state == CampaignState::Running)
            .collect();
        assert!(
            running.iter().any(|bet| bet.contacted < 50),
            "no running bet below 50"
        );
        let above = running
            .iter()
            .find(|bet| bet.contacted > 50)
            .expect("no running bet above 50");
        let saved: u32 = s
            .read()
            .query_row(
                "SELECT count(*) FROM leads WHERE campaign_id = ?1 AND sent_count > 0",
                [above.campaign_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(above.contacted, saved);
        assert!(
            bets.bets
                .iter()
                .any(|bet| bet.state == CampaignState::Suggested),
            "no suggested bet"
        );
        for bet in &bets.bets {
            if bet.contacted < 50 {
                assert_eq!(bet.verdict, Verdict::TooEarly);
            } else {
                assert_eq!(bet.verdict, Verdict::EnoughToReview);
            }
        }
    }

    #[test]
    fn contacts_include_never_contacted_not_a_fit_and_do_not_contact() {
        let (_dir, mut s, profile) = loaded(TODAY);
        let all = service::contacts(&mut s, profile, "", ContactFilter::All, 1).unwrap();
        assert!(all.people.iter().any(|row| row.last_contact.is_none()));
        assert!(
            all.people
                .iter()
                .any(|row| row.state == ContactState::NotAFit)
        );
        assert!(
            all.people
                .iter()
                .any(|row| row.state == ContactState::DoNotContact)
        );

        let never =
            service::contacts(&mut s, profile, "", ContactFilter::NeverContacted, 1).unwrap();
        assert!(!never.people.is_empty());
        assert!(never.people.iter().all(|row| row.last_contact.is_none()));

        let not_fit = service::contacts(&mut s, profile, "", ContactFilter::NotAFit, 1).unwrap();
        assert!(!not_fit.people.is_empty());
        assert!(
            not_fit
                .people
                .iter()
                .all(|row| row.state == ContactState::NotAFit)
        );

        let do_not =
            service::contacts(&mut s, profile, "", ContactFilter::DoNotContact, 1).unwrap();
        assert!(!do_not.people.is_empty());
        assert!(
            do_not
                .people
                .iter()
                .all(|row| row.state == ContactState::DoNotContact)
        );
    }

    #[test]
    fn ready_people_pass_country_rules_and_germany_needs_consent() {
        let (_dir, mut s, profile) = loaded(TODAY);
        let rules = CountryRules::shipped();
        let today = service::today(&mut s, profile, TODAY).unwrap();

        for (name, country) in [("Mara Lindqvist", "France"), ("Tom Okafor", "Ireland")] {
            let lead = today
                .first_messages
                .iter()
                .find(|lead| lead.name == name)
                .unwrap_or_else(|| panic!("{name} is not in the first messages"));
            assert_eq!(lead.status, Status::Ready);
            assert_eq!(lead.country, country);
            assert!(lead.missing.is_none());
            assert!(!lead.checks.is_empty());
            let route = lead
                .routes
                .iter()
                .find(|route| {
                    route.kind == RouteKind::Email
                        && route.result == CheckResult::Valid
                        && rules::is_named_address(&route.value)
                })
                .expect("a valid named email");
            assert!(
                matches!(rules.email(country, true), Permission::Allowed { .. }),
                "{country} must allow cold email"
            );
            assert!(
                matches!(
                    rules.email(&lead.country, rules::is_named_address(&route.value)),
                    Permission::Allowed { .. }
                ),
                "{name} must pass the country rule"
            );
        }

        let board = service::board(&mut s, profile).unwrap();
        let jonas = board
            .cards
            .iter()
            .find(|card| card.name == "Jonas Weil")
            .expect("the German contact is missing");
        let jonas_contact = service::contact(&mut s, jonas.person_id).unwrap();
        assert_eq!(jonas_contact.row.country, "Germany");
        assert_eq!(jonas.status, Status::NotReady);
        let route = jonas_contact
            .routes
            .iter()
            .find(|route| route.kind == RouteKind::Email)
            .expect("the German contact has an email");
        assert_eq!(route.result, CheckResult::Valid);
        assert!(route.consent_source.is_none());
        assert!(route.consent_on.is_none());
        let missing = jonas.missing.as_deref().expect("Germany needs consent");
        assert!(missing.contains("Germany"), "{missing}");
        assert!(missing.to_lowercase().contains("consent"), "{missing}");
        assert_eq!(rules.email("Germany", true), Permission::ConsentNeeded);
    }

    #[test]
    fn loading_on_new_years_day_and_leap_day_has_no_unplanned_future_dates() {
        for today in [date(2027, 1, 1), date(2028, 2, 29)] {
            let (_dir, mut s, profile) = loaded(today);
            let state = service::state(&mut s, profile, today).unwrap();
            assert_eq!(state.today, today);
            let today_view = service::today(&mut s, profile, today).unwrap();
            let board = service::board(&mut s, profile).unwrap();
            let contacts = service::contacts(&mut s, profile, "", ContactFilter::All, 1).unwrap();

            for row in &contacts.people {
                if let Some(last) = row.last_contact {
                    assert!(last <= today, "{}", row.name);
                }
                let contact = service::contact(&mut s, row.person_id).unwrap();
                assert!(contact.found_on <= today);
                for route in &contact.routes {
                    if let Some(date) = route.checked_on {
                        assert!(date <= today, "{}", row.name);
                    }
                    if let Some(date) = route.consent_on {
                        assert!(date <= today, "{}", row.name);
                    }
                }
                for signal in &contact.signals {
                    assert!(signal.dated_on <= today, "{}", row.name);
                    assert!(signal.checked_on <= today, "{}", row.name);
                }
                for item in &contact.history {
                    let date = item.at.to_zoned_datetime(jiff::tz::TimeZone::UTC).date();
                    assert!(date <= today, "{}", row.name);
                }
            }
            for card in &board.cards {
                assert!(card.status_since <= today, "{}", card.name);
            }
            let all_leads: Vec<&LeadView> = today_view
                .replies
                .iter()
                .chain(&today_view.followups)
                .chain(&today_view.first_messages)
                .collect();
            for lead in all_leads {
                for date in lead_dates(lead) {
                    assert!(date <= today, "{} has date {date}", lead.name);
                }
                if lead.due_on.is_some_and(|due| due > today) {
                    assert!(
                        matches!(
                            lead.status,
                            Status::Waiting | Status::Meeting | Status::Snoozed
                        ),
                        "{} has an unplanned future date",
                        lead.name
                    );
                }
            }
        }
    }

    #[test]
    fn every_demo_email_and_link_uses_example() {
        let (_dir, mut s, profile) = loaded(TODAY);
        let file: serde_json::Value =
            serde_json::from_str(include_str!("../data/demo.json")).unwrap();
        check_strings(&file);

        let state = service::state(&mut s, profile, TODAY).unwrap();
        if let Some(link) = &state.profile.calendar_url {
            check_example_link(link);
        }
        let bets = service::bets(&mut s, profile).unwrap();
        for opportunity in &bets.opportunities {
            check_example_link(&opportunity.url);
        }
        let today = service::today(&mut s, profile, TODAY).unwrap();
        for lead in today
            .replies
            .iter()
            .chain(&today.followups)
            .chain(&today.first_messages)
        {
            if let Some(signal) = &lead.signal {
                check_example_link(&signal.url);
            }
            for route in &lead.routes {
                if route.kind == RouteKind::Email {
                    check_example_email(&route.value);
                }
            }
        }
        let contacts = service::contacts(&mut s, profile, "", ContactFilter::All, 1).unwrap();
        for row in &contacts.people {
            let contact = service::contact(&mut s, row.person_id).unwrap();
            if let Some(domain) = &contact.domain {
                assert!(
                    domain.to_lowercase().ends_with(".example"),
                    "domain outside .example: {domain}"
                );
            }
            if !contact.source_url.is_empty() {
                check_example_link(&contact.source_url);
            }
            for route in &contact.routes {
                if route.kind == RouteKind::Email {
                    check_example_email(&route.value);
                }
            }
            for signal in &contact.signals {
                check_example_link(&signal.url);
            }
        }
    }
    #[test]
    fn running_bets_show_spent_and_reserved_like_the_mockup() {
        let (_dir, mut s, profile) = loaded(TODAY);
        let bets = service::bets(&mut s, profile).unwrap();
        let orders = bets
            .bets
            .iter()
            .find(|bet| bet.title == "Distributors who still type in emailed orders")
            .unwrap();
        let budget = orders.budget.as_ref().unwrap();
        assert_eq!(budget.charged_micro, 3_120_000);
        assert_eq!(budget.reserved_micro, 40_000);
        assert_eq!(budget.left_micro, 1_840_000);
        let travel = bets
            .bets
            .iter()
            .find(|bet| bet.title == "Travel firms with a growing support queue")
            .unwrap();
        let budget = travel.budget.as_ref().unwrap();
        assert_eq!(budget.charged_micro, 6_450_000);
        assert_eq!(budget.reserved_micro, 0);
        assert_eq!(budget.left_micro, 1_550_000);
    }
}
