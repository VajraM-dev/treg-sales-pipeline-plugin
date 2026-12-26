//! Paid lookups: no budget means no call, nothing is paid for twice, and unknown is not free.

mod common;

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use common::*;
use jiff::civil::Date;
use rusqlite::Connection;
use sales_pipeline::model::*;
use sales_pipeline::recipes::{RunReport, run_from};
use sales_pipeline::treg::{Method, Price, Reply, Treg, TregCommand};
use sales_pipeline::{service, store::Store};
use serde_json::{Value, json};
use tempfile::TempDir;

const RECIPES: &str = r#"{"recipes":[
  {"id":"emails","title":"Find emails","steps":[
    {"id":"find","endpoint":"treg.people.email.find","for_each":"person","max_calls":1,"rows":1,"max_usd":"0.10",
     "body":{"full_name":"{person.name}","domain":"{company.domain}"},
     "save":"email","map":{"email":"/output/email"}}]},
  {"id":"checks","title":"Check emails","steps":[
    {"id":"verify","endpoint":"treg.people.email.verify","for_each":"person","max_calls":1,"rows":1,"max_usd":"0.10",
     "body":{"email":"{person.email}"},
     "save":"email_check","map":{"result":"/output/status"}}]},
  {"id":"companies","title":"Find companies","steps":[
    {"id":"search","endpoint":"treg.companies.search","for_each":"bet","max_calls":1,"rows":5,"max_usd":"0.10",
     "body":{"q":"{bet.buyer}","limit":5},
     "save":"company","list":"/output/companies","map":{"name":"/name","domain":"/domain"}}]},
  {"id":"people","title":"Find people","steps":[
    {"id":"search","endpoint":"treg.people.search","for_each":"company","max_calls":1,"rows":5,"max_usd":"0.10",
     "body":{"company_domain":"{company.domain}","limit":5},
     "save":"person","list":"/output/people",
     "map":{"name":"/full_name","role":"/title","url":"/linkedin_url"}}]}]}"#;

/// The `max_usd` of every step above.
const CAP: i64 = 100_000;

/// A private copy of the fake `treg`, alone in a folder that serves as PATH.
struct Fake {
    dir: TempDir,
    treg: TregCommand,
}

impl Fake {
    fn new(config: Value) -> Fake {
        let dir = temp();
        place_treg(dir.path());
        std::fs::write(dir.path().join("fake.json"), config.to_string()).unwrap();
        let mut treg = TregCommand::find(dir.path().as_os_str()).unwrap();
        treg.timeout = Duration::from_secs(3);
        Fake { dir, treg }
    }

    /// One rule for every call.
    fn doing(steps: &[&str], output: Value, charged: i64) -> Fake {
        Fake::new(json!({"calls": [{"if": "", "do": steps, "output": output, "charged": charged}]}))
    }

    /// Every time the program was started.
    fn log(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir.path().join("log.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn calls(&self) -> Vec<Value> {
        let mut log = self.log();
        log.retain(|l| l["args"].as_array().unwrap().contains(&json!("call")));
        log
    }
}

fn treg_name() -> String {
    format!("treg{}", std::env::consts::EXE_SUFFIX)
}

/// A link, because a freshly copied program can be briefly "busy" on Linux.
fn place_treg(folder: &std::path::Path) {
    let from = env!("CARGO_BIN_EXE_fake_treg");
    let to = folder.join(treg_name());
    if std::fs::hard_link(from, &to).is_err() {
        std::fs::copy(from, &to).unwrap();
    }
}

/// Real calls to the fake program, priced at the step's ceiling without starting it.
struct Priced<'a>(&'a Fake);

impl Treg for Priced<'_> {
    fn call(
        &self,
        method: Method,
        endpoint: &str,
        body: &Value,
        cap: i64,
        key: &str,
    ) -> sales_pipeline::Result<Reply> {
        self.0.treg.call(method, endpoint, body, cap, key)
    }
    fn price(&self, _: &str, _: u32, ceiling: i64) -> sales_pipeline::Result<Price> {
        Ok(Price {
            likely_micro: ceiling,
            max_micro: ceiling,
            free_left: None,
        })
    }
    fn check(&self) -> sales_pipeline::Result<String> {
        Ok("treg 0.0.0".into())
    }
}

/// The real date, because a held lookup may be retried for 24 hours.
fn today() -> Date {
    jiff::ZonedDateTime::now().date()
}

/// A running bet with people who have no email address yet, each at their own company.
fn people(s: &mut Store, budget_micro: i64, names: &[&str]) -> i64 {
    let profile = profile(s, "A");
    let bet = running_bet(s, profile, "Orders", budget_micro);
    for (i, name) in names.iter().enumerate() {
        let domain = format!("company{i}.example");
        lead(s, profile, bet, person(name, Some(&domain), vec![]));
    }
    bet
}

fn run(s: &mut Store, t: &dyn Treg, recipe: &str, bet: i64) -> sales_pipeline::Result<RunReport> {
    run_from(RECIPES, s, t, recipe, bet, 5, today())
}

fn found() -> Value {
    json!({"email": "found@company0.example"})
}

#[derive(Debug, PartialEq)]
struct Saved {
    state: LookupState,
    charged: Option<i64>,
    key: String,
}

fn lookups(s: &Store) -> Vec<Saved> {
    s.read()
        .prepare("SELECT state, charged_micro, idem_key FROM lookups ORDER BY id")
        .unwrap()
        .query_map([], |r| {
            Ok(Saved {
                state: r.get(0)?,
                charged: r.get(1)?,
                key: r.get(2)?,
            })
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn emails(s: &Store) -> i64 {
    count(s, "SELECT count(*) FROM routes WHERE kind='email'")
}

#[test]
fn no_budget_means_no_call() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = suggested_bet(&mut s, a, "Orders");
    lead(
        &mut s,
        a,
        bet,
        person("Owen Achterberg", Some("kestrelfoods.example"), vec![]),
    );
    // The services never start a bet without a budget, so this checks the second barrier.
    s.write(|tx| {
        tx.execute("UPDATE campaigns SET state='running'", [])?;
        Ok(())
    })
    .unwrap();
    let fake = Fake::doing(&["success"], found(), 4_000);
    let error = run(&mut s, &Priced(&fake), "emails", bet).unwrap_err();
    assert_eq!(error.code, "budget_missing");
    assert_eq!(fake.log(), Vec::<Value>::new());
}

#[test]
fn a_bet_that_is_not_running_makes_no_call() {
    for state in [CampaignState::Suggested, CampaignState::Stopped] {
        for budget in [false, true] {
            let Db { mut s, dir: _dir } = db();
            let a = profile(&mut s, "A");
            let bet = suggested_bet(&mut s, a, "Orders");
            let owen = person("Owen Achterberg", Some("kestrelfoods.example"), vec![]);
            lead(&mut s, a, bet, owen);
            if budget {
                service::approve_budget(&mut s, bet, 1_000_000, "dashboard").unwrap();
            }
            service::set_bet_state(&mut s, bet, state).unwrap();
            let fake = Fake::doing(&["success"], found(), 4_000);
            let error = run(&mut s, &Priced(&fake), "emails", bet).unwrap_err();
            assert_eq!(
                (error.code, error.message.as_str()),
                ("usage", "Start the campaign first."),
                "{state:?}, budget: {budget}"
            );
            assert_eq!(fake.log(), Vec::<Value>::new());
            assert_eq!(lookups(&s), vec![]);
        }
    }
}

#[test]
fn a_cap_one_millionth_over_the_budget_is_refused() {
    let fake = Fake::doing(&["success"], found(), 4_000);
    let mut short = db();
    let bet = people(&mut short.s, CAP - 1, &["Owen Achterberg"]);
    let error = run(&mut short.s, &Priced(&fake), "emails", bet).unwrap_err();
    assert_eq!(error.code, "budget_exceeded");
    assert_eq!(fake.log(), Vec::<Value>::new());
    assert_eq!(lookups(&short.s), vec![]);

    let mut exact = db();
    let bet = people(&mut exact.s, CAP, &["Owen Achterberg"]);
    let report = run(&mut exact.s, &Priced(&fake), "emails", bet).unwrap();
    assert_eq!((report.saved, report.charged_micro), (1, 4_000));
    assert_eq!(fake.calls().len(), 1);
    assert_eq!(emails(&exact.s), 1);
}

#[test]
fn a_run_stops_when_the_next_cap_would_pass_the_budget() {
    let Db { mut s, dir: _dir } = db();
    let names = ["Owen Achterberg", "Ines Fabre", "Tom Okafor"];
    let bet = people(&mut s, 2 * CAP + CAP / 2, &names);
    let fake = Fake::doing(&["success"], found(), CAP);
    let _ = run(&mut s, &Priced(&fake), "emails", bet);
    assert_eq!(fake.calls().len(), 2);
    assert_eq!(count(&s, "SELECT sum(charged_micro) FROM lookups"), 2 * CAP);
}

#[test]
fn a_run_that_uses_up_the_budget_keeps_and_reports_what_it_saved() {
    let Db { mut s, dir: _dir } = db();
    let names = ["Owen Achterberg", "Ines Fabre", "Tom Okafor", "Lena Moss"];
    let bet = people(&mut s, 3 * CAP + CAP / 2, &names);
    let fake = Fake::doing(&["success"], found(), CAP);
    let error = run(&mut s, &Priced(&fake), "emails", bet).unwrap_err();
    assert_eq!(error.code, "budget_exceeded");
    assert_eq!(fake.calls().len(), 3);
    assert_eq!(emails(&s), 3);
    let saved = lookups(&s);
    assert_eq!(saved.len(), 3);
    for lookup in saved {
        assert_eq!(
            (lookup.state, lookup.charged),
            (LookupState::Done, Some(CAP))
        );
    }
    // $0.30 charged and 3 saved.
    let text = error.message;
    assert!(text.contains("$0.3"), "{text}");
    let rest = text.replace("$0.30", "").replace("$0.3", "");
    assert!(rest.contains('3'), "{text}");
}

#[test]
fn undo_passes_over_what_research_found() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let owen = person("Owen Achterberg", Some("company0.example"), vec![]);
    let owen = lead(&mut s, a, bet, owen).lead;
    let before = table(s.read(), "leads");
    service::skip(&mut s, owen, TODAY).unwrap();
    let output = json!({"people": [
        {"full_name": "Lena Moss", "title": "Buyer", "linkedin_url": "https://profiles.example/lena"},
    ]});
    let fake = Fake::doing(&["success"], output, 4_000);
    assert_eq!(run(&mut s, &Priced(&fake), "people", bet).unwrap().saved, 1);

    let text = service::undo(&mut s, a).unwrap();
    assert!(text.ends_with(": Owen Achterberg"), "{text}");
    let after = table(s.read(), "leads");
    assert_eq!(after.len(), 2, "the new lead stays");
    assert!(after.contains(&before[0]));
}

#[test]
fn a_timeout_and_retry_use_one_key_and_one_charge() {
    let Db { mut s, dir: _dir } = db();
    let bet = people(&mut s, 1_000_000, &["Owen Achterberg"]);
    let fake = Fake::doing(&["timeout", "success"], found(), 4_000);
    // The runner may retry within one run or in the next one.
    for _ in 0..2 {
        run(&mut s, &Priced(&fake), "emails", bet).unwrap();
    }
    let calls = fake.calls();
    assert_eq!(calls.len(), 2);
    assert!(calls[0]["key"].as_str().is_some_and(|k| !k.is_empty()));
    assert_eq!(calls[0]["key"], calls[1]["key"]);
    assert_eq!(calls[0]["stdin"], calls[1]["stdin"]);
    let saved = lookups(&s);
    assert_eq!(saved.len(), 1);
    assert_eq!(
        (saved[0].state, saved[0].charged),
        (LookupState::Done, Some(4_000))
    );
    assert_eq!(emails(&s), 1);

    run(&mut s, &Priced(&fake), "emails", bet).unwrap();
    assert_eq!(
        fake.calls().len(),
        2,
        "a finished lookup was paid for again"
    );
}

/// Notes what was saved before the call, then stops the way a crash would.
struct Crash<'a> {
    db: PathBuf,
    key: &'a RefCell<String>,
    pending: &'a Cell<i64>,
}

impl Treg for Crash<'_> {
    fn call(
        &self,
        _: Method,
        _: &str,
        _: &Value,
        _: i64,
        key: &str,
    ) -> sales_pipeline::Result<Reply> {
        let other = Connection::open(&self.db).unwrap();
        let sql = "SELECT count(*) FROM lookups WHERE state='pending' AND idem_key=?1";
        self.pending
            .set(other.query_row(sql, [key], |r| r.get(0)).unwrap());
        self.key.replace(key.into());
        panic!("simulated crash");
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

#[test]
fn a_crash_after_saving_the_intent_reuses_the_key() {
    let Db { mut s, dir } = db();
    let bet = people(&mut s, 1_000_000, &["Owen Achterberg"]);
    let (key, pending) = (RefCell::new(String::new()), Cell::new(0));
    let crash = Crash {
        db: dir.path().join("pipeline.db"),
        key: &key,
        pending: &pending,
    };
    let stopped = catch_unwind(AssertUnwindSafe(|| run(&mut s, &crash, "emails", bet)));
    assert!(stopped.is_err());
    assert_eq!(
        pending.get(),
        1,
        "the intent must be committed before the call"
    );
    drop(s);

    let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
    let fake = Fake::doing(&["success"], found(), 4_000);
    run(&mut s, &Priced(&fake), "emails", bet).unwrap();
    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["key"].as_str().unwrap(), key.borrow().as_str());
    let saved = lookups(&s);
    assert_eq!(saved.len(), 1);
    assert_eq!(
        (saved[0].state, saved[0].charged),
        (LookupState::Done, Some(4_000))
    );
}

#[test]
fn a_held_lookup_does_not_stop_the_others() {
    let Db { mut s, dir: _dir } = db();
    let bet = people(
        &mut s,
        1_000_000,
        &["Owen Achterberg", "Slow Sample", "Ines Fabre"],
    );
    let fake = Fake::new(json!({"calls": [
        {"if": "Slow Sample", "do": ["timeout"], "output": found(), "charged": 4_000},
        {"if": "", "do": ["success"], "output": found(), "charged": 4_000},
    ]}));
    let report = run(&mut s, &Priced(&fake), "emails", bet).unwrap();
    assert_eq!(
        (report.saved, report.held, report.charged_micro),
        (2, 1, 8_000)
    );
    assert_eq!(emails(&s), 2);
    let held: Vec<_> = lookups(&s)
        .into_iter()
        .filter(|l| l.state == LookupState::Held)
        .collect();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].charged, None);

    // After 24 hours a person must look at it.
    let calls = fake.calls().len();
    s.write(|tx| {
        tx.execute("UPDATE lookups SET at='2026-01-01T00:00:00Z'", [])?;
        Ok(())
    })
    .unwrap();
    let _ = run(&mut s, &Priced(&fake), "emails", bet);
    assert_eq!(fake.calls().len(), calls);
    assert!(lookups(&s).contains(&held[0]));
}

#[test]
fn a_missing_charge_is_held_and_not_free() {
    let Db { mut s, dir: _dir } = db();
    // Room for one cap, and for a second only if the first counted as free.
    let bet = people(&mut s, 2 * CAP - 1, &["Owen Achterberg", "Ines Fabre"]);
    let fake = Fake::doing(&["missing_charge"], found(), 0);
    let _ = run(&mut s, &Priced(&fake), "emails", bet);
    assert_eq!(fake.calls().len(), 1);
    let saved = lookups(&s);
    assert_eq!(saved.len(), 1);
    assert_eq!(
        (saved[0].state, saved[0].charged),
        (LookupState::Held, None)
    );
}

#[test]
fn a_broken_answer_may_have_been_charged() {
    for step in ["malformed", "crash"] {
        let Db { mut s, dir: _dir } = db();
        let bet = people(&mut s, 1_000_000, &["Owen Achterberg"]);
        let fake = Fake::doing(&[step], found(), 4_000);
        let _ = run(&mut s, &Priced(&fake), "emails", bet);
        let saved = lookups(&s);
        assert_eq!(saved.len(), 1, "{step}");
        assert_eq!(
            (saved[0].state, saved[0].charged),
            (LookupState::Held, None),
            "{step}"
        );
        assert_eq!(emails(&s), 0, "{step}");
        let _ = run(&mut s, &Priced(&fake), "emails", bet);
        for call in fake.calls() {
            assert_eq!(call["key"], json!(saved[0].key), "{step}");
        }
    }
}

#[test]
fn a_not_found_answer_is_not_held_although_treg_exits_with_an_error() {
    let Db { mut s, dir: _dir } = db();
    let bet = people(&mut s, CAP, &["Owen Achterberg"]);
    let fake = Fake::doing(&["not_found"], found(), 0);
    let report = run(&mut s, &Priced(&fake), "emails", bet).unwrap();
    assert_eq!((report.saved, report.held, report.charged_micro), (0, 0, 0));
    let saved = lookups(&s);
    assert_eq!(
        (saved[0].state, saved[0].charged),
        (LookupState::Failed, Some(0))
    );
}

#[test]
fn an_empty_answer_is_recorded_and_not_asked_again() {
    let Db { mut s, dir: _dir } = db();
    let bet = people(&mut s, 1_000_000, &["Owen Achterberg"]);
    let fake = Fake::doing(&["empty"], found(), 0);
    let report = run(&mut s, &Priced(&fake), "emails", bet).unwrap();
    assert_eq!((report.saved, report.empty), (0, 1));
    let saved = lookups(&s);
    assert_eq!(
        (saved[0].state, saved[0].charged),
        (LookupState::Empty, Some(0))
    );
    assert_eq!(emails(&s), 0);
    run(&mut s, &Priced(&fake), "emails", bet).unwrap();
    assert_eq!(fake.calls().len(), 1);
}

#[test]
fn only_valid_counts_as_verified() {
    for (answer, expected) in [
        ("catch_all", CheckResult::CatchAll),
        ("valid", CheckResult::Valid),
    ] {
        let Db { mut s, dir: _dir } = db();
        let a = profile(&mut s, "A");
        let bet = running_bet(&mut s, a, "Orders", 1_000_000);
        let address = "owen@kestrelfoods.example";
        let routes = vec![route(address, CheckResult::Unchecked)];
        let owen = person("Owen Achterberg", Some("kestrelfoods.example"), routes);
        let owen = lead(&mut s, a, bet, owen);
        // A provider may say `valid` and `catch_all` in one answer.
        let output = json!({"status": answer, "valid": true});
        let fake = Fake::doing(&["success"], output, 750);
        run(&mut s, &Priced(&fake), "checks", bet).unwrap();
        assert!(fake.calls()[0]["stdin"].as_str().unwrap().contains(address));

        let view = service::contact(&mut s, owen.person).unwrap();
        assert_eq!(view.routes[0].result, expected);
        let ready = make_ready(&mut s, owen.lead);
        if expected == CheckResult::Valid {
            assert_eq!(ready.unwrap().status, Status::Ready);
        } else {
            assert_eq!(ready.unwrap_err().code, "not_ready");
        }
    }
}

#[test]
fn nothing_is_spent_on_a_company_that_opted_out() {
    let Db { mut s, dir: _dir } = db();
    let bet = people(&mut s, 1_000_000, &["Owen Achterberg"]);
    let b = profile(&mut s, "B");
    let colleague = verified("Ines Fabre", "company0.example", "ines@company0.example");
    let ines = service::add_contact(&mut s, b, colleague).unwrap();
    service::opt_out(&mut s, ines.row.person_id, TODAY).unwrap();
    let fake = Fake::doing(&["success"], found(), 4_000);
    let _ = run(&mut s, &Priced(&fake), "emails", bet);
    assert_eq!(fake.log(), Vec::<Value>::new());
}

#[test]
fn a_call_passes_its_cap_key_and_body() {
    let fake = Fake::doing(&["success", "missing_charge"], found(), 4_000);
    let body =
        json!({"full_name": "O'Neil \"$(whoami)\" & %PATH%", "domain": "kestrelfoods.example"});
    let call = || {
        fake.treg
            .call(
                Method::Post,
                "treg.people.email.find",
                &body,
                250_000,
                "key-1",
            )
            .unwrap()
    };
    let reply = call();
    assert_eq!(reply.result["output"]["email"], "found@company0.example");
    assert_eq!((reply.charged_micro, reply.http_status), (Some(4_000), 200));
    assert_eq!(reply.call_id, "call-0");
    assert_eq!(call().charged_micro, None);

    let log = &fake.calls()[0];
    let args: Vec<&str> = log["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    let after = |word: &str| args[args.iter().position(|a| *a == word).unwrap() + 1];
    assert_eq!(after("call"), "treg.people.email.find");
    assert_eq!(after("--method"), "POST");
    assert_eq!(after("--data"), "@-");
    assert!(args.contains(&"--json"));
    assert_eq!(log["key"], "key-1");
    let cap = args
        .iter()
        .find_map(|a| a.strip_prefix("X-Treg-Route-Max-Cost:"))
        .unwrap();
    assert_eq!(cap.trim().parse::<f64>().unwrap(), 0.25);
    let sent: Value = serde_json::from_str(log["stdin"].as_str().unwrap()).unwrap();
    assert_eq!(sent, body);
}

#[test]
fn a_negative_charge_is_unknown_and_a_timeout_is_held() {
    let fake = Fake::doing(&["success", "timeout"], found(), -1);
    let call = || {
        fake.treg.call(
            Method::Post,
            "treg.people.email.find",
            &json!({}),
            CAP,
            "key-1",
        )
    };
    assert_eq!(call().unwrap().charged_micro, None);
    let start = std::time::Instant::now();
    assert_eq!(call().unwrap_err().code, "lookup_held");
    assert!(start.elapsed() < Duration::from_secs(15));
}

#[test]
fn a_get_step_sends_query_arguments_and_no_body() {
    let Db { mut s, dir: _dir } = db();
    let name = "Owen O'Neil & Sons = \"$(whoami)\" %PATH%";
    let bet = people(&mut s, 1_000_000, &[name]);
    let fake = Fake::doing(&["empty"], found(), 0);
    let get = RECIPES.replace(
        r#""endpoint":"treg.people.email.find","#,
        r#""method":"GET","endpoint":"treg.people.email.find","#,
    );
    assert_ne!(get, RECIPES);
    for recipes in [get.as_str(), RECIPES] {
        run_from(recipes, &mut s, &Priced(&fake), "emails", bet, 5, today()).unwrap();
    }
    let calls = fake.calls();
    assert_eq!(calls.len(), 2);
    let args = calls[0]["args"].as_array().unwrap();
    let at = args.iter().position(|a| a == "--method").unwrap();
    assert_eq!(args[at + 1], "GET");
    assert!(!args.contains(&json!("--data")));
    assert_eq!(calls[0]["stdin"], "");
    let mut query: Vec<&str> = calls[0]["query"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| q.as_str().unwrap())
        .collect();
    query.sort();
    assert_eq!(
        query,
        ["domain=company0.example", &format!("full_name={name}")]
    );
    let capped = |a: &Value| a.as_str().unwrap().starts_with("X-Treg-Route-Max-Cost:");
    assert!(args.iter().any(capped));

    // The same question by POST is a different call, with its own key.
    assert_eq!(calls[1]["query"], json!([]));
    assert!(calls[0]["key"].is_string() && calls[1]["key"].is_string());
    assert_ne!(calls[0]["key"], calls[1]["key"]);
}

#[test]
fn a_get_step_with_a_list_or_object_is_refused_before_any_call() {
    for value in [r#"["{person.name}"]"#, r#"{"is":"{person.name}"}"#] {
        let Db { mut s, dir: _dir } = db();
        let bet = people(&mut s, 1_000_000, &["Owen Achterberg"]);
        let fake = Fake::doing(&["success"], found(), 4_000);
        let recipes = RECIPES
            .replace(
                r#""full_name":"{person.name}""#,
                &format!(r#""full_name":{value}"#),
            )
            .replace(r#""id":"find","#, r#""id":"find","method":"GET","#);
        let error =
            run_from(&recipes, &mut s, &Priced(&fake), "emails", bet, 5, today()).unwrap_err();
        assert_eq!(error.code, "usage");
        assert_eq!(fake.calls(), Vec::<Value>::new());
        assert_eq!(lookups(&s), vec![]);
    }
}

/// A catalog entry with the fields the real one has.
fn catalog(kind: &str, cost: Value) -> Value {
    json!({"endpoint": {"id": "fixture", "kind": kind, "cost": cost}})
}

#[test]
fn a_routed_call_is_capped_by_our_own_ceiling() {
    let varies = json!({"type": "per_success", "value": 0.0, "usd": 0.0, "currency": "USD",
        "per": 1, "unit": "call", "varies": true, "note": "a call is capped at $1"});
    let listed = json!({"type": "per_success", "value": 0.004, "usd": 0.004, "currency": "USD",
        "per": 1, "unit": "call"});
    // A price of 0 that varies is not known, so it must not look free.
    for (cost, likely) in [(varies.clone(), CAP), (listed, 4_000)] {
        let fake = Fake::new(json!({"catalog": catalog("routed", cost)}));
        let price = fake.treg.price("treg.people.search", 5, CAP).unwrap();
        assert_eq!((price.likely_micro, price.max_micro), (likely, CAP));
        assert_eq!(fake.calls().len(), 0);
    }

    let Db { mut s, dir: _dir } = db();
    let bet = people(&mut s, CAP, &["Owen Achterberg"]);
    let fake = Fake::new(json!({
        "catalog": catalog("routed", varies),
        "calls": [{"if": "", "do": ["success"], "output": found(), "charged": 4_000}],
    }));
    let report = run(&mut s, &fake.treg, "emails", bet).unwrap();
    assert_eq!((report.saved, report.charged_micro), (1, 4_000));
    assert_eq!(count(&s, "SELECT cap_micro FROM lookups"), CAP);
    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    let sent = calls[0]["args"].as_array().unwrap().iter().find_map(|a| {
        a.as_str()
            .unwrap()
            .strip_prefix("X-Treg-Route-Max-Cost:")
            .map(|usd| usd.trim().parse::<f64>().unwrap())
    });
    assert_eq!(sent, Some(0.1));
}

#[test]
fn a_direct_price_is_the_worst_case_or_needs_a_person() {
    let rows = json!({"rows": {"param": "body.limit", "default": {"value": 10}, "max": 100}});
    let per_result = json!({"type": "per_result", "value": 1, "usd": 0.001, "currency": "credit",
        "per": 1, "unit": "record", "reserve": rows});
    // 50 reviews are billed together, however few are asked for.
    let block = json!({"type": "per_result", "value": 1.5, "usd": 0.0015, "currency": "credit",
        "per": 50, "unit": "review", "reserve": rows});
    let per_call = json!({"type": "per_call", "value": 2, "usd": 0.04, "currency": "credit",
        "per": 1, "unit": "call"});
    let free = json!({"type": "free", "value": 0, "usd": 0.0, "currency": "USD", "unit": "call"});
    for (cost, worst) in [
        (per_result, 5_000),
        (block, 75_000),
        (per_call, 40_000),
        (free, 0),
    ] {
        let fake = Fake::new(json!({"catalog": catalog("data", cost)}));
        let price = |ceiling| fake.treg.price("fixture", 5, ceiling);
        assert_eq!(price(worst.max(1)).unwrap().max_micro, worst);
        assert_eq!(price(CAP).unwrap().max_micro, worst, "not our ceiling");
        if worst > 0 {
            assert_eq!(price(worst - 1).unwrap_err().code, "needs_person");
        }
    }
    for unknown in [
        json!({"type": "per_success", "value": null, "currency": "credit", "per": 1, "unit": "page"}),
        json!({"type": "per_success", "value": 0, "usd": 0.0, "per": 1, "unit": "call", "varies": true}),
        // Nothing limits how many rows it returns.
        json!({"type": "per_result", "value": 0.003, "usd": 0.003, "unit": "record"}),
        Value::Null,
    ] {
        let fake = Fake::new(json!({"catalog": catalog("data", unknown.clone())}));
        let error = fake.treg.price("fixture", 5, CAP).unwrap_err();
        assert_eq!(error.code, "needs_person", "{unknown}");
    }
}

#[test]
fn a_direct_call_over_our_ceiling_is_never_made() {
    let Db { mut s, dir: _dir } = db();
    let bet = people(&mut s, 1_000_000, &["Owen Achterberg"]);
    let cost = json!({"type": "per_call", "value": 0.100001, "usd": 0.100001, "currency": "USD",
        "per": 1, "unit": "call"});
    let fake = Fake::new(json!({
        "catalog": catalog("data", cost),
        "calls": [{"if": "", "do": ["success"], "output": found(), "charged": 4_000}],
    }));
    let error = run(&mut s, &fake.treg, "emails", bet).unwrap_err();
    assert_eq!(error.code, "needs_person");
    // Reading the price starts the program, but no paid call may.
    assert_eq!(fake.calls(), Vec::<Value>::new());
    assert_eq!(lookups(&s), vec![]);
}

#[test]
fn a_company_step_covers_only_this_bets_companies() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let first = running_bet(&mut s, a, "Orders", 1_000_000);
    let second = running_bet(&mut s, a, "Invoices", 1_000_000);
    let at = |name: &str, domain: &str| person(name, Some(domain), vec![]);
    lead(&mut s, a, first, at("Owen Achterberg", "company0.example"));
    lead(&mut s, a, second, at("Ines Fabre", "company1.example"));
    let gone = lead(&mut s, a, first, at("Noel Quist", "company2.example"));
    service::opt_out(&mut s, gone.person, TODAY).unwrap();
    // In Contacts, but in no bet.
    service::add_contact(&mut s, a, at("Tom Okafor", "company3.example")).unwrap();

    let fake = Fake::new(json!({"calls": [
        {"if": "Head of operations", "do": ["success"], "charged": 4_000, "output": {"companies": [
            {"name": "Company One", "domain": "company1.example"},
            {"name": "Company Nine", "domain": "company9.example"},
        ]}},
        {"if": "", "do": ["success"], "charged": 4_000, "output": {"people": [
            {"full_name": "Lena Moss", "title": "Buyer", "linkedin_url": "https://profiles.example/lena"},
        ]}},
    ]}));
    let asked = |s: &mut Store, bet: i64| {
        let before = fake.calls().len();
        run(s, &Priced(&fake), "people", bet).unwrap();
        let mut domains: Vec<String> = fake.calls()[before..]
            .iter()
            .map(|c| {
                let body: Value = serde_json::from_str(c["stdin"].as_str().unwrap()).unwrap();
                body["company_domain"].as_str().unwrap().to_owned()
            })
            .collect();
        domains.sort();
        domains
    };
    assert_eq!(asked(&mut s, first), ["company0.example"]);
    let leads = "SELECT count(*) FROM leads l JOIN people p ON p.id=l.person_id
        WHERE p.name='Lena Moss' AND l.status='not_ready' AND l.fit='maybe'";
    assert_eq!(count(&s, leads), 1);

    // Found for the first bet: one is new, and one was known only from the second bet.
    run(&mut s, &Priced(&fake), "companies", first).unwrap();
    assert_eq!(count(&s, "SELECT count(*) FROM companies"), 5);
    assert_eq!(
        asked(&mut s, first),
        ["company1.example", "company9.example"]
    );
    assert_eq!(asked(&mut s, second), ["company1.example"]);
}

#[test]
fn treg_in_the_current_folder_is_not_used() {
    let name = "treg_in_the_current_folder_is_not_used";
    // The current folder belongs to the whole process, so the check runs in a second one.
    if std::env::var_os("GUARD_CHILD").is_none() {
        let dir = temp();
        std::fs::create_dir(dir.path().join("bin")).unwrap();
        place_treg(dir.path());
        place_treg(&dir.path().join("bin"));
        let status = Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--nocapture"])
            .current_dir(dir.path())
            .env("GUARD_CHILD", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let here = std::env::current_dir().unwrap();
    assert!(here.join(treg_name()).is_file());
    for path in ["", ".", "bin"] {
        let error = TregCommand::find(OsStr::new(path)).err().expect(path);
        assert_eq!(error.code, "treg_missing", "{path:?}");
    }
    // Relative folders are passed over, not fatal.
    let bin = here.join("bin");
    let path = std::env::join_paths([PathBuf::from("."), bin.clone()]).unwrap();
    assert_eq!(
        TregCommand::find(&path).unwrap().program,
        bin.join(treg_name())
    );
}
