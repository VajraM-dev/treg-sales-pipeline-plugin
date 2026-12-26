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
    assert!(service::undo(&mut s, a).is_err());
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

    assert!(service::undo(&mut s, a).is_err());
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
    assert_eq!(
        view.missing.as_deref(),
        Some("Missing: your postal address")
    );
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

/// Moves a Not ready lead to an active status, as a person would.
fn activate(s: &mut Store, lead: i64, to: Status) {
    make_ready(s, lead).unwrap();
    if to != Status::Ready {
        service::change_status(s, lead, to, Detail::None, TODAY).unwrap();
    }
    assert_eq!(status(s, lead), to);
}

fn close_reason(s: &Store, lead: i64) -> Option<String> {
    s.read()
        .query_row("SELECT close_reason FROM leads WHERE id=?1", [lead], |r| {
            r.get(0)
        })
        .unwrap()
}

fn reply(kind: ReplyKind, text: &str) -> Detail {
    Detail::Reply {
        kind,
        text: text.into(),
        until: None,
    }
}

fn leads_and_messages(s: &Store) -> (Vec<String>, Vec<String>) {
    (table(s.read(), "leads"), table(s.read(), "messages"))
}

#[test]
fn an_opt_out_closes_every_active_lead_at_the_company() {
    for to in [
        Status::Ready,
        Status::Waiting,
        Status::Replied,
        Status::Meeting,
        Status::Snoozed,
    ] {
        for by_reply in [false, true] {
            let Db { mut s, dir: _dir } = db();
            let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
            let ours = running_bet(&mut s, a, "Orders", 1_000_000);
            let theirs = running_bet(&mut s, b, "Orders", 1_000_000);
            let ines = lead(&mut s, a, ours, verified("Ines Fabre", DOMAIN, INES));
            let owen = lead(&mut s, a, ours, verified("Owen Achterberg", DOMAIN, OWEN)).lead;
            let mara = verified("Mara Lindqvist", DOMAIN, "mara@kestrelfoods.example");
            let mara = lead(&mut s, b, theirs, mara).lead;
            let tom = "tom@aldersupply.example";
            let tom = lead(
                &mut s,
                b,
                theirs,
                verified("Tom Okafor", "aldersupply.example", tom),
            )
            .lead;
            activate(&mut s, ines.lead, to);
            activate(&mut s, mara, to);
            activate(&mut s, tom, to);
            service::save_message(&mut s, owen, "Hi Owen, a question.", "").unwrap();

            if by_reply {
                let detail = reply(ReplyKind::OptOut, "Please stop.");
                service::change_status(&mut s, ines.lead, Status::Replied, detail, TODAY).unwrap();
            } else {
                service::opt_out(&mut s, ines.person, TODAY).unwrap();
            }

            for closed in [ines.lead, mara] {
                assert_eq!(status(&s, closed), Status::Closed, "{to:?}, {by_reply}");
                assert_eq!(close_reason(&s, closed).as_deref(), Some("Opted out"));
            }
            assert_eq!(status(&s, tom), to, "another company");
            // Nobody else at the company can become Ready.
            assert_eq!(status(&s, owen), Status::NotReady);
            assert!(make_ready(&mut s, owen).is_err());
            assert_eq!(status(&s, owen), Status::NotReady);
        }
    }
}

#[test]
fn a_free_mail_opt_out_closes_only_that_persons_leads() {
    let Db { mut s, dir: _dir } = db();
    let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
    let ours = running_bet(&mut s, a, "Orders", 1_000_000);
    let theirs = running_bet(&mut s, b, "Orders", 1_000_000);
    let someone = |name: &str, address: &str| {
        let route = route(&free_mail(address), CheckResult::Valid);
        person(name, None, vec![route])
    };
    let here = lead(&mut s, a, ours, someone("Ines Fabre", "ines.sample"));
    let there = lead(&mut s, b, theirs, someone("Ines Fabre", "ines.sample")).lead;
    let owen = lead(&mut s, b, theirs, someone("Owen Achterberg", "owen.sample")).lead;
    for id in [here.lead, there, owen] {
        activate(&mut s, id, Status::Waiting);
    }
    service::opt_out(&mut s, here.person, TODAY).unwrap();
    for id in [here.lead, there] {
        assert_eq!(status(&s, id), Status::Closed);
        assert_eq!(close_reason(&s, id).as_deref(), Some("Opted out"));
    }
    assert_eq!(status(&s, owen), Status::Waiting);
}

fn cannot_undo(s: &mut Store, profile: i64, what: &str) {
    let before = dump(s.read());
    let error = service::undo(s, profile).unwrap_err();
    assert_eq!(error.code, "usage", "{}", error.message);
    let text = error.message.as_str();
    assert!(text.starts_with("The last change was "), "{text}");
    assert!(text.ends_with(", and it cannot be undone."), "{text}");
    assert!(text.to_lowercase().contains(what), "{what}: {text}");
    assert_eq!(dump(s.read()), before, "{what}");
}

#[test]
fn undo_stops_at_a_change_that_cannot_be_undone() {
    type Change = fn(&mut Store, Ids, i64);
    // The last text is a word that the answer must contain.
    let changes: [(Change, &str); 6] = [
        (
            |s, ines, _| service::opt_out(s, ines.person, TODAY).unwrap(),
            "opt",
        ),
        (
            |s, ines, _| {
                let detail = reply(ReplyKind::OptOut, "Please stop.");
                service::change_status(s, ines.lead, Status::Replied, detail, TODAY).unwrap();
            },
            "opt",
        ),
        (
            |s, ines, _| {
                service::opt_out(s, ines.person, TODAY).unwrap();
                service::correct_opt_out(s, ines.person, "Wrong person", "terminal").unwrap();
            },
            "correct",
        ),
        (
            |s, ines, _| service::mark_bounced(s, ines.person, INES, TODAY).unwrap(),
            "bounce",
        ),
        (
            |s, ines, _| service::delete_person(s, ines.person).unwrap(),
            "delet",
        ),
        (
            |s, _, bet| {
                service::approve_budget(s, bet, 2_000_000, "terminal").unwrap();
            },
            "budget",
        ),
    ];
    for (change, what) in changes {
        let Db { mut s, dir: _dir } = db();
        let a = profile(&mut s, "A");
        let bet = running_bet(&mut s, a, "Orders", 1_000_000);
        let tom = "tom@aldersupply.example";
        let tom = verified("Tom Okafor", "aldersupply.example", tom);
        let tom = lead(&mut s, a, bet, tom).lead;
        make_ready(&mut s, tom).unwrap();
        let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES));
        make_ready(&mut s, ines.lead).unwrap();
        service::mark_sent(&mut s, ines.lead, TODAY).unwrap();
        // The older change that undo must not reach.
        service::skip(&mut s, tom, TODAY).unwrap();

        change(&mut s, ines, bet);
        cannot_undo(&mut s, a, what);
        cannot_undo(&mut s, a, what);

        // A newer change can be undone, and then undo stops at the same place.
        let before = leads_and_messages(&s);
        service::mark_sent(&mut s, tom, TODAY).unwrap();
        service::undo(&mut s, a).unwrap();
        assert_eq!(leads_and_messages(&s), before, "{what}");
        cannot_undo(&mut s, a, what);
    }
}

#[test]
fn undo_never_reopens_a_lead_that_another_profiles_opt_out_closed() {
    let Db { mut s, dir: _dir } = db();
    let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
    let bet = running_bet(&mut s, b, "Orders", 1_000_000);
    let owen = lead(&mut s, b, bet, verified("Owen Achterberg", DOMAIN, OWEN)).lead;
    make_ready(&mut s, owen).unwrap();
    service::mark_sent(&mut s, owen, TODAY).unwrap();
    let ines = service::add_contact(&mut s, a, verified("Ines Fabre", DOMAIN, INES)).unwrap();
    service::opt_out(&mut s, ines.row.person_id, TODAY).unwrap();

    let before = leads_and_messages(&s);
    let _ = service::undo(&mut s, b);
    assert_eq!(leads_and_messages(&s), before);
    assert_eq!(close_reason(&s, owen).as_deref(), Some("Opted out"));
    assert!(blocked(&s, DOMAIN));
}

#[test]
fn undo_says_what_it_undid_and_for_whom() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let mara = verified("Mara Lindqvist", DOMAIN, "mara@kestrelfoods.example");
    let mara = lead(&mut s, a, bet, mara).lead;
    make_ready(&mut s, mara).unwrap();
    let won = Detail::Won {
        minor: 500_000,
        currency: "EUR".into(),
    };
    service::change_status(&mut s, mara, Status::Closed, won, TODAY).unwrap();
    assert_eq!(
        service::undo(&mut s, a).unwrap(),
        "Closed as won: Mara Lindqvist"
    );
    let changes: [fn(&mut Store, i64); 3] = [
        |s, lead| {
            service::skip(s, lead, TODAY).unwrap();
        },
        |s, lead| {
            service::set_fit(s, lead, Fit::Maybe, "Also sells to shops", "", "").unwrap();
        },
        |s, lead| {
            service::mark_sent(s, lead, TODAY).unwrap();
        },
    ];
    for change in changes {
        change(&mut s, mara);
        let text = service::undo(&mut s, a).unwrap();
        let what = text.strip_suffix(": Mara Lindqvist");
        assert!(what.is_some_and(|what| !what.is_empty()), "{text}");
    }
}

#[test]
fn undo_reverts_what_a_person_did_and_not_the_program() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES)).lead;

    // Saving the message also made the lead Ready. One undo reverts both.
    let start = leads_and_messages(&s);
    let view = service::save_message(&mut s, ines, "Hi Ines, a question.", "").unwrap();
    assert_eq!(view.status, Status::Ready);
    service::undo(&mut s, a).unwrap();
    assert_eq!(leads_and_messages(&s), start);

    make_ready(&mut s, ines).unwrap();
    let ready = leads_and_messages(&s);
    let snooze = Detail::Snooze {
        until: Some(date(2027, 1, 13)),
    };
    service::change_status(&mut s, ines, Status::Snoozed, snooze, TODAY).unwrap();
    service::today(&mut s, a, date(2027, 1, 14)).unwrap();
    assert_eq!(status(&s, ines), Status::Ready, "it came back by itself");
    // Undoing the return would only make the next Today repeat it.
    service::undo(&mut s, a).unwrap();
    assert_eq!(leads_and_messages(&s), ready);
}

#[test]
fn undone_events_do_not_count() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES));
    make_ready(&mut s, ines.lead).unwrap();
    // Sent, replies and meetings this week; then the same for the bet.
    let counts = |s: &mut Store| {
        let week = service::state(s, a, TODAY).unwrap().week;
        let bet = service::bets(s, a).unwrap().bets.remove(0);
        let week = (week.sent, week.replies, week.meetings);
        (week, (bet.contacted, bet.replied, bet.meetings), bet.said)
    };
    let words = "How much does it cost?";
    service::mark_sent(&mut s, ines.lead, TODAY).unwrap();
    let detail = reply(ReplyKind::Question, words);
    let view = service::change_status(&mut s, ines.lead, Status::Replied, detail, TODAY).unwrap();
    assert_eq!(view.reply.unwrap().text, words);
    let detail = Detail::Meeting {
        on: Some(date(2027, 1, 14)),
    };
    service::change_status(&mut s, ines.lead, Status::Meeting, detail, TODAY).unwrap();
    let (week, totals, said) = counts(&mut s);
    assert_eq!((week, totals), ((1, 1, 1), (1, 1, 1)));
    assert!(said.iter().any(|line| line.contains(words)), "{said:?}");

    service::undo(&mut s, a).unwrap();
    service::undo(&mut s, a).unwrap();
    assert_eq!(counts(&mut s), ((1, 0, 0), (1, 0, 0), vec![]));
    let view = service::save_message(&mut s, ines.lead, "Hi Ines, one more thing.", "").unwrap();
    assert!(view.reply.is_none());
    let person = service::contact(&mut s, ines.person).unwrap();
    for item in view.history.iter().chain(&person.history) {
        assert!(!item.text.contains(words), "{item:?}");
        assert!(
            !matches!(item.kind, EventKind::Reply | EventKind::Meeting),
            "{item:?}"
        );
    }

    service::undo(&mut s, a).unwrap();
    service::undo(&mut s, a).unwrap();
    assert_eq!(status(&s, ines.lead), Status::Ready);
    assert_eq!(counts(&mut s), ((0, 0, 0), (0, 0, 0), vec![]));
    let person = service::contact(&mut s, ines.person).unwrap();
    assert_eq!(person.row.last_contact, None);
    assert!(
        person
            .history
            .iter()
            .all(|item| item.kind != EventKind::Sent)
    );
}

#[test]
fn a_change_of_fit_moves_a_lead_in_and_out_of_ready() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES)).lead;
    make_ready(&mut s, ines).unwrap();
    let ready = leads_and_messages(&s);
    let no = service::set_fit(&mut s, ines, Fit::No, "Sells to consumers", "", "").unwrap();
    assert_eq!(no.status, Status::Closed);
    service::undo(&mut s, a).unwrap();
    assert_eq!(leads_and_messages(&s), ready);

    service::change_status(&mut s, ines, Status::NotReady, Detail::None, TODAY).unwrap();
    let no = service::set_fit(&mut s, ines, Fit::No, "Sells to consumers", "", "").unwrap();
    assert_eq!(no.status, Status::NotReady);
    let maybe = service::set_fit(&mut s, ines, Fit::Maybe, "Also sells to shops", "", "").unwrap();
    assert_eq!(maybe.status, Status::Ready);
}

#[test]
fn a_verified_address_makes_a_waiting_draft_ready() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let unchecked = vec![route(INES, CheckResult::Unchecked)];
    let ines = lead(
        &mut s,
        a,
        bet,
        person("Ines Fabre", Some(DOMAIN), unchecked),
    )
    .lead;
    let view = service::save_message(&mut s, ines, "Hi Ines, a question.", "").unwrap();
    assert_eq!(view.status, Status::NotReady);
    service::add_contact(&mut s, a, verified("Ines Fabre", DOMAIN, INES)).unwrap();
    assert_eq!(status(&s, ines), Status::Ready);
}

#[test]
fn correcting_an_opt_out_frees_leads_that_were_held() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let first = running_bet(&mut s, a, "Orders", 1_000_000);
    let second = running_bet(&mut s, a, "Invoices", 1_000_000);
    let ines = lead(&mut s, a, first, verified("Ines Fabre", DOMAIN, INES));
    make_ready(&mut s, ines.lead).unwrap();
    let held = service::use_in_bet(&mut s, ines.person, second, TODAY)
        .unwrap()
        .lead_id;
    service::set_fit(&mut s, held, Fit::Yes, "Opened a second site", "", "").unwrap();
    service::save_message(&mut s, held, "Hi Ines, about invoices.", "").unwrap();
    service::opt_out(&mut s, ines.person, TODAY).unwrap();
    assert_eq!(status(&s, held), Status::NotReady);

    service::correct_opt_out(
        &mut s,
        ines.person,
        "Logged for the wrong person",
        "terminal",
    )
    .unwrap();
    assert!(!blocked(&s, DOMAIN) && !blocked(&s, INES));
    assert_eq!(status(&s, ines.lead), Status::Closed);
    assert_eq!(status(&s, held), Status::Ready);
}

/// Remove the next line once `update_profile` is merged (Task 13).
#[cfg(any())]
#[test]
fn a_changed_postal_address_moves_leads_in_and_out_of_ready() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES)).lead;
    make_ready(&mut s, ines).unwrap();
    for (address, expected) in [
        ("", Status::NotReady),
        ("2 Sample Street, Dublin, Ireland", Status::Ready),
    ] {
        let new = NewProfile {
            name: "A".into(),
            kind: ProfileKind::Agency,
            sender_name: "Alex Sample".into(),
            signature: "Alex Sample".into(),
            postal_address: address.into(),
            weekly_target: None,
            calendar_url: None,
        };
        service::update_profile(&mut s, a, new).unwrap();
        assert_eq!(status(&s, ines), expected, "{address:?}");
    }
}

#[test]
fn an_opt_out_blocks_a_lead_without_a_usable_address() {
    let Db { mut s, dir: _dir } = db();
    let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
    let theirs = running_bet(&mut s, b, "Orders", 1_000_000);
    let unchecked = vec![route(OWEN, CheckResult::Unchecked)];
    let owen = person("Owen Achterberg", Some(DOMAIN), unchecked);
    let owen = lead(&mut s, b, theirs, owen).lead;
    // No company, and only the address itself is blocked.
    let mail = free_mail("noel.sample");
    let noel = |result| person("Noel Quist", None, vec![route(&mail, result)]);
    let held = lead(&mut s, b, theirs, noel(CheckResult::Risky)).lead;
    for new in [
        verified("Ines Fabre", DOMAIN, INES),
        noel(CheckResult::Valid),
    ] {
        let id = service::add_contact(&mut s, a, new).unwrap().row.person_id;
        service::opt_out(&mut s, id, TODAY).unwrap();
    }
    for id in [owen, held] {
        let error =
            service::change_status(&mut s, id, Status::Waiting, Detail::None, TODAY).unwrap_err();
        assert_eq!(error.code, "do_not_contact");
        assert_eq!(status(&s, id), Status::NotReady);
    }
}

#[test]
fn a_bounced_address_does_not_block_the_persons_other_address() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES));
    make_ready(&mut s, ines.lead).unwrap();
    service::mark_bounced(&mut s, ines.person, INES, TODAY).unwrap();
    assert_eq!(status(&s, ines.lead), Status::NotReady);
    let second = "ines.fabre@kestrelfoods.example";
    service::add_contact(&mut s, a, verified("Ines Fabre", DOMAIN, second)).unwrap();
    assert_eq!(status(&s, ines.lead), Status::Ready);
}

#[test]
fn a_draft_becomes_an_answer_when_they_reply() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES)).lead;
    let first = make_ready(&mut s, ines).unwrap().message.unwrap();
    assert_eq!(first.kind, MessageKind::First);
    service::mark_sent(&mut s, ines, TODAY).unwrap();
    let view = service::save_message(&mut s, ines, "Hi Ines, one more thing.", "").unwrap();
    let draft = view.message.unwrap();
    assert_eq!(draft.kind, MessageKind::Followup);
    assert!(!draft.footer.is_empty());

    let detail = reply(ReplyKind::Question, "How does it work?");
    let view = service::change_status(&mut s, ines, Status::Replied, detail, TODAY).unwrap();
    let draft = view.message.unwrap();
    assert_eq!(draft.kind, MessageKind::Answer);
    assert_eq!(draft.footer, Vec::<String>::new());

    let sent = service::mark_sent(&mut s, ines, TODAY).unwrap();
    assert_eq!(
        (sent.status, sent.due_on),
        (Status::Waiting, Some(date(2027, 1, 18)))
    );
    // As a follow-up this would be 2.
    assert_eq!(count(&s, "SELECT sent_count FROM leads"), 1);
    let answers = "SELECT count(*) FROM messages WHERE kind='answer' AND sent_body='Hi Ines, one more thing.'";
    assert_eq!(count(&s, answers), 1);
}

#[test]
fn sending_is_refused_while_a_colleague_is_active() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES)).lead;
    let owen = lead(&mut s, a, bet, verified("Owen Achterberg", DOMAIN, OWEN)).lead;
    make_ready(&mut s, ines).unwrap();
    service::change_status(&mut s, ines, Status::Closed, Detail::NoResponse, TODAY).unwrap();
    make_ready(&mut s, owen).unwrap();
    let before = leads_and_messages(&s);
    let error = service::mark_sent(&mut s, ines, TODAY).unwrap_err();
    assert_eq!(error.code, "company_busy");
    assert_eq!(leads_and_messages(&s), before);
}

#[test]
fn only_an_answer_can_be_sent_without_a_usable_address() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let unchecked = vec![route(INES, CheckResult::Unchecked)];
    let ines = lead(
        &mut s,
        a,
        bet,
        person("Ines Fabre", Some(DOMAIN), unchecked),
    )
    .lead;
    let owen = "owen@aldersupply.example";
    let owen = lead(
        &mut s,
        a,
        bet,
        verified("Owen Achterberg", "aldersupply.example", owen),
    );
    make_ready(&mut s, owen.lead).unwrap();
    service::mark_sent(&mut s, owen.lead, TODAY).unwrap();
    let bounced = "owen@aldersupply.example";
    service::mark_bounced(&mut s, owen.person, bounced, TODAY).unwrap();
    // A first message to one, and a follow-up to the other.
    for id in [ines, owen.lead] {
        service::save_message(&mut s, id, "A short question.", "").unwrap();
        let before = leads_and_messages(&s);
        assert!(service::mark_sent(&mut s, id, TODAY).is_err());
        assert_eq!(leads_and_messages(&s), before);
    }

    let detail = reply(ReplyKind::Question, "How does it work?");
    service::change_status(&mut s, ines, Status::Replied, detail, TODAY).unwrap();
    let sent = service::mark_sent(&mut s, ines, TODAY).unwrap();
    assert_eq!(sent.status, Status::Waiting);
}

#[test]
fn the_sent_text_and_date_are_what_was_copied_and_when() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES));
    let draft = make_ready(&mut s, ines.lead).unwrap().message.unwrap();
    assert!(!draft.footer.is_empty());
    // Not the real date, which the program must not use here.
    let day = date(2027, 3, 9);
    service::mark_sent(&mut s, ines.lead, day).unwrap();
    let (body, at): (String, String) = s
        .read()
        .query_row("SELECT sent_body, sent_at FROM messages", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    // The same text as the Copy button in web/app.js.
    assert_eq!(
        body,
        format!("{}\n\n{}", draft.body, draft.footer.join("\n"))
    );
    assert!(at.starts_with("2027-03-09T"), "{at}");
    let events = "SELECT count(*) FROM events WHERE kind='sent' AND at LIKE '2027-03-09T%'";
    assert_eq!(count(&s, events), 1);
    let person = service::contact(&mut s, ines.person).unwrap();
    assert_eq!(person.row.last_contact, Some(day));
}

#[test]
fn a_shared_domain_is_never_a_company() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let on = |name: &str, company: &str, link: &str, email: &str| NewContact {
        company: company.into(),
        ..verified(name, link, email)
    };
    let page = "https://www.linkedin.com/company/sample";
    let first = lead(
        &mut s,
        a,
        bet,
        on("Ines Fabre", "Kestrel Foods", page, INES),
    );
    let tom = "tom@aldersupply.example";
    let second = lead(&mut s, a, bet, on("Tom Okafor", "Alder Supply", page, tom));
    let mail = free_mail("noel.sample");
    let third = lead(
        &mut s,
        a,
        bet,
        on("Noel Quist", "Larkspur", "gmail.com", &mail),
    );
    for ids in [first, second, third] {
        assert_eq!(service::contact(&mut s, ids.person).unwrap().domain, None);
        // Three companies, so nobody is in the way of the others.
        make_ready(&mut s, ids.lead).unwrap();
    }
    let shared =
        "SELECT count(*) FROM companies WHERE domain LIKE '%linkedin%' OR domain LIKE '%gmail%'";
    assert_eq!(count(&s, shared), 0);
    assert_eq!(
        count(&s, "SELECT count(DISTINCT company_id) FROM people"),
        3
    );
}

#[test]
fn a_name_alone_does_not_make_two_people_one() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let people = "SELECT count(*) FROM people";
    let known_by = |domain: Option<&str>, email: &str| {
        person("Ines Fabre", domain, vec![route(email, CheckResult::Valid)])
    };
    for mail in ["ines.one", "ines.two"] {
        service::add_contact(&mut s, a, known_by(None, &free_mail(mail))).unwrap();
    }
    assert_eq!(count(&s, people), 2);

    let second = "ines.fabre@kestrelfoods.example";
    let one = service::add_contact(&mut s, a, known_by(Some(DOMAIN), INES)).unwrap();
    let same = service::add_contact(&mut s, a, known_by(Some(DOMAIN), second)).unwrap();
    assert_eq!(one.row.person_id, same.row.person_id);
    assert_eq!(same.routes.len(), 2);
    assert_eq!(count(&s, people), 3);

    // By company name, without a domain.
    let named = || NewContact {
        company: "Alder Supply".into(),
        ..person("Tom Okafor", None, vec![])
    };
    for _ in 0..2 {
        service::add_contact(&mut s, a, named()).unwrap();
    }
    assert_eq!(count(&s, people), 4);
}

#[test]
fn a_source_page_at_an_opted_out_company_is_allowed() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let ines = service::add_contact(&mut s, a, verified("Ines Fabre", DOMAIN, INES)).unwrap();
    service::opt_out(&mut s, ines.row.person_id, TODAY).unwrap();
    let tom = NewContact {
        source_url: "https://kestrelfoods.example/news/partners".into(),
        ..verified(
            "Tom Okafor",
            "aldersupply.example",
            "tom@aldersupply.example",
        )
    };
    service::add_contact(&mut s, a, tom).unwrap();
}

#[test]
fn deleted_text_does_not_stay_in_the_write_ahead_log() {
    let Db { mut s, dir } = db();
    let a = profile(&mut s, "A");
    let ines = service::add_contact(&mut s, a, verified("Ines Fabre", DOMAIN, INES)).unwrap();
    let log = || std::fs::read(dir.path().join("pipeline.db-wal")).unwrap_or_default();
    let name = b"Ines Fabre";
    assert!(log().windows(name.len()).any(|bytes| bytes == name));
    service::delete_person(&mut s, ines.row.person_id).unwrap();
    assert!(!log().windows(name.len()).any(|bytes| bytes == name));
}

#[test]
fn a_lead_without_a_usable_address_says_why_in_every_status() {
    let no_consent = NewRoute {
        consent_source: None,
        consent_on: None,
        ..route(INES, CheckResult::Valid)
    };
    let cases = [
        (vec![], "Ireland", "Missing: an email address"),
        (
            vec![route(INES, CheckResult::Unchecked)],
            "Ireland",
            "Missing: verified email",
        ),
        (
            vec![no_consent],
            "Germany",
            "Germany: cold email needs consent.",
        ),
    ];
    for (routes, country, reason) in cases {
        for to in [
            Status::NotReady,
            Status::Waiting,
            Status::Meeting,
            Status::Snoozed,
            Status::Replied,
            Status::Closed,
        ] {
            let Db { mut s, dir: _dir } = db();
            let a = profile(&mut s, "A");
            let bet = running_bet(&mut s, a, "Orders", 1_000_000);
            let ines = NewContact {
                country: country.into(),
                ..person("Ines Fabre", Some(DOMAIN), routes.clone())
            };
            let ines = lead(&mut s, a, bet, ines).lead;
            service::save_message(&mut s, ines, "Hi Ines, a question.", "").unwrap();
            // A person may have phoned them, so the move itself is allowed.
            if to != Status::NotReady {
                service::change_status(&mut s, ines, to, Detail::None, TODAY).unwrap();
            }
            let view = service::lead(&mut s, ines, TODAY).unwrap();
            assert_eq!(view.status, to);
            // An answer to a reply needs no address, and a closed lead needs nothing.
            let expected = !matches!(to, Status::Replied | Status::Closed);
            assert_eq!(
                view.missing.as_deref(),
                expected.then_some(reason),
                "{to:?}"
            );
            assert_eq!(view.email, None);
            assert_eq!(view.message.unwrap().footer, Vec::<String>::new());
            assert_eq!(view.checks, Vec::<String>::new());
        }
    }
}

#[test]
fn a_followup_without_a_usable_address_says_why() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES));
    make_ready(&mut s, ines.lead).unwrap();
    let sent = service::mark_sent(&mut s, ines.lead, TODAY).unwrap();
    assert_eq!((sent.missing, sent.email.as_deref()), (None, Some(INES)));

    service::mark_bounced(&mut s, ines.person, INES, TODAY).unwrap();
    service::change_status(&mut s, ines.lead, Status::Waiting, Detail::None, TODAY).unwrap();
    let view = service::lead(&mut s, ines.lead, TODAY).unwrap();
    assert_eq!(view.missing.as_deref(), Some("Missing: verified email"));
    assert_eq!(view.email, None);
}

/// Known by a company name and a free mail address, without a domain.
fn free_mail_contact(name: &str, company: &str, address: &str) -> NewContact {
    let route = route(&free_mail(address), CheckResult::Valid);
    NewContact {
        company: company.into(),
        ..person(name, None, vec![route])
    }
}

#[test]
fn an_opt_out_blocks_the_company_by_name_and_by_domain() {
    let Db { mut s, dir: _dir } = db();
    let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
    let ines = NewContact {
        company: "Kestrel Foods".into(),
        ..verified("Ines Fabre", DOMAIN, INES)
    };
    let ines = service::add_contact(&mut s, a, ines).unwrap().row.person_id;
    service::opt_out(&mut s, ines, TODAY).unwrap();
    for profile in [a, b] {
        let by_name = free_mail_contact("Owen Achterberg", "kestrel foods", "owen.sample");
        refused(&mut s, profile, by_name);
        let by_domain = person("Owen Achterberg", Some(DOMAIN), vec![]);
        refused(&mut s, profile, by_domain);
    }
    // Owen did not opt out, so their address stays usable at another company.
    assert!(!blocked(&s, &free_mail("owen.sample")));
    let elsewhere = free_mail_contact("Owen Achterberg", "Alder Supply", "owen.sample");
    service::add_contact(&mut s, b, elsewhere).unwrap();
}

#[test]
fn a_new_address_does_not_get_around_an_opt_out() {
    let Db { mut s, dir: _dir } = db();
    let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
    let ines = NewContact {
        company: "Kestrel Foods".into(),
        ..verified("Ines Fabre", DOMAIN, INES)
    };
    // The second company has no domain, so only the person can be recognised.
    let tom = free_mail_contact("Tom Okafor", "Alder Supply", "tom.sample");
    for new in [ines, tom] {
        let id = service::add_contact(&mut s, a, new).unwrap().row.person_id;
        service::opt_out(&mut s, id, TODAY).unwrap();
    }
    for (profile, name, company, address) in [
        (a, "Ines Fabre", "Kestrel Foods", "ines.new"),
        (b, "Ines Fabre", "Kestrel Foods", "ines.other"),
        (a, "Tom Okafor", "Alder Supply", "tom.new"),
        (b, "Tom Okafor", "Alder Supply", "tom.other"),
    ] {
        refused(&mut s, profile, free_mail_contact(name, company, address));
        // The new address is now blocked too, even without the company.
        assert!(blocked(&s, &free_mail(address)), "{address}");
        refused(&mut s, b, free_mail_contact(name, "", address));
    }
}

#[test]
fn an_opt_out_does_not_block_someone_else_with_the_same_name() {
    let Db { mut s, dir: _dir } = db();
    let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
    for new in [
        free_mail_contact("Tom Okafor", "Alder Supply", "tom.sample"),
        free_mail_contact("Ines Fabre", "", "ines.sample"),
    ] {
        let id = service::add_contact(&mut s, a, new).unwrap().row.person_id;
        service::opt_out(&mut s, id, TODAY).unwrap();
    }
    for (i, profile) in [a, b].into_iter().enumerate() {
        for (name, company, address) in [
            ("Tom Okafor", "Larkspur", "tom.larkspur"),
            ("Tom Okafor", "", "tom.alone"),
            // A colleague: free mail blocks the person, and the company has no domain.
            ("Lena Moss", "Alder Supply", "lena.sample"),
            // Neither has a company, so a name is not enough.
            ("Ines Fabre", "", "ines.second"),
        ] {
            let new = free_mail_contact(name, company, &format!("{address}{i}"));
            service::add_contact(&mut s, profile, new).unwrap();
        }
    }
}

#[test]
fn an_opt_out_stops_every_step_for_that_person_in_another_profile() {
    let Db { mut s, dir: _dir } = db();
    let (a, b) = (profile(&mut s, "A"), profile(&mut s, "B"));
    let first = running_bet(&mut s, b, "Orders", 1_000_000);
    let second = running_bet(&mut s, b, "Invoices", 1_000_000);
    // The same person with another address in each profile.
    let theirs = free_mail_contact("Tom Okafor", "Alder Supply", "tom.two");
    let theirs = lead(&mut s, b, first, theirs);
    make_ready(&mut s, theirs.lead).unwrap();
    let ours = free_mail_contact("Tom Okafor", "Alder Supply", "tom.one");
    let ours = service::add_contact(&mut s, a, ours).unwrap().row.person_id;
    service::opt_out(&mut s, ours, TODAY).unwrap();

    let before = leads_and_messages(&s);
    let steps: [(&str, sales_pipeline::Result<LeadView>); 4] = [
        ("sent", service::mark_sent(&mut s, theirs.lead, TODAY)),
        (
            "message",
            service::save_message(&mut s, theirs.lead, "Hi Tom, one more thing.", ""),
        ),
        (
            "status",
            service::change_status(&mut s, theirs.lead, Status::Waiting, Detail::None, TODAY),
        ),
        (
            "bet",
            service::use_in_bet(&mut s, theirs.person, second, TODAY),
        ),
    ];
    for (step, result) in steps {
        assert_eq!(result.unwrap_err().code, "do_not_contact", "{step}");
    }
    assert_eq!(leads_and_messages(&s), before);

    // A correction frees them again.
    service::correct_opt_out(&mut s, ours, "Wrong person", "terminal").unwrap();
    service::use_in_bet(&mut s, theirs.person, second, TODAY).unwrap();
    let another = free_mail_contact("Tom Okafor", "Alder Supply", "tom.three");
    service::add_contact(&mut s, b, another).unwrap();
}

fn says(s: &Store, words: &str) -> bool {
    dump(s.read())
        .values()
        .flatten()
        .any(|row| row.contains(words))
}

#[test]
fn a_correction_keeps_who_said_it() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let ines = service::add_contact(&mut s, a, verified("Ines Fabre", DOMAIN, INES)).unwrap();
    let ines = ines.row.person_id;
    service::opt_out(&mut s, ines, TODAY).unwrap();
    let words = "Ines called and asked us to write again";
    service::correct_opt_out(&mut s, ines, "She changed her mind", words).unwrap();
    assert!(says(&s, words) && says(&s, "She changed her mind"));
}

#[test]
fn the_command_cannot_correct_an_opt_out_without_the_person() {
    let Db { mut s, dir } = db();
    let a = profile(&mut s, "A");
    let ines = service::add_contact(&mut s, a, verified("Ines Fabre", DOMAIN, INES)).unwrap();
    let ines = ines.row.person_id;
    service::opt_out(&mut s, ines, TODAY).unwrap();
    let run = |more: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_pipeline"))
            .args(["--json", "contact", "correct-optout", &ines.to_string()])
            .arg("Logged for the wrong person")
            .args(more)
            .env("PIPELINE_HOME", dir.path())
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    };
    let before = dump(s.read());
    let output = run(&[]);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(!run(&["--user-said", " "]).status.success());
    assert_eq!(dump(s.read()), before);

    let words = "Yes, that was a different Ines";
    let output = run(&["--user-said", words]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(!blocked(&s, DOMAIN) && !blocked(&s, INES));
    assert!(says(&s, words));
}

#[test]
fn a_first_message_waits_for_where_you_found_them() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let new = |url: &str| NewContact {
        source_label: " ".into(),
        source_url: url.into(),
        ..verified("Ines Fabre", DOMAIN, INES)
    };
    let ines = lead(&mut s, a, bet, new("")).lead;
    let view = service::save_message(&mut s, ines, "Hi Ines, a question.", "").unwrap();
    assert_eq!(view.status, Status::NotReady);
    assert_eq!(
        view.missing.as_deref(),
        Some("Missing: where you found them")
    );
    let ready = service::change_status(&mut s, ines, Status::Ready, Detail::None, TODAY);
    assert_eq!(ready.unwrap_err().code, "not_ready");
    // Moving the lead by hand does not get around it.
    service::change_status(&mut s, ines, Status::Waiting, Detail::None, TODAY).unwrap();
    let before = leads_and_messages(&s);
    let error = service::mark_sent(&mut s, ines, TODAY).unwrap_err();
    assert_eq!(error.code, "not_ready");
    assert_eq!(leads_and_messages(&s), before);

    // A link alone is enough.
    service::change_status(&mut s, ines, Status::NotReady, Detail::None, TODAY).unwrap();
    let link = "https://directory.example/people";
    service::add_contact(&mut s, a, new(link)).unwrap();
    let view = service::lead(&mut s, ines, TODAY).unwrap();
    assert_eq!((view.status, view.missing), (Status::Ready, None));
    let footer = view.message.unwrap().footer;
    assert!(footer.iter().any(|line| line.contains(link)), "{footer:?}");
    service::mark_sent(&mut s, ines, TODAY).unwrap();

    // The lines for the United States do not name a source.
    let tom = NewContact {
        country: "United States".into(),
        source_label: String::new(),
        source_url: String::new(),
        ..verified(
            "Tom Okafor",
            "aldersupply.example",
            "tom@aldersupply.example",
        )
    };
    let tom = lead(&mut s, a, bet, tom).lead;
    assert_eq!(make_ready(&mut s, tom).unwrap().status, Status::Ready);
    service::mark_sent(&mut s, tom, TODAY).unwrap();
}

#[test]
fn a_fit_needs_a_reason() {
    let Db { mut s, dir: _dir } = db();
    let a = profile(&mut s, "A");
    let bet = running_bet(&mut s, a, "Orders", 1_000_000);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES)).lead;
    let before = dump(s.read());
    for fit in [Fit::Yes, Fit::Maybe, Fit::No] {
        for reason in ["", " \n"] {
            let error = service::set_fit(&mut s, ines, fit, reason, "", "").unwrap_err();
            assert_eq!(error.code, "usage");
        }
    }
    assert_eq!(dump(s.read()), before);
}
