//! Rules that protect who is contacted, when, and what may be spent.

use jiff::{
    ToSpan,
    civil::{Date, date},
};
use sales_pipeline::model::*;
use sales_pipeline::rules::*;

const TODAY: Date = date(2027, 1, 12);
const ALL: [Status; 7] = [
    Status::NotReady,
    Status::Ready,
    Status::Waiting,
    Status::Replied,
    Status::Meeting,
    Status::Snoozed,
    Status::Closed,
];

fn lead(status: Status) -> Lead {
    Lead {
        id: 1,
        campaign_id: 1,
        person_id: 1,
        status,
        status_since: date(2027, 1, 4),
        fit: Fit::Yes,
        fit_reason: "Opened a second site".into(),
        why_person: String::new(),
        guess: String::new(),
        next_step: String::new(),
        due_on: None,
        skip_until: None,
        snoozed_from: (status == Status::Snoozed).then_some(Status::Waiting),
        sent_count: 1,
        close_reason: None,
        deal_minor: None,
        deal_currency: None,
    }
}

fn person(country: &str) -> Person {
    Person {
        id: 1,
        profile_id: 1,
        company_id: Some(1),
        name: "Owen Achterberg".into(),
        role: "Operations Director".into(),
        city: String::new(),
        country: country.into(),
        source_label: "Company news".into(),
        source_url: "https://kestrelfoods.example/news".into(),
        found_on: date(2027, 1, 4),
    }
}

fn email(result: CheckResult) -> Route {
    Route {
        id: 1,
        person_id: 1,
        kind: RouteKind::Email,
        value: "owen@kestrelfoods.example".into(),
        result,
        checked_on: Some(date(2027, 1, 5)),
        consent_source: None,
        consent_on: None,
    }
}

fn rule(country: &str, result: CountryResult) -> CountryRule {
    CountryRule {
        country: country.into(),
        address: AddressKind::Named,
        result,
        conditions: vec![],
        lines: vec!["{postal_address}".into()],
        source_url: "https://regulator.example/email".into(),
        checked_on: date(2027, 1, 2),
        note: String::new(),
    }
}

/// Invented rules, so these tests do not depend on the shipped file.
fn rules() -> CountryRules {
    CountryRules {
        rules: vec![
            rule("Ireland", CountryResult::Allowed),
            rule("Germany", CountryResult::ConsentNeeded),
            rule("Norway", CountryResult::Unknown),
        ],
    }
}

fn signal(dated_on: Date) -> Signal {
    Signal {
        id: 1,
        company_id: 1,
        fact: "Opened a second warehouse.".into(),
        label: "Company news".into(),
        url: "https://kestrelfoods.example/news".into(),
        dated_on,
        checked_on: TODAY,
    }
}

#[test]
fn working_days_skip_weekends() {
    for (from, n, expected) in [
        (date(2027, 1, 12), 4, date(2027, 1, 18)), // Tuesday to Monday
        (date(2027, 1, 15), 5, date(2027, 1, 22)), // Friday to Friday
        (date(2027, 1, 16), 1, date(2027, 1, 18)), // from a Saturday
        (date(2027, 1, 11), 4, date(2027, 1, 15)), // no weekend between
    ] {
        assert_eq!(add_working_days(from, n), expected, "{n} after {from}");
    }
}

#[test]
fn ready_needs_a_verified_email() {
    for result in [
        CheckResult::Unchecked,
        CheckResult::CatchAll,
        CheckResult::Risky,
        CheckResult::Unknown,
    ] {
        let found = missing(
            &lead(Status::NotReady),
            &person("Ireland"),
            &[email(result)],
            true,
            &rules(),
        );
        assert_eq!(found, Some(Missing::VerifiedEmail), "{result:?}");
    }
    let error = change(
        &lead(Status::NotReady),
        Status::Ready,
        &Detail::None,
        Some(&Missing::VerifiedEmail),
        TODAY,
    )
    .unwrap_err();
    assert_eq!(error.code, "not_ready");
    let message = error.message.to_lowercase();
    assert!(message.contains("verified email"), "{message}");
}

#[test]
fn missing_names_the_one_item_left() {
    let ok = lead(Status::NotReady);
    let ireland = person("Ireland");
    let valid = [email(CheckResult::Valid)];
    assert_eq!(missing(&ok, &ireland, &valid, true, &rules()), None);
    assert_eq!(
        missing(&ok, &ireland, &valid, false, &rules()),
        Some(Missing::Message)
    );
    assert_eq!(
        missing(&ok, &ireland, &[], true, &rules()),
        Some(Missing::Route)
    );
    let poor = Lead {
        fit: Fit::No,
        ..ok.clone()
    };
    assert_eq!(
        missing(&poor, &ireland, &valid, true, &rules()),
        Some(Missing::Fit)
    );
    let maybe = Lead {
        fit: Fit::Maybe,
        ..ok.clone()
    };
    assert_eq!(missing(&maybe, &ireland, &valid, true, &rules()), None);
    // An address known to be dead is never enough.
    let dead = [email(CheckResult::Invalid)];
    assert!(missing(&ok, &ireland, &dead, true, &rules()).is_some());
}

#[test]
fn any_status_can_change_to_any_other() {
    for from in ALL {
        for to in ALL.into_iter().filter(|to| *to != from) {
            let detail = match to {
                Status::Replied => Detail::Reply {
                    kind: ReplyKind::Question,
                    text: "How does it handle refunds?".into(),
                    until: None,
                },
                Status::Meeting => Detail::Meeting {
                    on: Some(date(2027, 1, 14)),
                },
                Status::Snoozed => Detail::Snooze {
                    until: Some(date(2027, 2, 1)),
                },
                Status::Closed => Detail::NoResponse,
                _ => Detail::None,
            };
            let after = change(&lead(from), to, &detail, None, TODAY)
                .unwrap_or_else(|e| panic!("{from:?} to {to:?}: {e}"));
            assert_eq!(after.status, to, "from {from:?}");
            assert_eq!(after.status_since, TODAY, "{from:?} to {to:?}");
        }
    }
}

#[test]
fn only_ready_is_refused_while_something_is_missing() {
    for to in ALL.into_iter().filter(|to| *to != Status::NotReady) {
        let after = change(
            &lead(Status::NotReady),
            to,
            &Detail::None,
            Some(&Missing::Message),
            TODAY,
        );
        assert_eq!(after.is_err(), to == Status::Ready, "{to:?}");
    }
}

#[test]
fn moving_to_waiting_by_hand_does_not_count_as_a_message() {
    let after = change(
        &lead(Status::Replied),
        Status::Waiting,
        &Detail::None,
        None,
        TODAY,
    )
    .unwrap();
    assert_eq!(after.sent_count, 1);
    assert!(after.due_on.is_some_and(|due| due > TODAY));
}

#[test]
fn first_message_and_follow_ups_set_the_next_date() {
    let ready = Lead {
        sent_count: 0,
        ..lead(Status::Ready)
    };
    let first = mark_sent(&ready, MessageKind::First, TODAY).unwrap();
    assert_eq!((first.status, first.sent_count), (Status::Waiting, 1));
    assert_eq!(first.due_on, Some(date(2027, 1, 18)));

    let second = mark_sent(&first, MessageKind::Followup, date(2027, 1, 18)).unwrap();
    assert_eq!((second.status, second.sent_count), (Status::Waiting, 2));
    assert_eq!(second.due_on, Some(date(2027, 1, 25)));

    let third = mark_sent(&second, MessageKind::Followup, date(2027, 1, 25)).unwrap();
    assert_eq!((third.status, third.sent_count), (Status::Waiting, 3));
    assert_eq!(third.due_on, Some(date(2027, 2, 1)));
}

#[test]
fn a_third_follow_up_is_refused() {
    let done = Lead {
        sent_count: 3,
        ..lead(Status::Waiting)
    };
    assert!(mark_sent(&done, MessageKind::Followup, TODAY).is_err());
}

#[test]
fn an_answer_starts_the_follow_ups_again() {
    let replied = Lead {
        sent_count: 3,
        ..lead(Status::Replied)
    };
    let after = mark_sent(&replied, MessageKind::Answer, TODAY).unwrap();
    assert_eq!(after.status, Status::Waiting);
    assert_eq!(after.due_on, Some(date(2027, 1, 18)));
    assert_eq!(after.sent_count, 1);
}

#[test]
fn no_response_closes_only_after_the_last_wait() {
    let waiting = |sent_count, due_on| Lead {
        sent_count,
        due_on: Some(due_on),
        ..lead(Status::Waiting)
    };
    let closed = sweep(&waiting(3, date(2027, 1, 11)), TODAY).unwrap();
    assert_eq!(closed.status, Status::Closed);
    assert_eq!(closed.close_reason.as_deref(), Some("No response"));
    // The due date is the last day to hear back.
    assert_eq!(sweep(&waiting(3, TODAY), TODAY), None);
    // A follow-up is still owed.
    assert_eq!(sweep(&waiting(2, date(2027, 1, 11)), TODAY), None);
}

#[test]
fn snoozed_leads_come_back_on_their_date() {
    let until = |due_on| Lead {
        due_on,
        ..lead(Status::Snoozed)
    };
    let back = sweep(&until(Some(TODAY)), TODAY).unwrap();
    assert_eq!(back.status, Status::Waiting);
    assert_eq!(sweep(&until(Some(date(2027, 1, 13))), TODAY), None);
    assert_eq!(sweep(&until(None), TODAY), None);
}

#[test]
fn a_reason_to_talk_now_is_at_most_90_days_old() {
    for (age, expected) in [(0, true), (90, true), (91, false), (-1, false)] {
        let signals = [signal(TODAY - age.days())];
        assert_eq!(has_reason_now(&signals, TODAY), expected, "{age} days old");
    }
    assert!(!has_reason_now(&[], TODAY));
}

#[test]
fn domains_become_the_registrable_domain() {
    for (input, expected) in [
        ("https://www.Shop.Example.co.uk/x", "example.co.uk"),
        ("KestrelFoods.example", "kestrelfoods.example"),
        (
            "http://jobs.kestrelfoods.example:8080/a?b#c",
            "kestrelfoods.example",
        ),
    ] {
        assert_eq!(normalize_domain(input).unwrap(), expected, "{input}");
    }
    for bad in ["", "   ", "localhost", "co.uk"] {
        assert!(normalize_domain(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn free_mail_is_shared_and_a_company_is_not() {
    for shared in ["gmail.com", "outlook.com", "yahoo.com"] {
        assert!(is_shared_domain(shared), "{shared}");
    }
    assert!(!is_shared_domain("kestrelfoods.example"));
}

#[test]
fn money_is_read_exactly() {
    assert_eq!(parse_usd("3.50").unwrap(), 3_500_000);
    assert_eq!(parse_usd("10").unwrap(), 10_000_000);
    assert_eq!(parse_usd("0.000001").unwrap(), 1);
    // Needs exact decimal arithmetic.
    assert_eq!(parse_usd("1.100001").unwrap(), 1_100_001);
    for bad in [
        "0",
        "-1",
        "1.0000001",
        "1e3",
        "0.00",
        "",
        "NaN",
        "99999999999999999999",
    ] {
        assert!(parse_usd(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn an_unlisted_country_blocks() {
    let rules = rules();
    assert_eq!(rules.email("Atlantis", true), Permission::Unknown);
    assert_eq!(
        CountryRules::default().email("Ireland", true),
        Permission::Unknown
    );
    // Listed for named addresses only.
    assert_eq!(rules.email("Ireland", false), Permission::Unknown);
    assert!(matches!(
        rules.email("Ireland", true),
        Permission::Allowed { .. }
    ));

    let valid = [email(CheckResult::Valid)];
    let ready = lead(Status::NotReady);
    for (country, expected) in [
        ("Atlantis", Missing::CountryUnknown("Atlantis".into())),
        ("Norway", Missing::CountryUnknown("Norway".into())),
        ("Germany", Missing::CountryConsent("Germany".into())),
    ] {
        assert_eq!(
            missing(&ready, &person(country), &valid, true, &rules),
            Some(expected)
        );
    }
}

#[test]
fn recorded_consent_lifts_the_country_block() {
    let agreed = [Route {
        consent_source: Some("Web form".into()),
        consent_on: Some(date(2027, 1, 10)),
        ..email(CheckResult::Valid)
    }];
    for country in ["Germany", "Atlantis"] {
        assert_eq!(
            missing(
                &lead(Status::NotReady),
                &person(country),
                &agreed,
                true,
                &rules()
            ),
            None,
            "{country}"
        );
    }
}
