//! Rules found missing in a review: opt-outs, bounces, colleagues, companies and next steps.

mod common;

use common::*;
use jiff::civil::date;
use jiff::{SignedDuration, Timestamp};
use sales_pipeline::model::*;
use sales_pipeline::{service, store::Store};

const DOMAIN: &str = "kestrelfoods.example";
const INES: &str = "ines@kestrelfoods.example";
const OWEN: &str = "owen@kestrelfoods.example";

/// Built at run time, because files here may only contain reserved addresses. Nothing is sent.
fn free_mail(name: &str) -> String {
    format!("{name}@{}", "gmail.com")
}

fn at_company(name: &str, company: &str, domain: Option<&str>, email: &str) -> NewContact {
    NewContact {
        company: company.into(),
        ..person(name, domain, vec![route(email, CheckResult::Valid)])
    }
}

fn setup(s: &mut Store) -> (i64, i64) {
    let a = profile(s, "A");
    (a, running_bet(s, a, "Orders", 1_000_000))
}

fn row(s: &Store, lead: i64) -> Lead {
    sales_pipeline::store::leads::lead(s.read(), lead)
        .unwrap()
        .unwrap()
}

fn missing(s: &mut Store, lead: i64) -> Option<String> {
    service::lead(s, lead, TODAY).unwrap().missing
}

#[test]
fn an_opt_out_without_a_company_domain_blocks_the_domain_of_the_address() {
    let Db { mut s, dir: _dir } = db();
    let (a, bet) = setup(&mut s);
    let ines = at_company(
        "Ines Fabre",
        "Kestrel Foods",
        None,
        "ines@mail.kestrelfoods.example",
    );
    let ines = service::add_contact(&mut s, a, ines).unwrap().row.person_id;
    let owen = lead(
        &mut s,
        a,
        bet,
        at_company("Owen Achterberg", "", None, OWEN),
    )
    .lead;
    make_ready(&mut s, owen).unwrap();
    service::opt_out(&mut s, ines, TODAY).unwrap();
    assert!(blocked(&s, DOMAIN));
    assert_eq!(status(&s, owen), Status::Closed);
    let tom = at_company("Tom Okafor", "", None, "tom@kestrelfoods.example");
    let error = service::add_contact(&mut s, a, tom).unwrap_err();
    assert_eq!(error.code, "do_not_contact");

    let noel = at_company("Noel Quist", "Larkspur", None, &free_mail("noel.sample"));
    let noel = service::add_contact(&mut s, a, noel).unwrap().row.person_id;
    service::opt_out(&mut s, noel, TODAY).unwrap();
    assert!(!blocked(&s, "gmail.com"));
}

#[test]
fn a_bounced_address_is_not_an_opt_out() {
    let Db { mut s, dir: _dir } = db();
    let (a, _) = setup(&mut s);
    let b = profile(&mut s, "B");
    let new = || at_company("Ines Fabre", "Kestrel Foods", Some(DOMAIN), INES);
    let ines = service::add_contact(&mut s, a, new())
        .unwrap()
        .row
        .person_id;
    let copy = service::add_contact(&mut s, b, new())
        .unwrap()
        .row
        .person_id;
    service::mark_bounced(&mut s, ines, INES, TODAY).unwrap();

    let second = "ines.fabre@kestrelfoods.example";
    for profile in [a, b] {
        let both = NewContact {
            routes: vec![
                route(INES, CheckResult::Valid),
                route(second, CheckResult::Valid),
            ],
            ..new()
        };
        let view = service::add_contact(&mut s, profile, both).unwrap();
        assert!([ines, copy].contains(&view.row.person_id));
        assert_ne!(view.row.state, ContactState::DoNotContact);
        let results: Vec<CheckResult> = view.routes.iter().map(|route| route.result).collect();
        assert_eq!(results, [CheckResult::Invalid, CheckResult::Valid]);
    }
    assert!(!blocked(&s, second) && !blocked(&s, DOMAIN));
    assert_eq!(
        count(&s, "SELECT count(*) FROM suppressions WHERE kind='optout'"),
        0
    );

    // It is still a bounce after an opt-out was corrected.
    service::opt_out(&mut s, ines, TODAY).unwrap();
    service::correct_opt_out(&mut s, ines, "Wrong person", "terminal").unwrap();
    let view = service::add_contact(&mut s, a, new()).unwrap();
    assert_eq!(view.routes[0].result, CheckResult::Invalid);
}

#[test]
fn only_a_bounce_moves_a_conversation_back_to_not_ready() {
    for to in [
        Status::Waiting,
        Status::Replied,
        Status::Meeting,
        Status::Snoozed,
    ] {
        let Db { mut s, dir: _dir } = db();
        let (a, bet) = setup(&mut s);
        let unchecked = || {
            person(
                "Ines Fabre",
                Some(DOMAIN),
                vec![route(INES, CheckResult::Unchecked)],
            )
        };
        let ines = lead(&mut s, a, bet, unchecked());
        let detail = match to {
            Status::Meeting => Detail::Meeting {
                on: Some(date(2027, 1, 14)),
            },
            Status::Snoozed => Detail::Snooze {
                until: Some(date(2027, 2, 1)),
            },
            _ => Detail::None,
        };
        service::change_status(&mut s, ines.lead, to, detail, TODAY).unwrap();
        let before = row(&s, ines.lead);
        service::add_contact(&mut s, a, unchecked()).unwrap();
        service::save_message(&mut s, ines.lead, "Hi Ines.", "").unwrap();
        assert_eq!(row(&s, ines.lead), before);
        service::mark_bounced(&mut s, ines.person, INES, TODAY).unwrap();
        assert_eq!(status(&s, ines.lead), Status::NotReady);
    }
}

/// Ines holds the company's place; Owen is complete and waits.
fn two_colleagues(s: &mut Store) -> (i64, Ids, Ids) {
    let (a, bet) = setup(s);
    let ines = lead(s, a, bet, verified("Ines Fabre", DOMAIN, INES));
    let owen = lead(s, a, bet, verified("Owen Achterberg", DOMAIN, OWEN));
    make_ready(s, ines.lead).unwrap();
    service::save_message(s, owen.lead, "Hi Owen, a question.", "").unwrap();
    assert_eq!(status(s, owen.lead), Status::NotReady);
    (a, ines, owen)
}

#[test]
fn a_complete_colleague_waits_and_then_becomes_ready() {
    type Leave = fn(&mut Store, Ids);
    let ways: [Leave; 5] = [
        |s, ines| {
            service::change_status(s, ines.lead, Status::Closed, Detail::NoResponse, TODAY)
                .unwrap();
        },
        |s, ines| {
            service::change_status(s, ines.lead, Status::NotReady, Detail::None, TODAY).unwrap();
        },
        |s, ines| service::delete_person(s, ines.person).unwrap(),
        |s, ines| {
            service::set_fit(s, ines.lead, Fit::No, "Sells to consumers", "", "").unwrap();
        },
        |s, ines| service::mark_bounced(s, ines.person, INES, TODAY).unwrap(),
    ];
    for leave in ways {
        let Db { mut s, dir: _dir } = db();
        let (a, ines, owen) = two_colleagues(&mut s);
        let waits = "Waiting for Ines Fabre at the same company";
        assert_eq!(missing(&mut s, owen.lead).as_deref(), Some(waits));
        let board = service::board(&mut s, a).unwrap();
        let card = board.cards.iter().find(|card| card.lead_id == owen.lead);
        assert_eq!(card.unwrap().missing.as_deref(), Some(waits));
        leave(&mut s, ines);
        assert_eq!(status(&s, owen.lead), Status::Ready);
        assert_eq!(missing(&mut s, owen.lead), None);
    }
}

#[test]
fn a_lead_closed_by_time_makes_room_and_undo_takes_the_place_back() {
    let Db { mut s, dir: _dir } = db();
    let (a, ines, owen) = two_colleagues(&mut s);
    service::mark_sent(&mut s, ines.lead, TODAY).unwrap();
    s.write(|tx| {
        tx.execute("UPDATE leads SET sent_count=3 WHERE id=?1", [ines.lead])?;
        Ok(())
    })
    .unwrap();
    service::today(&mut s, a, date(2027, 3, 1)).unwrap();
    assert_eq!(status(&s, ines.lead), Status::Closed);
    assert_eq!(status(&s, owen.lead), Status::Ready);

    service::undo(&mut s, a).unwrap();
    assert_eq!(status(&s, ines.lead), Status::Ready);
    assert_eq!(status(&s, owen.lead), Status::NotReady);
}

#[test]
fn a_company_stays_one_when_its_domain_arrives_later() {
    let Db { mut s, dir: _dir } = db();
    let (a, _) = setup(&mut s);
    let add = |s: &mut Store, name: &str, domain: Option<&str>, email: &str| {
        let new = at_company(name, "Kestrel Foods", domain, email);
        service::add_contact(s, a, new).unwrap()
    };
    let first = add(&mut s, "Ines Fabre", None, &free_mail("ines.sample"));
    assert_eq!(first.domain, None);
    let same = add(&mut s, "Ines Fabre", Some(DOMAIN), INES);
    assert_eq!(same.row.person_id, first.row.person_id);
    assert_eq!(same.domain.as_deref(), Some(DOMAIN));
    add(&mut s, "Owen Achterberg", None, &free_mail("owen.sample"));
    assert_eq!(count(&s, "SELECT count(*) FROM companies"), 1);

    let other = "ines@kestrelfoods-north.example";
    let other = add(
        &mut s,
        "Ines Fabre",
        Some("kestrelfoods-north.example"),
        other,
    );
    assert_ne!(other.row.person_id, first.row.person_id);
    assert_eq!(count(&s, "SELECT count(*) FROM companies"), 2);
}

#[test]
fn a_message_before_a_call_keeps_the_meeting() {
    let Db { mut s, dir: _dir } = db();
    let (a, bet) = setup(&mut s);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES)).lead;
    make_ready(&mut s, ines).unwrap();
    let on = Some(date(2027, 1, 14));
    service::change_status(&mut s, ines, Status::Meeting, Detail::Meeting { on }, TODAY).unwrap();
    let sent = service::mark_sent(&mut s, ines, TODAY).unwrap();
    assert_eq!((sent.status, sent.due_on), (Status::Meeting, on));
    assert_eq!(row(&s, ines).sent_count, 1);
}

#[test]
fn a_forgotten_request_does_not_count_as_working() {
    let Db { mut s, dir: _dir } = db();
    let (a, _) = setup(&mut s);
    let ask = NewRequest {
        action: RequestAction::FindMore,
        person_id: None,
        campaign_id: None,
        text: String::new(),
    };
    service::request_add(&mut s, a, ask).unwrap();
    let old = Timestamp::now() - SignedDuration::from_secs(601);
    service::request_claim(&mut s, old).unwrap().unwrap();
    assert_eq!(
        service::state(&mut s, a, TODAY).unwrap().agent,
        AgentState::Away
    );
}

#[test]
fn fit_no_closes_an_active_lead_and_one_undo_restores_it() {
    let Db { mut s, dir: _dir } = db();
    let (a, ines, owen) = two_colleagues(&mut s);
    service::mark_sent(&mut s, ines.lead, TODAY).unwrap();
    let before = (row(&s, ines.lead), row(&s, owen.lead));
    let no = |s: &mut Store, lead| service::set_fit(s, lead, Fit::No, "Too small", "", "").unwrap();
    let view = no(&mut s, ines.lead);
    assert_eq!(view.status, Status::Closed);
    assert_eq!(view.close_reason.as_deref(), Some("Not a fit"));
    service::undo(&mut s, a).unwrap();
    assert_eq!(row(&s, ines.lead), before.0);
    assert_eq!(status(&s, owen.lead), Status::NotReady);
    assert_eq!(no(&mut s, owen.lead).status, Status::NotReady);
}

#[test]
fn a_saved_next_step_ends_with_the_status_or_a_message() {
    type Change = fn(&mut Store, i64);
    let changes: [Change; 2] = [
        |s, lead| {
            service::change_status(s, lead, Status::Replied, Detail::None, TODAY).unwrap();
        },
        |s, lead| {
            service::mark_sent(s, lead, TODAY).unwrap();
        },
    ];
    for change in changes {
        let Db { mut s, dir: _dir } = db();
        let (a, bet) = setup(&mut s);
        let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES)).lead;
        make_ready(&mut s, ines).unwrap();
        s.write(|tx| {
            tx.execute("UPDATE leads SET next_step='Call the front desk'", [])?;
            Ok(())
        })
        .unwrap();
        change(&mut s, ines);
        assert_eq!(row(&s, ines).next_step, "");
    }
}

#[test]
fn an_opt_out_is_corrected_from_any_profile() {
    let Db { mut s, dir: _dir } = db();
    let (a, _) = setup(&mut s);
    let b = profile(&mut s, "B");
    let new = |mail: &str| at_company("Tom Okafor", "Alder Supply", None, &free_mail(mail));
    let ours = service::add_contact(&mut s, a, new("tom.one"))
        .unwrap()
        .row
        .person_id;
    let theirs = service::add_contact(&mut s, b, new("tom.two"))
        .unwrap()
        .row
        .person_id;
    service::opt_out(&mut s, ours, TODAY).unwrap();
    service::correct_opt_out(&mut s, theirs, "Wrong person", "terminal").unwrap();
    for id in [ours, theirs] {
        let view = service::contact(&mut s, id).unwrap();
        assert_eq!(view.row.state, ContactState::NoBet);
        assert_eq!(view.opted_out_on, None);
    }
    assert!(!blocked(&s, &free_mail("tom.one")));
}

#[test]
fn a_correction_leaves_a_colleagues_own_opt_out() {
    let Db { mut s, dir: _dir } = db();
    let (a, _) = setup(&mut s);
    let ines = service::add_contact(&mut s, a, verified("Ines Fabre", DOMAIN, INES)).unwrap();
    let owen = service::add_contact(&mut s, a, verified("Owen Achterberg", DOMAIN, OWEN)).unwrap();
    for id in [ines.row.person_id, owen.row.person_id] {
        service::opt_out(&mut s, id, TODAY).unwrap();
    }
    service::correct_opt_out(&mut s, ines.row.person_id, "Wrong person", "terminal").unwrap();
    let owen = service::contact(&mut s, owen.row.person_id).unwrap();
    assert_eq!(owen.row.state, ContactState::DoNotContact);
}

#[test]
fn reopening_a_closed_lead_starts_with_a_first_message() {
    let Db { mut s, dir: _dir } = db();
    let (a, bet) = setup(&mut s);
    let ines = lead(&mut s, a, bet, verified("Ines Fabre", DOMAIN, INES)).lead;
    make_ready(&mut s, ines).unwrap();
    service::mark_sent(&mut s, ines, TODAY).unwrap();
    service::change_status(&mut s, ines, Status::Closed, Detail::NoResponse, TODAY).unwrap();
    let view = make_ready(&mut s, ines).unwrap();
    assert_eq!(view.message.unwrap().kind, MessageKind::First);
    // They were still contacted once.
    assert_eq!(service::bets(&mut s, a).unwrap().bets[0].contacted, 1);
}

#[test]
fn a_bet_can_be_changed_without_its_budget_or_state() {
    let Db { mut s, dir: _dir } = db();
    let (a, bet) = setup(&mut s);
    suggested_bet(&mut s, a, "Invoices");
    let before = service::bets(&mut s, a).unwrap().bets.remove(0);
    let new = |title: &str| NewBet {
        title: title.into(),
        buyer: "Head of finance".into(),
        ..NewBet::default()
    };
    for title in [" ", "Invoices"] {
        let error = service::update_bet(&mut s, bet, new(title)).unwrap_err();
        assert_eq!(error.code, "usage");
    }
    let view = service::update_bet(&mut s, bet, new("Returns")).unwrap();
    assert_eq!(
        (view.title.as_str(), view.buyer.as_str()),
        ("Returns", "Head of finance")
    );
    assert_eq!((view.state, view.budget), (before.state, before.budget));
    assert!(service::undo(&mut s, a).is_err());
}

#[test]
fn a_known_address_does_not_rename_its_owner() {
    let Db { mut s, dir: _dir } = db();
    let (a, _) = setup(&mut s);
    let add = |s: &mut Store, name: &str| {
        service::add_contact(s, a, at_company(name, "Kestrel Foods", None, INES))
    };
    let ines = add(&mut s, "Ines Fabre").unwrap().row.person_id;
    let error = add(&mut s, "Gareth Vance").unwrap_err();
    assert!(error.message.contains("belongs to Ines Fabre"));
    let longer = add(&mut s, "Ines M. Fabre").unwrap().row;
    assert_eq!(
        (longer.person_id, longer.name.as_str()),
        (ines, "Ines M. Fabre")
    );
}

#[test]
fn a_colleague_at_an_opted_out_company_shows_that_reason() {
    let Db { mut s, dir: _dir } = db();
    let (a, bet) = setup(&mut s);
    let ines = at_company("Ines Fabre", "Kestrel Foods", Some(DOMAIN), INES);
    let ines = lead(&mut s, a, bet, ines).person;
    let owen = at_company("Owen Achterberg", "Kestrel Foods", Some(DOMAIN), OWEN);
    let owen = lead(&mut s, a, bet, owen).lead;
    service::change_status(&mut s, owen, Status::NotReady, Detail::None, TODAY).unwrap();
    service::opt_out(&mut s, ines, TODAY).unwrap();
    let text = Some("On the do-not-contact list".to_string());
    assert_eq!(status(&s, owen), Status::NotReady);
    assert_eq!(missing(&mut s, owen), text);
    let cards = service::board(&mut s, a).unwrap().cards;
    assert_eq!(
        cards
            .iter()
            .find(|card| card.lead_id == owen)
            .unwrap()
            .missing,
        text
    );
}

#[test]
fn dates_requests_and_guesses_are_kept_safe() {
    let Db { mut s, dir: _dir } = db();
    let (a, bet) = setup(&mut s);
    let ines = lead(&mut s, a, bet, at_company("Ines Fabre", "", None, INES)).lead;
    make_ready(&mut s, ines).unwrap();
    let until = Some(TODAY);
    let error = service::change_status(
        &mut s,
        ines,
        Status::Snoozed,
        Detail::Snooze { until },
        TODAY,
    )
    .unwrap_err();
    assert_eq!(error.message, "Choose a date after today.");

    service::set_fit(
        &mut s,
        ines,
        Fit::Yes,
        "Fits",
        "Orders by hand",
        "Runs orders",
    )
    .unwrap();
    let view = service::set_fit(&mut s, ines, Fit::Maybe, "Small", "", "").unwrap();
    assert_eq!(
        (view.guess.as_str(), view.why_person.as_str()),
        ("Orders by hand", "Runs orders")
    );

    let request = service::request_add(
        &mut s,
        a,
        NewRequest {
            action: RequestAction::FindMore,
            person_id: None,
            campaign_id: Some(bet),
            text: String::new(),
        },
    )
    .unwrap();
    service::request_finish(&mut s, request, true, "Done").unwrap();
    let error = service::request_finish(&mut s, request, false, "Again").unwrap_err();
    assert_eq!(error.message, "That request is already finished.");
}
