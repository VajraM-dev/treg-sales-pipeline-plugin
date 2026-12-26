//! How long the pages take with a lot of data. Run it with:
//! cargo test --release --test speed -- --ignored --nocapture

mod common;

use std::time::{Duration, Instant};

use common::*;
use rusqlite::params;
use sales_pipeline::model::{ContactFilter, NewPlan, Status};
use sales_pipeline::{service, store::suppression};

const PEOPLE: i64 = 5_000;
const EVENTS: i64 = 20_000;

#[test]
#[ignore = "slow, and its limit is for a release build"]
fn every_page_answers_quickly_with_5000_contacts() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    s.write(|tx| {
        for id in 1..=PEOPLE {
            let domain = format!("company{id}.example");
            tx.execute(
                "INSERT INTO companies(id,profile_id,name,domain) VALUES(?1,?2,?3,?4)",
                params![id, a, format!("Company {id}"), domain],
            )?;
            tx.execute(
                "INSERT INTO people(id,profile_id,company_id,name,country,source_label,source_url,found_on)
                 VALUES(?1,?2,?1,?3,'Ireland','Team page','https://directory.example/people','2027-01-08')",
                params![id, a, format!("Person {id}")],
            )?;
            tx.execute(
                "INSERT INTO routes(person_id,kind,value,result,checked_on,consent_source,consent_on)
                 VALUES(?1,'email',?2,'valid','2027-01-08','Asked us to write','2027-01-08')",
                params![id, format!("person{id}@{domain}")],
            )?;
            tx.execute(
                "INSERT INTO signals(company_id,fact,label,url,dated_on,checked_on)
                 VALUES(?1,'Hiring two clerks.','Careers',?2,'2027-01-05','2027-01-06')",
                params![id, format!("https://{domain}/jobs")],
            )?;
            let status = [
                Status::NotReady, Status::Ready, Status::Waiting, Status::NotReady, Status::Closed,
            ][(id % 5) as usize];
            let sent = i64::from(matches!(status, Status::Waiting | Status::Closed));
            tx.execute(
                "INSERT INTO leads(id,campaign_id,person_id,status,status_since,fit,fit_reason,due_on,sent_count)
                 VALUES(?1,?2,?1,?3,'2027-01-08','yes','Opened a second site',?4,?5)",
                params![id, bet, status, (id % 50 == 2).then_some(TODAY), sent],
            )?;
            tx.execute(
                "INSERT INTO messages(lead_id,kind,body,created_at,sent_at,sent_body)
                 VALUES(?1,'first','Hi, a question.','2027-01-08T09:00:00Z',?2,?2)",
                params![id, (sent == 1).then_some("2027-01-08T09:00:00Z")],
            )?;
            if id % 25 == 0 {
                suppression::add(tx, &format!("company{id}.example"), "optout")?;
            }
        }
        for n in 0..EVENTS {
            let id = n % PEOPLE + 1;
            let kind = ["found", "checked", "sent", "reply"][(n / PEOPLE) as usize];
            tx.execute(
                "INSERT INTO events(profile_id,person_id,lead_id,kind,text,at)
                 VALUES(?1,?2,?2,?3,'Some words.','2027-01-11T09:00:00Z')",
                params![a, id, kind],
            )?;
        }
        Ok(())
    })
    .unwrap();

    let mut times = Vec::new();
    let mut time = |name: &str, work: &mut dyn FnMut()| {
        let start = Instant::now();
        work();
        times.push((name.to_string(), start.elapsed()));
    };
    time("board", &mut || {
        assert_eq!(service::board(&mut s, a).unwrap().cards.len(), 5_000);
    });
    time("contacts", &mut || {
        let view = service::contacts(&mut s, a, "", ContactFilter::DoNotContact, 1).unwrap();
        assert_eq!((view.total, view.matching), (5_000, 200));
    });
    time("state", &mut || {
        assert_eq!(service::state(&mut s, a, TODAY).unwrap().week.sent, 5_000);
    });
    time("today", &mut || {
        let view = service::today(&mut s, a, TODAY).unwrap();
        assert_eq!(
            (view.followups.len(), view.first_messages.len()),
            (100, 1_000)
        );
    });
    let new = NewPlan {
        campaigns: vec![bet],
        suggested_usd: "10".into(),
    };
    service::create_plan(&mut s, a, new).unwrap();
    time("plan", &mut || {
        let view = service::plan(&mut s, a).unwrap().unwrap();
        assert_eq!(view.campaigns[0].ready, 5_000);
    });
    for (name, took) in &times {
        println!("{name}: {:.3} s", took.as_secs_f64());
    }
    for (name, took) in times {
        assert!(took < Duration::from_millis(300), "{name} took {took:?}");
    }
}
