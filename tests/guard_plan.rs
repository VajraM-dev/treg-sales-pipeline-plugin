//! Plans: only a person approves money, and nothing can spend above what they approved.

mod common;

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Barrier};

use common::*;
use sales_pipeline::model::*;
use sales_pipeline::recipes::{RunReport, run_from};
use sales_pipeline::store::{Store, lookups};
use sales_pipeline::treg::{Method, Price, Reply, Treg};
use sales_pipeline::{Error, Kind, demo, recipes, service};
use serde_json::{Value, json};

const RECIPES: &str = r#"{"recipes":[
  {"id":"emails","title":"Find emails","steps":[
    {"id":"find","endpoint":"treg.people.email.find","for_each":"person","max_calls":1,"rows":1,"max_usd":"0.10",
     "body":{"full_name":"{person.name}","domain":"{company.domain}"},
     "save":"email","map":{"email":"/output/email"}}]},
  {"id":"people","title":"Find people","steps":[
    {"id":"search","endpoint":"treg.people.search","for_each":"company","max_calls":1,"rows":5,"max_usd":"0.10",
     "body":{"company_domain":"{company.domain}","country":"{company.country_code}","limit":5},
     "save":"person","list":"/output/people","map":{"name":"/name","country":"/country","location":"/location"}}]}]}"#;

/// The most that one lookup may cost.
const CAP: i64 = 100_000;

enum Answer {
    Charge(i64),
    /// The call may have been charged, so its ceiling stays reserved.
    Unknown,
}

struct Fake {
    answer: Box<dyn Fn() -> Answer>,
    result: Value,
    bodies: RefCell<Vec<Value>>,
    charged: Cell<i64>,
}

impl Fake {
    fn new(answer: impl Fn() -> Answer + 'static) -> Fake {
        Fake {
            answer: Box::new(answer),
            result: json!({"output": {"email": "found@sample.example"}}),
            bodies: RefCell::default(),
            charged: Cell::new(0),
        }
    }

    fn charging(micro: i64) -> Fake {
        Fake::new(move || Answer::Charge(micro))
    }

    fn calls(&self) -> usize {
        self.bodies.borrow().len()
    }
}

impl Treg for Fake {
    fn call(
        &self,
        _: Method,
        _: &str,
        body: &Value,
        _: i64,
        _: &str,
    ) -> sales_pipeline::Result<Reply> {
        self.bodies.borrow_mut().push(body.clone());
        match (self.answer)() {
            Answer::Charge(micro) => {
                self.charged.set(self.charged.get() + micro);
                Ok(Reply {
                    result: self.result.clone(),
                    charged_micro: Some(micro),
                    call_id: "call".into(),
                    http_status: 200,
                })
            }
            Answer::Unknown => Err(Error::new(Kind::Failure, "lookup_held", "No answer.")),
        }
    }
    fn price(&self, _: &str, _: u32, _: i64) -> sales_pipeline::Result<Price> {
        Ok(Price {
            likely_micro: CAP,
            max_micro: CAP,
            free_left: None,
        })
    }
    fn check(&self) -> sales_pipeline::Result<String> {
        Ok("treg 0.0.0".into())
    }
}

fn run(
    s: &mut Store,
    t: &Fake,
    recipe: &str,
    bet: i64,
    rows: u32,
) -> sales_pipeline::Result<RunReport> {
    run_from(RECIPES, s, t, recipe, bet, rows, crate::today())
}

/// The real date, because a held lookup may be retried for 24 hours.
fn today() -> jiff::civil::Date {
    jiff::ZonedDateTime::now().date()
}

/// People without an address, each at their own company.
fn add_people(s: &mut Store, profile: i64, bet: i64, count: usize) {
    for n in 0..count {
        let domain = format!("company{n}-{bet}.example");
        lead(
            s,
            profile,
            bet,
            person(&format!("Person {n}"), Some(&domain), vec![]),
        );
    }
}

fn draft(s: &mut Store, profile: i64, campaigns: &[i64]) -> PlanView {
    let new = NewPlan {
        campaigns: campaigns.to_vec(),
        suggested_usd: "10".into(),
    };
    service::create_plan(s, profile, new).unwrap()
}

/// A profile with two campaigns, and people to look up in each.
fn two(people: usize) -> (Db, i64, [i64; 2]) {
    let Db { mut s, dir } = db();
    let a = profile(&mut s, "A");
    let bets = [
        suggested_bet(&mut s, a, "Orders"),
        suggested_bet(&mut s, a, "Tours"),
    ];
    for bet in bets {
        add_people(&mut s, a, bet, people);
    }
    (Db { s, dir }, a, bets)
}

fn limit(s: &Store, bet: i64) -> i64 {
    lookups::latest_budget(s.read(), bet)
        .unwrap()
        .unwrap()
        .limit_micro
}

fn used(s: &Store, bet: i64) -> i64 {
    lookups::charged_micro(s.read(), bet).unwrap() + lookups::reserved_micro(s.read(), bet).unwrap()
}

fn allocated(view: &PlanView) -> i64 {
    view.campaigns.iter().map(|item| item.allocated_micro).sum()
}

fn command(home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pipeline"));
    command
        .arg("--json")
        .args(args)
        .env("PIPELINE_HOME", home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn answer(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"))
}

#[test]
fn a_draft_starts_and_spends_nothing() {
    let (Db { mut s, dir: _dir }, a, bets) = two(1);
    let before = table(s.read(), "campaigns");
    let view = draft(&mut s, a, &bets);
    assert_eq!(view.state, PlanState::Draft);
    assert_eq!((view.suggested_micro, view.limit_micro), (10_000_000, None));
    // Two companies, two searches for people and two checked addresses, at the highest prices.
    assert_eq!(view.person_micro, 2 * (5_000 + 50_000 + 60_000));
    assert_eq!((view.left_micro, view.unallocated_micro), (0, 0));
    assert_eq!(view.steps.len(), 5);
    assert!(view.steps.iter().all(|step| step.state == StepState::Todo));
    assert_eq!(table(s.read(), "campaigns"), before);
    assert_eq!(count(&s, "SELECT count(*) FROM budgets"), 0);
    let fake = Fake::charging(1);
    assert!(run(&mut s, &fake, "emails", bets[0], 1).is_err());
    assert_eq!(fake.calls(), 0);

    // The agent cannot do as if it were approved.
    let plan = view.plan_id;
    for error in [
        service::allocate(&mut s, bets[0], 1, "More").unwrap_err(),
        service::plan_step(&mut s, plan, 1, StepState::Doing, "").unwrap_err(),
        service::finish_plan(&mut s, plan, "Done").unwrap_err(),
    ] {
        assert_eq!(error.kind, Kind::NeedsPerson);
    }
}

#[test]
fn a_plan_needs_one_to_five_different_campaigns_of_its_profile() {
    let (Db { mut s, dir: _dir }, a, bets) = two(0);
    let b = profile(&mut s, "B");
    let other = suggested_bet(&mut s, b, "Orders");
    for campaigns in [
        vec![],
        vec![bets[0], bets[0]],
        vec![other],
        vec![99],
        vec![1; 6],
    ] {
        let new = NewPlan {
            campaigns,
            suggested_usd: "10".into(),
        };
        assert!(service::create_plan(&mut s, a, new).is_err());
    }
    let first = draft(&mut s, a, &bets).plan_id;
    let second = draft(&mut s, a, &bets[..1]).plan_id;
    assert_ne!(first, second);
    assert!(
        service::approve_plan(&mut s, first, 1_000_000, "dashboard").is_err(),
        "a replaced draft must not be approved"
    );
    service::approve_plan(&mut s, second, 1_000_000, "dashboard").unwrap();
    let new = NewPlan {
        campaigns: bets.to_vec(),
        suggested_usd: "10".into(),
    };
    let error = service::create_plan(&mut s, a, new).unwrap_err();
    assert_eq!(error.code, "usage");
    assert_eq!(service::plan(&mut s, a).unwrap().unwrap().plan_id, second);
    assert_eq!(service::plan(&mut s, b).unwrap(), None);
}

#[test]
fn rule_1_the_command_cannot_approve_without_a_person() {
    let (Db { mut s, dir }, a, bets) = two(0);
    draft(&mut s, a, &bets);
    let before = dump(s.read());
    let output = command(dir.path(), &["plan", "approve", "10"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(answer(&output)["error"]["code"], "needs_person");
    assert_eq!(dump(s.read()), before);
}

#[test]
fn rules_4_5_and_6_approval_gives_half_the_limit_in_equal_shares() {
    let (Db { mut s, dir: _dir }, a, bets) = two(3);
    // One campaign has already spent some, and one lookup is still held.
    service::approve_budget(&mut s, bets[0], 1_000_000, "dashboard").unwrap();
    service::set_bet_state(&mut s, bets[0], CampaignState::Running).unwrap();
    run(&mut s, &Fake::charging(30_000), "emails", bets[0], 1).unwrap();
    run(&mut s, &Fake::new(|| Answer::Unknown), "emails", bets[0], 1).unwrap();
    assert_eq!(used(&s, bets[0]), 30_000 + CAP);

    let plan = draft(&mut s, a, &bets).plan_id;
    let view = service::approve_plan(&mut s, plan, 1_000_003, "dashboard").unwrap();
    assert_eq!(view.state, PlanState::Approved);
    assert_eq!(view.limit_micro, Some(1_000_003));
    assert_eq!(
        (view.charged_micro, view.reserved_micro, view.left_micro),
        (0, 0, 1_000_003),
        "money counts from the approval"
    );
    assert_eq!(view.unallocated_micro, 500_003);
    for (item, before) in view.campaigns.iter().zip([30_000 + CAP, 0]) {
        assert_eq!(item.allocated_micro, 250_000);
        let budget = lookups::latest_budget(s.read(), item.campaign_id)
            .unwrap()
            .unwrap();
        assert_eq!(budget.limit_micro, before + 250_000);
        assert_eq!(budget.approved_via, format!("plan {plan}"));
        let sql = "SELECT count(*) FROM campaigns WHERE state='running' AND id=";
        assert_eq!(count(&s, &format!("{sql}{}", item.campaign_id)), 1);
    }

    // The one check in the lookups stops at the share.
    let fake = Fake::charging(CAP);
    let error = run(&mut s, &fake, "emails", bets[1], 5).unwrap_err();
    assert_eq!(error.code, "budget_exceeded");
    assert_eq!(fake.calls(), 2);
    let view = service::plan(&mut s, a).unwrap().unwrap();
    assert_eq!(view.campaigns[1].charged_micro, 2 * CAP);
    assert_eq!(view.campaigns[1].left_micro, 250_000 - 2 * CAP);
}

#[test]
fn rules_2_and_3_an_allocation_fits_the_limit_and_what_was_used() {
    let (Db { mut s, dir: _dir }, a, bets) = two(3);
    let plan = draft(&mut s, a, &bets).plan_id;
    service::approve_plan(&mut s, plan, 1_000_000, "dashboard").unwrap();
    // One charged and one held.
    run(&mut s, &Fake::charging(40_000), "emails", bets[0], 1).unwrap();
    run(&mut s, &Fake::new(|| Answer::Unknown), "emails", bets[0], 1).unwrap();
    let view = service::plan(&mut s, a).unwrap().unwrap();
    assert_eq!((view.charged_micro, view.reserved_micro), (40_000, CAP));
    assert_eq!(view.left_micro, 1_000_000 - 40_000 - CAP);

    let before = dump(s.read());
    let low = service::allocate(&mut s, bets[0], 40_000 + CAP - 1, "Less").unwrap_err();
    assert_eq!(low.code, "usage");
    let high = service::allocate(&mut s, bets[0], 750_001, "More").unwrap_err();
    assert_eq!(
        (high.code, high.kind),
        ("budget_exceeded", Kind::NeedsPerson)
    );
    assert!(service::allocate(&mut s, bets[0], 300_000, "  ").is_err());
    assert_eq!(dump(s.read()), before);

    let view = service::allocate(&mut s, bets[0], 750_000, "Better leads").unwrap();
    assert_eq!((allocated(&view), view.unallocated_micro), (1_000_000, 0));
    assert_eq!(limit(&s, bets[0]), 750_000);
    assert_eq!(view.log[0].campaign_id, Some(bets[0]));
    assert!(view.log[0].text.contains("Better leads"));
    let view = service::allocate(&mut s, bets[0], 40_000 + CAP, "Enough").unwrap();
    assert_eq!(view.campaigns[0].left_micro, 0);
}

#[test]
fn rule_7_a_new_limit_covers_what_is_set_aside() {
    let (Db { mut s, dir: _dir }, a, bets) = two(0);
    let plan = draft(&mut s, a, &bets).plan_id;
    service::approve_plan(&mut s, plan, 1_000_000, "dashboard").unwrap();
    service::allocate(&mut s, bets[0], 400_000, "More").unwrap();
    assert!(service::approve_plan(&mut s, plan, 649_999, "dashboard").is_err());
    for limit in [650_000, 3_000_000] {
        let view = service::approve_plan(&mut s, plan, limit, "dashboard").unwrap();
        assert_eq!(view.limit_micro, Some(limit));
        assert_eq!(allocated(&view), 650_000, "only the agent moves the rest");
    }
}

#[test]
fn rule_8_a_campaign_in_an_open_plan_has_no_budget_of_its_own() {
    let (Db { mut s, dir: _dir }, a, bets) = two(0);
    let plan = draft(&mut s, a, &bets[..1]).plan_id;
    for _ in 0..2 {
        let error = service::approve_budget(&mut s, bets[0], 9_000_000, "dashboard").unwrap_err();
        assert_eq!(
            error.message,
            "This campaign is part of a plan. Change the plan's budget instead."
        );
        // Now the same for the approved plan.
        service::approve_plan(&mut s, plan, 1_000_000, "dashboard").unwrap();
    }
    service::approve_budget(&mut s, bets[1], 1, "dashboard").unwrap();
    service::stop_plan(&mut s, plan).unwrap();
    service::approve_budget(&mut s, bets[0], 9_000_000, "dashboard").unwrap();
}

#[test]
fn rule_9_an_ended_plan_spends_nothing_more() {
    for finish in [true, false] {
        let (Db { mut s, dir: _dir }, a, bets) = two(4);
        let plan = draft(&mut s, a, &bets).plan_id;
        service::approve_plan(&mut s, plan, 2_000_000, "dashboard").unwrap();
        run(&mut s, &Fake::charging(40_000), "emails", bets[0], 1).unwrap();
        run(&mut s, &Fake::new(|| Answer::Unknown), "emails", bets[0], 1).unwrap();
        let view = if finish {
            assert!(service::finish_plan(&mut s, plan, " ").is_err());
            service::finish_plan(&mut s, plan, "One good lead.").unwrap()
        } else {
            service::stop_plan(&mut s, plan).unwrap()
        };
        let shares: Vec<i64> = view.campaigns.iter().map(|c| c.allocated_micro).collect();
        assert_eq!(shares, [40_000 + CAP, 0]);
        assert_eq!((view.charged_micro, view.reserved_micro), (40_000, CAP));
        assert!(view.ended_at.is_some());
        assert!(limit(&s, bets[1]) <= 1);

        // Whatever a held lookup turns out to cost, and even when a stopped campaign is started again.
        s.write(|tx| {
            tx.execute(
                "UPDATE lookups SET state='done', charged_micro=1 WHERE state='held'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        let running = count(&s, "SELECT count(*) FROM campaigns WHERE state='running'");
        assert_eq!(running, if finish { 2 } else { 0 });
        let fake = Fake::charging(1);
        for bet in bets {
            service::set_bet_state(&mut s, bet, CampaignState::Running).unwrap();
            let error = run(&mut s, &fake, "emails", bet, 5).unwrap_err();
            assert_eq!(error.code, "budget_exceeded");
        }
        assert_eq!(fake.calls(), 0);
        let budgets = service::bets(&mut s, a).unwrap().bets;
        assert!(
            budgets
                .iter()
                .all(|b| b.budget.as_ref().unwrap().plan_ended)
        );
        assert!(
            budgets
                .iter()
                .all(|b| b.budget.as_ref().unwrap().left_micro == 0)
        );

        for error in [
            service::allocate(&mut s, bets[0], CAP * 5, "More").unwrap_err(),
            service::approve_plan(&mut s, plan, 9_000_000, "dashboard").unwrap_err(),
            service::plan_note(&mut s, plan, None, "Note").unwrap_err(),
            service::stop_plan(&mut s, plan).unwrap_err(),
        ] {
            assert_eq!(error.code, "usage");
        }
    }
}

#[test]
fn stopping_a_draft_leaves_the_campaigns_as_they_were() {
    let (Db { mut s, dir: _dir }, a, bets) = two(0);
    service::approve_budget(&mut s, bets[0], 1_000_000, "dashboard").unwrap();
    service::set_bet_state(&mut s, bets[0], CampaignState::Running).unwrap();
    let before = (table(s.read(), "campaigns"), table(s.read(), "budgets"));
    let plan = draft(&mut s, a, &bets).plan_id;
    let view = service::stop_plan(&mut s, plan).unwrap();
    assert_eq!(view.state, PlanState::Stopped);
    assert_eq!(
        (table(s.read(), "campaigns"), table(s.read(), "budgets")),
        before
    );
}

#[test]
fn rule_10_undo_does_not_reverse_a_plan() {
    let (Db { mut s, dir: _dir }, a, bets) = two(1);
    let plan = draft(&mut s, a, &bets).plan_id;
    let refused = |s: &mut Store| {
        let before = dump(s.read());
        let error = service::undo(s, a).unwrap_err();
        assert_eq!(
            error.message,
            "The last change was approving, finishing or stopping a plan, and it cannot be undone."
        );
        assert_eq!(dump(s.read()), before);
    };
    service::approve_plan(&mut s, plan, 1_000_000, "dashboard").unwrap();
    refused(&mut s);
    service::finish_plan(&mut s, plan, "Done").unwrap();
    refused(&mut s);
    let plan = draft(&mut s, a, &bets).plan_id;
    service::approve_plan(&mut s, plan, 1_000_000, "dashboard").unwrap();
    service::stop_plan(&mut s, plan).unwrap();
    refused(&mut s);
}

#[test]
fn two_programs_cannot_allocate_the_same_money() {
    let (Db { mut s, dir }, a, bets) = two(0);
    let plan = draft(&mut s, a, &bets).plan_id;
    service::approve_plan(&mut s, plan, 1_000_000, "dashboard").unwrap();
    for round in 0..5 {
        for bet in bets {
            service::allocate(&mut s, bet, 250_000, "Start again").unwrap();
        }
        // Each fits alone, and both together do not.
        let programs: Vec<_> = bets
            .iter()
            .map(|bet| {
                let bet = bet.to_string();
                command(
                    dir.path(),
                    &["plan", "allocate", &bet, "0.75", "--reason", "Good leads"],
                )
                .spawn()
                .unwrap()
            })
            .collect();
        let codes: Vec<_> = programs
            .into_iter()
            .map(|program| program.wait_with_output().unwrap().status.code().unwrap())
            .collect();
        assert_eq!(
            codes.iter().filter(|code| **code == 0).count(),
            1,
            "{round}: {codes:?}"
        );
        assert!(codes.contains(&3), "{round}: {codes:?}");
        let view = service::plan(&mut s, a).unwrap().unwrap();
        assert_eq!(allocated(&view), 1_000_000);
    }
}

#[test]
fn two_programs_cannot_pay_with_the_same_money() {
    let (Db { mut s, dir }, a, bets) = two(6);
    let plan = draft(&mut s, a, &bets[..1]).plan_id;
    // The share pays for two lookups.
    service::approve_plan(&mut s, plan, 5 * CAP, "dashboard").unwrap();
    let path = dir.path().join("pipeline.db");
    let barrier = Arc::new(Barrier::new(3));
    let (bet, other) = (bets[0], bets[1]);
    let payers: Vec<_> = [bet, bet]
        .into_iter()
        .map(|bet| {
            let (path, barrier) = (path.clone(), barrier.clone());
            std::thread::spawn(move || {
                let mut s = Store::open(&path).unwrap();
                let fake = Fake::charging(CAP);
                barrier.wait();
                let _ = run(&mut s, &fake, "emails", bet, 6);
                fake.charged.get()
            })
        })
        .collect();
    // Meanwhile the agent tries to take the money away again.
    barrier.wait();
    for _ in 0..20 {
        let _ = service::allocate(&mut s, bet, CAP, "Less");
    }
    let paid: i64 = payers.into_iter().map(|payer| payer.join().unwrap()).sum();
    let view = service::plan(&mut s, a).unwrap().unwrap();
    // One lookup can be asked twice with the same key, and is then charged once.
    assert!(view.charged_micro >= CAP);
    assert!(view.charged_micro <= paid);
    assert!(view.charged_micro + view.reserved_micro <= view.campaigns[0].allocated_micro);
    assert!(view.charged_micro <= 2 * CAP + CAP / 2);
    assert_eq!(used(&s, other), 0);
}

/// Small and repeatable, which is all a test needs.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

#[test]
fn no_order_of_steps_spends_above_the_limit() {
    for seed in 1..=6u64 {
        let (Db { mut s, dir: _dir }, a, bets) = two(25);
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let (mut paid_before, mut paid) = (0, 0);
        for round in 0..2 {
            let plan = draft(&mut s, a, &bets).plan_id;
            let mut limit = 1 + random.below(1_500_000) as i64;
            service::approve_plan(&mut s, plan, limit, "dashboard").unwrap();
            for step in 0..40 {
                let bet = bets[random.below(2) as usize];
                match random.below(6) {
                    0 | 1 => {
                        let micro = random.below(1_000_000) as i64;
                        let _ = service::allocate(&mut s, bet, micro, "Try");
                    }
                    2 => {
                        let new = 1 + random.below(2_000_000) as i64;
                        if service::approve_plan(&mut s, plan, new, "dashboard").is_ok() {
                            limit = new;
                        }
                    }
                    n => {
                        let charge = random.below(CAP as u64 + 1) as i64;
                        let fake = Fake::new(move || {
                            if n == 5 {
                                Answer::Unknown
                            } else {
                                Answer::Charge(charge)
                            }
                        });
                        let rows = 1 + random.below(3) as u32;
                        let _ = run(&mut s, &fake, "emails", bet, rows);
                        paid += fake.charged.get();
                    }
                }
                let view = service::plan(&mut s, a).unwrap().unwrap();
                let place = format!("seed {seed}, round {round}, step {step}: {view:?}");
                assert_eq!(view.limit_micro, Some(limit), "{place}");
                assert!(allocated(&view) <= limit, "{place}");
                assert!(view.charged_micro + view.reserved_micro <= limit, "{place}");
                for item in &view.campaigns {
                    assert!(item.left_micro >= 0, "{place}");
                }
                assert!(paid - paid_before <= limit, "{place}");
            }
            service::finish_plan(&mut s, plan, "Done").unwrap();
            for bet in bets {
                let fake = Fake::charging(1);
                let _ = run(&mut s, &fake, "emails", bet, 25);
                assert_eq!(fake.calls(), 0, "seed {seed}, round {round}");
            }
            // Settles what is held, so the next plan counts only its own calls.
            s.write(|tx| {
                tx.execute(
                    "UPDATE lookups SET state='failed', charged_micro=cap_micro WHERE state='held'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
            paid_before = paid;
        }
        assert!(paid > 0, "seed {seed} paid for nothing");
    }
}

fn companies(s: &mut Store, bet: i64) -> Vec<CampaignCompany> {
    service::campaign_companies(s, bet).unwrap()
}

#[test]
fn a_plan_pays_only_for_companies_that_fit() {
    let (Db { mut s, dir: _dir }, a, [bet, _]) = two(3);
    let list = companies(&mut s, bet);
    assert!(list.iter().all(|c| c.fit.is_none() && c.people == 1));
    let [yes, no, unchecked] = [0, 1, 2].map(|n| list[n].company_id);
    assert!(service::set_company_fit(&mut s, bet, yes, true, " ").is_err());
    let error = service::set_company_fit(&mut s, bet, 999, true, "Fits").unwrap_err();
    assert_eq!(error.code, "not_found");
    let saved = service::set_company_fit(&mut s, bet, no, false, "Sells to consumers").unwrap();
    assert_eq!(
        (saved.fit, saved.fit_reason.as_str()),
        (Some(false), "Sells to consumers")
    );
    service::set_company_fit(&mut s, bet, yes, true, "Wholesaler").unwrap();

    let asked = |fake: &Fake| -> Vec<String> {
        let bodies = fake.bodies.borrow();
        bodies
            .iter()
            .map(|body| body["company_domain"].as_str().unwrap().to_string())
            .collect()
    };
    let domain = |id: i64| {
        list.iter()
            .find(|c| c.company_id == id)
            .unwrap()
            .domain
            .clone()
            .unwrap()
    };
    let plan = draft(&mut s, a, &[bet]).plan_id;
    service::approve_plan(&mut s, plan, 2_000_000, "dashboard").unwrap();
    let fake = Fake::charging(1);
    let report = run(&mut s, &fake, "people", bet, 5).unwrap();
    assert_eq!(asked(&fake), [domain(yes)]);
    assert_eq!(report.skipped, 2);

    // People at a company that does not fit are skipped too.
    let fake = Fake::charging(1);
    let report = run(&mut s, &fake, "emails", bet, 5).unwrap();
    assert_eq!((fake.calls(), report.skipped), (2, 1));

    // Without an approved plan, a company that is not checked counts as before.
    service::finish_plan(&mut s, plan, "Done").unwrap();
    service::approve_budget(&mut s, bet, 2_000_000, "dashboard").unwrap();
    let fake = Fake::charging(1);
    let report = run(&mut s, &fake, "people", bet, 5).unwrap();
    assert_eq!(asked(&fake), [domain(unchecked)]);
    assert_eq!(report.skipped, 1);
    let view = service::plan(&mut s, a).unwrap().unwrap();
    assert_eq!(
        (view.campaigns[0].companies, view.campaigns[0].companies_fit),
        (3, 1)
    );
}

#[test]
fn someone_in_another_country_is_not_saved() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    lead(
        &mut s,
        a,
        bet,
        verified(
            "Owen Achterberg",
            "kestrelfoods.example",
            "owen@kestrelfoods.example",
        ),
    );
    let mut fake = Fake::charging(1);
    fake.result = json!({"output": {"people": [
        {"name": "Lena Moss", "country": "IE"},
        {"name": "Tom Okafor", "country": "France"},
        {"name": "Ada Silva", "location": "Lyon, France"},
        {"name": "Mara Lindqvist"},
    ]}});
    let report = run(&mut s, &fake, "people", bet, 5).unwrap();
    assert_eq!((report.saved, report.skipped, report.unmapped), (2, 2, 0));
    assert_eq!(count(&s, "SELECT count(*) FROM people"), 3);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM people WHERE name IN ('Tom Okafor','Ada Silva')"
        ),
        0
    );
}

#[test]
fn find_people_asks_for_the_company_country_when_it_is_known() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    for (n, country) in ["Ireland", ""].into_iter().enumerate() {
        let mut new = person("Sam Lee", Some(&format!("company{n}.example")), vec![]);
        new.country = country.into();
        lead(&mut s, a, bet, new);
    }
    let fake = Fake::charging(1);
    let report = recipes::run(&mut s, &fake, "find_people", bet, 5, crate::today()).unwrap();
    assert_eq!(report.skipped, 0);
    let bodies = fake.bodies.borrow();
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0]["country"], "IE");
    assert!(bodies[1].get("country").is_none(), "{}", bodies[1]);
}

#[test]
fn the_dashboard_shows_when_an_agent_works_on_the_plan() {
    let (Db { mut s, dir }, a, bets) = two(1);
    let plan = draft(&mut s, a, &bets).plan_id;
    let agent = |s: &mut Store| service::state(s, a, crate::today()).unwrap().agent;
    let step = || {
        let output = command(dir.path(), &["plan", "note", "Looking at websites"]).output();
        assert!(output.unwrap().status.success());
    };
    assert_eq!(agent(&mut s), AgentState::Away);
    let wait = command(dir.path(), &["plan", "wait", "--wait", "0"]).output();
    assert!(wait.unwrap().status.success());
    assert_eq!(agent(&mut s), AgentState::Listening);
    service::approve_plan(&mut s, plan, 1_000_000, "dashboard").unwrap();
    assert_ne!(
        agent(&mut s),
        AgentState::Working,
        "a click is not agent work"
    );
    step();
    assert_eq!(agent(&mut s), AgentState::Working);
    service::finish_plan(&mut s, plan, "Done").unwrap();
    assert_ne!(agent(&mut s), AgentState::Working);
}

#[test]
fn the_plan_shows_its_steps_people_and_log() {
    let (Db { mut s, dir }, a, bets) = two(1);
    lead(
        &mut s,
        a,
        bets[0],
        verified("Ines Fabre", "alder.example", "ines@alder.example"),
    );
    let not = lead(
        &mut s,
        a,
        bets[0],
        verified("Tom Okafor", "larkspur.example", "tom@larkspur.example"),
    );
    service::set_fit(&mut s, not.lead, Fit::No, "Left the company", "", "").unwrap();
    let plan = draft(&mut s, a, &bets).plan_id;
    service::approve_plan(&mut s, plan, 1_000_000, "dashboard").unwrap();
    let view = service::plan_step(&mut s, plan, 1, StepState::Done, "24 found").unwrap();
    assert_eq!(
        (view.steps[0].state, view.steps[0].note.as_str()),
        (StepState::Done, "24 found")
    );
    assert!(service::plan_step(&mut s, plan, 0, StepState::Done, "").is_err());
    assert!(service::plan_step(&mut s, plan, 6, StepState::Done, "").is_err());
    let other = suggested_bet(&mut s, a, "Hotels");
    assert!(service::plan_note(&mut s, plan, Some(other), "Hello").is_err());
    for n in 0..35 {
        service::plan_note(&mut s, plan, Some(bets[0]), &format!("Note {n}")).unwrap();
    }
    let view = service::plan(&mut s, a).unwrap().unwrap();
    assert_eq!(view.log.len(), 30);
    assert_eq!(view.log[0].text, "Note 34");
    assert_eq!(view.log[0].campaign.as_deref(), Some("Orders"));
    assert_eq!((view.campaigns[0].people, view.campaigns[0].ready), (3, 1));

    let output = command(dir.path(), &["plan", "show"]).output().unwrap();
    assert_eq!(
        answer(&output)["data"],
        serde_json::to_value(&view).unwrap()
    );
    let output = command(dir.path(), &["plan", "wait", "--wait", "0"])
        .output()
        .unwrap();
    assert_eq!(answer(&output)["data"]["state"], "approved");
}

#[test]
fn waiting_ends_with_null_or_with_the_approval() {
    let (Db { mut s, dir }, a, bets) = two(0);
    let plan = draft(&mut s, a, &bets).plan_id;
    let output = command(dir.path(), &["plan", "wait", "--wait", "0"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(answer(&output)["data"], Value::Null);

    let waiting = command(dir.path(), &["plan", "wait", "--wait", "60"])
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    service::approve_plan(&mut s, plan, 1_000_000, "dashboard").unwrap();
    let output = waiting.wait_with_output().unwrap();
    assert_eq!(answer(&output)["data"]["state"], "approved");
}

#[test]
fn the_commands_run_a_plan() {
    let (Db { mut s, dir }, a, bets) = two(1);
    let id = bets[0].to_string();
    let ok = |args: &[&str]| -> Value {
        let output = command(dir.path(), args).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
        answer(&output)["data"].clone()
    };
    assert_eq!(ok(&["plan"]), Value::Null);
    let view = ok(&[
        "plan",
        "create",
        "--campaign",
        &id,
        "--bet",
        "Tours",
        "--budget",
        "10",
    ]);
    assert_eq!(view["campaigns"].as_array().unwrap().len(), 2);
    let plan = view["plan_id"].as_i64().unwrap();
    service::approve_plan(&mut s, plan, 10_000_000, "terminal").unwrap();
    let view = ok(&["plan", "allocate", &id, "4.00", "--reason", "Good leads"]);
    assert_eq!(view["campaigns"][0]["allocated_micro"], 4_000_000);
    let view = ok(&["plan", "step", "2", "doing", "--note", "3 read"]);
    assert_eq!(view["steps"][1]["state"], "doing");
    ok(&["plan", "note", "Few team pages", "--campaign", &id]);
    let list = ok(&["campaign", "companies", &id]);
    let company = list[0]["company_id"].to_string();
    let reason = dir.path().join("reason.txt");
    std::fs::write(&reason, "Sells only to consumers\n").unwrap();
    let checked = ok(&[
        "campaign",
        "check",
        &id,
        &company,
        "no",
        "--reason-file",
        reason.to_str().unwrap(),
    ]);
    assert_eq!(
        (&checked["fit"], &checked["fit_reason"]),
        (&json!(false), &json!("Sells only to consumers"))
    );
    let view = ok(&["plan", "finish", "--summary", "Two leads"]);
    assert_eq!(
        (&view["state"], &view["summary"]),
        (&json!("finished"), &json!("Two leads"))
    );

    let text = Command::new(env!("CARGO_BIN_EXE_pipeline"))
        .args(["plan", "show"])
        .env("PIPELINE_HOME", dir.path())
        .output()
        .unwrap();
    let text = String::from_utf8(text.stdout).unwrap();
    for part in [
        "Plan 1: finished",
        "$10.00",
        "2. Check the companies (doing): 3 read",
        "Good leads",
        "Two leads",
    ] {
        assert!(text.contains(part), "{part} is missing:\n{text}");
    }
    draft(&mut s, a, &bets);
    assert_eq!(ok(&["plan", "stop"])["state"], "stopped");
}

#[test]
fn a_deleted_person_is_not_named_in_a_plan() {
    let (Db { mut s, dir: _dir }, a, [bet, _]) = two(0);
    let ines = lead(
        &mut s,
        a,
        bet,
        verified("Ines Fabre", "alder.example", "ines@alder.example"),
    );
    let company = companies(&mut s, bet)[0].company_id;
    service::set_company_fit(&mut s, bet, company, true, "INES FABRE runs orders").unwrap();
    let plan = draft(&mut s, a, &[bet]).plan_id;
    service::approve_plan(&mut s, plan, 1_000_000, "dashboard").unwrap();
    service::allocate(&mut s, bet, 600_000, "Ines Fabre fits").unwrap();
    service::plan_step(&mut s, plan, 3, StepState::Done, "Found Ines Fabre").unwrap();
    service::finish_plan(&mut s, plan, "Write to ines@alder.example").unwrap();
    service::delete_person(&mut s, ines.person).unwrap();
    let all = format!("{:?}", dump(s.read())).to_lowercase();
    assert!(
        !all.contains("ines fabre") && !all.contains("ines@alder"),
        "{all}"
    );
    let view = service::plan(&mut s, a).unwrap().unwrap();
    assert_eq!(view.steps[2].state, StepState::Done);
}

#[test]
fn today_lists_everyone_ready_and_suggests_how_many() {
    let (Db { mut s, dir: _dir }, a, [bet, _]) = two(0);
    let other = profile(&mut s, "B");
    let theirs = running_bet(&mut s, other, "Orders", 1);
    let mut ids = Vec::new();
    for n in 0..7 {
        let domain = format!("company{n}.example");
        let new = verified(
            &format!("Person {n}"),
            &domain,
            &format!("person{n}@{domain}"),
        );
        let ids_n = lead(&mut s, a, bet, new.clone());
        make_ready(&mut s, ids_n.lead).unwrap();
        ids.push(ids_n.lead);
        if n == 1 {
            let copy = lead(&mut s, other, theirs, new);
            make_ready(&mut s, copy.lead).unwrap();
        }
    }
    let view = service::today(&mut s, a, TODAY).unwrap();
    assert_eq!((view.first_messages.len(), view.suggested_today), (7, 4));
    let [first, second] = [0, 1].map(|n| &view.first_messages[n]);
    assert_eq!(first.why_person, "Opened a second site");
    assert_eq!(first.domain.as_deref(), Some("company0.example"));
    assert_eq!(first.source_label, "Company team page");
    assert_eq!(
        (first.warning.is_none(), second.warning.is_some()),
        (true, true)
    );
    assert!(
        first
            .message
            .as_ref()
            .unwrap()
            .footer
            .iter()
            .any(|line| line == "I found your details on Company team page.")
    );

    for (n, lead) in ids.iter().take(5).enumerate() {
        service::mark_sent(&mut s, *lead, TODAY).unwrap();
        let left = service::today(&mut s, a, TODAY).unwrap().suggested_today;
        assert_eq!(left as usize, 3usize.saturating_sub(n));
    }
    let tomorrow = TODAY.tomorrow().unwrap();
    assert_eq!(
        service::today(&mut s, a, tomorrow).unwrap().suggested_today,
        4
    );
}

/// The text of every cell, row by row, and the names of the sheets.
fn cells(bytes: Vec<u8>) -> (String, String) {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut read = |name: &str| {
        let mut text = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        text
    };
    let sheet = read("xl/worksheets/sheet1.xml");
    assert!(
        !sheet.contains("<f>") && !sheet.contains("<f "),
        "a formula cell"
    );
    (read("xl/workbook.xml"), read("xl/sharedStrings.xml"))
}

#[test]
fn one_page_can_be_exported_without_formulas_or_blocked_addresses() {
    let Db { mut s, dir: _dir } = db();
    demo::load(&mut s, crate::today()).unwrap();
    let bet = count(&s, "SELECT min(id) FROM campaigns WHERE state='running'");
    let new = verified("=1+1", "formula.example", "sam@formula.example");
    let sam = lead(&mut s, 1, bet, new);
    make_ready(&mut s, sam.lead).unwrap();
    let gone = lead(
        &mut s,
        1,
        bet,
        verified("Lena Moss", "gone.example", "lena@gone.example"),
    );
    service::opt_out(&mut s, gone.person, crate::today()).unwrap();

    let (book, text) = cells(sales_pipeline::export::workbook(&mut s, 1, Scope::Today).unwrap());
    assert!(book.contains("name=\"Today\"") && !book.contains("Contacts"));
    for part in [
        "=1+1",
        "sam@formula.example",
        "First message",
        "Follow-up",
        "Reply",
        "Lines to add",
        "I found your details on",
    ] {
        assert!(text.contains(part), "{part}");
    }
    let (book, text) = cells(sales_pipeline::export::workbook(&mut s, 1, Scope::Pipeline).unwrap());
    assert!(book.contains("name=\"Pipeline\"") && !book.contains("Contacts"));
    for card in service::board(&mut s, 1).unwrap().cards {
        assert!(
            text.contains(&card.name.replace('\'', "&apos;")) || text.contains(&card.name),
            "{}",
            card.name
        );
    }
    for part in [
        "=1+1",
        "Next step or what is missing",
        "Email check",
        "Lena Moss",
    ] {
        assert!(text.contains(part), "{part}");
    }
    assert!(!text.contains("lena@gone.example"));
}

#[test]
fn a_plan_does_not_buy_an_email_for_someone_nobody_judged() {
    let (Db { mut s, dir: _dir }, a, bets) = two(1);
    let ids = lead(
        &mut s,
        a,
        bets[0],
        person("Ines Fabre", Some("alder.example"), vec![]),
    );
    s.write(|tx| {
        let mut row = sales_pipeline::store::leads::lead(tx, ids.lead)?.unwrap();
        row.fit = Fit::Maybe;
        row.fit_reason = String::new();
        sales_pipeline::store::leads::update_lead(tx, &row)
    })
    .unwrap();
    let plan = draft(&mut s, a, &bets).plan_id;
    service::approve_plan(&mut s, plan, 10_000_000, "dashboard").unwrap();
    let fake = Fake::charging(1);
    let report = run(&mut s, &fake, "emails", bets[0], 5).unwrap();
    // The other person in this campaign was judged.
    assert_eq!((fake.calls(), report.skipped), (1, 1));
    service::set_fit(&mut s, ids.lead, Fit::Maybe, "Runs the order desk", "", "").unwrap();
    run(&mut s, &fake, "emails", bets[0], 5).unwrap();
    assert_eq!(fake.calls(), 2);
}

#[test]
fn a_subject_stays_when_only_the_text_changes() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ids = lead(
        &mut s,
        a,
        bet,
        verified("Ines Fabre", "alder.example", "ines@alder.example"),
    );
    let subject = |view: LeadView| view.message.unwrap().subject;
    let view = service::save_message_with(&mut s, ids.lead, Some(" Order\nentry "), "Hi Ines", "")
        .unwrap();
    assert_eq!(subject(view), "Order entry");
    let view = service::save_message(&mut s, ids.lead, "Hello Ines", "").unwrap();
    assert_eq!(subject(view), "Order entry");
    service::mark_sent(&mut s, ids.lead, TODAY).unwrap();
    service::undo(&mut s, a).unwrap();
    let view = service::lead(&mut s, ids.lead, TODAY).unwrap();
    assert_eq!(subject(view), "Order entry");
}

#[test]
fn a_company_fact_is_saved_once_and_unknown_keys_are_refused() {
    let (Db { mut s, dir }, a, bets) = two(1);
    lead(
        &mut s,
        a,
        bets[0],
        person("Ines Fabre", Some("alder.example"), vec![]),
    );
    let company = service::campaign_companies(&mut s, bets[0]).unwrap()[0].company_id;
    let path = dir.path().join("fact.json");
    let save = |text: &str| {
        std::fs::write(&path, text).unwrap();
        let (bet, company) = (bets[0].to_string(), company.to_string());
        let file = path.to_str().unwrap();
        command(
            dir.path(),
            &["campaign", "fact", &bet, &company, "--file", file],
        )
        .output()
        .unwrap()
        .status
        .success()
    };
    let good = r#"{"fact":"Opened a depot","label":"News","url":"https://alder.example/news","dated_on":"2027-01-04"}"#;
    assert!(save(good) && save(good));
    assert_eq!(
        sales_pipeline::store::contacts::signals(s.read(), company)
            .unwrap()
            .len(),
        1
    );
    assert!(!save(&good.replace("\"fact\"", "\"facts\"")));
}
