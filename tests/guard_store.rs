//! Opt-outs, bounces, deletion, one lead per company, and undo, through the services.

mod common;

use common::*;
use jiff::civil::date;
use rusqlite::{Connection, params};
use sales_pipeline::model::*;
use sales_pipeline::{service, store::Store};

const DOMAIN: &str = "kestrelfoods.example";
const INES: &str = "ines@kestrelfoods.example";
const OWEN: &str = "owen@kestrelfoods.example";

/// Built at run time, because files here may only contain reserved addresses. Nothing is sent.
fn free_mail(name: &str) -> String {
    format!("{name}@{}", "gmail.com")
}

fn refused(s: &mut Store, profile: i64, new: NewContact) {
    let before = count(s, "SELECT count(*) FROM people");
    let error = service::add_contact(s, profile, new).unwrap_err();
    assert_eq!(error.code, "do_not_contact");
    assert_eq!(count(s, "SELECT count(*) FROM people"), before);
}

#[test]
fn an_opt_out_blocks_the_company_in_every_profile() {
    let Db { mut s, dir: _dir } = db();
    let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
    let ines = service::add_contact(&mut s, a, verified("Ines Fabre", DOMAIN, INES)).unwrap();
    service::opt_out(&mut s, ines.row.person_id, TODAY).unwrap();

    refused(&mut s, b, verified("Owen Achterberg", DOMAIN, OWEN));
    let link = Some("https://www.KestrelFoods.example/jobs");
    refused(&mut s, b, person("Owen Achterberg", link, vec![]));
    // Known only by an address at that company.
    let route = route(OWEN, CheckResult::Valid);
    refused(&mut s, b, person("Owen Achterberg", None, vec![route]));

    let other = verified(
        "Tom Okafor",
        "aldersupply.example",
        "tom@aldersupply.example",
    );
    service::add_contact(&mut s, b, other).unwrap();
}

#[test]
fn an_opt_out_reply_counts_and_status_changes_cannot_reverse_it() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES));
    make_ready(&mut s, ines.lead).unwrap();
    service::mark_sent(&mut s, ines.lead, TODAY).unwrap();
    let reply = Detail::Reply {
        kind: ReplyKind::OptOut,
        text: "Please do not write again.".into(),
        until: None,
    };
    service::change_status(&mut s, ines.lead, Status::Replied, reply, TODAY).unwrap();
    assert!(blocked(&s, DOMAIN) && blocked(&s, INES));

    let ready = service::change_status(&mut s, ines.lead, Status::Ready, Detail::None, TODAY);
    assert!(ready.is_err());
    // Undo may reach an earlier change, but never the opt-out.
    let _ = service::undo(&mut s, a);
    assert!(blocked(&s, DOMAIN) && blocked(&s, INES));
}

#[test]
fn an_opt_out_from_free_mail_blocks_only_that_address() {
    let Db { mut s, dir: _dir } = db();
    let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
    let someone = |name: &str, address: &str| {
        person(
            name,
            None,
            vec![route(&free_mail(address), CheckResult::Valid)],
        )
    };
    let first = service::add_contact(&mut s, a, someone("Ines Fabre", "ines.sample")).unwrap();
    service::opt_out(&mut s, first.row.person_id, TODAY).unwrap();

    refused(&mut s, b, someone("Ines Fabre", "ines.sample"));
    assert!(!blocked(&s, "gmail.com"));
    service::add_contact(&mut s, b, someone("Owen Achterberg", "owen.sample")).unwrap();
}

#[test]
fn a_bounce_blocks_one_address_and_not_the_colleagues() {
    let Db { mut s, dir: _dir } = db();
    let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES));
    let owen = lead(&mut s, a, bet, verified("Owen Achterberg", DOMAIN, OWEN));
    make_ready(&mut s, ines.lead).unwrap();
    service::mark_sent(&mut s, ines.lead, TODAY).unwrap();

    service::mark_bounced(&mut s, ines.person, INES, TODAY).unwrap();

    assert!(blocked(&s, INES));
    assert!(!blocked(&s, DOMAIN) && !blocked(&s, OWEN));
    let result: CheckResult = s
        .read()
        .query_row("SELECT result FROM routes WHERE value=?1", [INES], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(result, CheckResult::Invalid);
    // She had no other address, so she no longer holds the company's one active place.
    assert_eq!(status(&s, ines.lead), Status::NotReady);
    assert_eq!(make_ready(&mut s, owen.lead).unwrap().status, Status::Ready);

    refused(
        &mut s,
        b,
        verified("Ines Fabre", DOMAIN, "INES@KestrelFoods.example"),
    );
    let colleague = verified("Mara Lindqvist", DOMAIN, "mara@kestrelfoods.example");
    service::add_contact(&mut s, b, colleague).unwrap();
}

#[test]
fn a_bounce_cannot_be_undone_and_needs_the_persons_own_address() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let second = "ines.fabre@kestrelfoods.example";
    let routes = vec![
        route(INES, CheckResult::Valid),
        route(second, CheckResult::Valid),
    ];
    let ines = lead(&mut s, a, bet, person("Ines Fabre", Some(DOMAIN), routes));
    service::add_contact(&mut s, a, verified("Owen Achterberg", DOMAIN, OWEN)).unwrap();
    make_ready(&mut s, ines.lead).unwrap();

    let before = dump(s.read());
    assert!(service::mark_bounced(&mut s, ines.person, OWEN, TODAY).is_err());
    assert_eq!(dump(s.read()), before);

    let events = "SELECT count(*) FROM events";
    let earlier = count(&s, events);
    service::mark_bounced(&mut s, ines.person, INES, TODAY).unwrap();
    assert!(count(&s, events) > earlier);
    // Her second address still works.
    assert_eq!(status(&s, ines.lead), Status::Ready);
    assert!(!blocked(&s, second));

    let _ = service::undo(&mut s, a);
    assert!(blocked(&s, INES));
    let valid =
        "SELECT count(*) FROM routes WHERE result='valid' AND value='ines@kestrelfoods.example'";
    assert_eq!(count(&s, valid), 0);
}

#[test]
fn deleting_someone_who_opted_out_keeps_them_blocked() {
    let Db { mut s, dir: _dir } = db();
    let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
    let mail = free_mail("noel.sample");
    let noel = || person("Noel Quist", None, vec![route(&mail, CheckResult::Valid)]);
    for new in [verified("Ines Fabre", DOMAIN, INES), noel()] {
        let id = service::add_contact(&mut s, a, new).unwrap().row.person_id;
        service::opt_out(&mut s, id, TODAY).unwrap();
        service::delete_person(&mut s, id).unwrap();
    }
    assert_eq!(count(&s, "SELECT count(*) FROM people"), 0);
    for profile in [a, b] {
        refused(&mut s, profile, verified("Ines Fabre", DOMAIN, INES));
        refused(&mut s, profile, noel());
    }
}

#[test]
fn deleting_a_person_leaves_no_trace_of_them() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES));
    lead(&mut s, a, bet, verified("Owen Achterberg", DOMAIN, OWEN));
    service::save_message(&mut s, ines.lead, "Hi Ines Fabre, a question.", "").unwrap();
    make_ready(&mut s, ines.lead).unwrap();
    service::mark_sent(&mut s, ines.lead, TODAY).unwrap();
    let reply = Detail::Reply {
        kind: ReplyKind::Question,
        text: "Write to ines@kestrelfoods.example. Ines Fabre".into(),
        until: None,
    };
    service::change_status(&mut s, ines.lead, Status::Replied, reply, TODAY).unwrap();
    let ask = NewRequest {
        action: RequestAction::Custom,
        person_id: Some(ines.person),
        campaign_id: Some(bet),
        text: "What changed for Ines Fabre?".into(),
    };
    service::request_add(&mut s, a, ask).unwrap();
    // The second lookup found several people, so it belongs to the company and to no one person.
    s.write(|tx| {
        let company: i64 =
            tx.query_row("SELECT company_id FROM people WHERE id=?1", [ines.person], |r| r.get(0))?;
        let both = r#"{"output":{"people":[{"full_name":"Ines Fabre","email":"ines@kestrelfoods.example"},{"full_name":"Owen Achterberg"}]}}"#;
        for (key, person, request, result) in [
            ("k1", Some(ines.person), r#"{"full_name":"Ines Fabre"}"#, r#"{"output":{"email":"ines@kestrelfoods.example"}}"#),
            ("k2", None, "{}", both),
        ] {
            tx.execute(
                "INSERT INTO lookups(campaign_id,recipe,step,endpoint,idem_key,request_json,cap_micro,
                 charged_micro,state,company_id,person_id,result_json,at)
                 VALUES(?1,'r','s','e',?2,?3,9000,4000,'done',?4,?5,?6,'2027-01-11T09:00:00Z')",
                params![bet, key, request, company, person, result],
            )?;
        }
        Ok(())
    })
    .unwrap();
    assert!(format!("{:?}", dump(s.read())).contains("Ines Fabre"));

    service::delete_person(&mut s, ines.person).unwrap();

    for (table, rows) in dump(s.read()) {
        for row in rows {
            let row = row.to_lowercase();
            assert!(
                !row.contains("ines fabre") && !row.contains(INES),
                "{table}: {row}"
            );
        }
    }
    // What was spent, and the colleague, stay.
    assert_eq!(count(&s, "SELECT sum(charged_micro) FROM lookups"), 8000);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM people WHERE name='Owen Achterberg'"
        ),
        1
    );
    // Deleting is not an opt-out.
    assert!(!blocked(&s, INES) && !blocked(&s, DOMAIN));
}

#[test]
fn one_active_lead_per_company() {
    let Db { mut s, dir: _dir } = db();
    let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let other = running_bet(&mut s, a, "Invoices", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES));
    // The rule covers the profile, not one bet.
    let owen = lead(&mut s, a, other, verified("Owen Achterberg", DOMAIN, OWEN));
    make_ready(&mut s, ines.lead).unwrap();
    service::save_message(&mut s, owen.lead, "Hi Owen, a question.", "").unwrap();
    assert_eq!(status(&s, owen.lead), Status::NotReady);

    for to in [
        Status::Ready,
        Status::Waiting,
        Status::Replied,
        Status::Meeting,
        Status::Snoozed,
    ] {
        let error = service::change_status(&mut s, owen.lead, to, Detail::None, TODAY).unwrap_err();
        assert_eq!(error.code, "company_busy", "{to:?}");
        assert_eq!(status(&s, owen.lead), Status::NotReady);
    }

    // Another profile is warned, not stopped.
    let theirs = running_bet(&mut s, b, "Orders", 1_000_000);
    let added = service::add_contact(&mut s, b, verified("Ines Fabre", DOMAIN, INES)).unwrap();
    assert!(added.warning.is_some());
    let lead = service::use_in_bet(&mut s, added.row.person_id, theirs, TODAY).unwrap();
    service::set_fit(
        &mut s,
        lead.lead_id,
        Fit::Yes,
        "Opened a second site",
        "",
        "",
    )
    .unwrap();
    assert_eq!(
        make_ready(&mut s, lead.lead_id).unwrap().status,
        Status::Ready
    );

    service::change_status(&mut s, ines.lead, Status::Closed, Detail::NoResponse, TODAY).unwrap();
    assert_eq!(make_ready(&mut s, owen.lead).unwrap().status, Status::Ready);
}

#[test]
fn using_someone_in_a_bet_links_their_company_once() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let other = running_bet(&mut s, a, "Invoices", 1_000_000);
    lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES));
    lead(&mut s, a, bet, verified("Owen Achterberg", DOMAIN, OWEN));
    let links = |s: &Store, bet: i64| {
        let sql = "SELECT count(*) FROM campaign_companies l JOIN companies c ON c.id=l.company_id
            WHERE c.domain='kestrelfoods.example' AND l.campaign_id=";
        count(s, &format!("{sql}{bet}"))
    };
    assert_eq!((links(&s, bet), links(&s, other)), (1, 0));
}

#[test]
fn a_lead_waits_for_your_postal_address() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let set = |s: &mut Store, address: &str| {
        s.write(|tx| {
            tx.execute("UPDATE profiles SET postal_address=?1", [address])?;
            Ok(())
        })
        .unwrap();
    };
    set(&mut s, "  ");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES)).lead;
    let view = service::save_message(&mut s, ines, "Hi Ines, a question.", "").unwrap();
    assert_eq!(view.status, Status::NotReady);
    assert_eq!(view.missing.as_deref(), Some("Your postal address"));
    let error =
        service::change_status(&mut s, ines, Status::Ready, Detail::None, TODAY).unwrap_err();
    assert_eq!(error.code, "not_ready");
    assert!(
        error.message.contains("postal address"),
        "{}",
        error.message
    );

    set(&mut s, "1 Sample Street, Dublin, Ireland");
    let view = make_ready(&mut s, ines).unwrap();
    assert_eq!(view.status, Status::Ready);
    let footer = view.message.unwrap().footer;
    let sender = "Alex Sample, 1 Sample Street, Dublin, Ireland";
    assert!(footer.iter().any(|line| line == sender), "{footer:?}");
}

#[test]
fn a_newer_database_is_left_alone() {
    let dir = temp();
    let path = dir.path().join("pipeline.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE later(x); INSERT INTO later VALUES(1); PRAGMA user_version=99;",
    )
    .unwrap();
    conn.close().unwrap();
    let before = std::fs::read(&path).unwrap();
    let error = Store::open(&path).err().expect("must refuse");
    assert_eq!(error.code, "newer_database");
    assert!(std::fs::read(&path).unwrap() == before, "the file changed");
}

#[test]
fn undo_restores_the_lead_and_message_exactly() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES)).lead;
    make_ready(&mut s, ines).unwrap();
    let rows = |s: &Store| (table(s.read(), "leads"), table(s.read(), "messages"));
    let changes: [fn(&mut Store, i64); 3] = [
        |s, lead| {
            service::skip(s, lead, TODAY).unwrap();
        },
        |s, lead| {
            service::mark_sent(s, lead, TODAY).unwrap();
        },
        |s, lead| {
            let detail = Detail::Meeting {
                on: Some(date(2027, 1, 14)),
            };
            service::change_status(s, lead, Status::Meeting, detail, TODAY).unwrap();
        },
    ];

    let start = rows(&s);
    for change in changes {
        change(&mut s, ines);
        assert_ne!(rows(&s), start);
        assert!(!service::undo(&mut s, a).unwrap().is_empty());
        assert_eq!(rows(&s), start);
    }

    // Several in a row come back newest first.
    let mut seen = vec![];
    for change in changes {
        seen.push(rows(&s));
        change(&mut s, ines);
    }
    while let Some(expected) = seen.pop() {
        service::undo(&mut s, a).unwrap();
        assert_eq!(rows(&s), expected);
    }
}
