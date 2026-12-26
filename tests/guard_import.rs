//! Import from invented 1.x folders: opt-outs first, no duplicates, no guessed owners of an address.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::*;
use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, params};
use sales_pipeline::model::*;
use sales_pipeline::{import, service, store::Store};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const SALT: [u8; 32] = [7; 32];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// How 1.x hashed a domain or address.
fn old_key(value: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(&SALT).unwrap();
    mac.update(value.trim().to_lowercase().as_bytes());
    hex(&mac.finalize().into_bytes())
}

/// A 1.x data folder with one campaign, `studio/spring`.
struct Old {
    dir: TempDir,
}

impl Old {
    fn new() -> Old {
        let dir = temp();
        let campaign = dir.path().join("studio").join("spring");
        std::fs::create_dir_all(&campaign).unwrap();
        let registry = Connection::open(dir.path().join("registry.db")).unwrap();
        registry
            .execute_batch(
                "CREATE TABLE guard (key TEXT PRIMARY KEY, owner TEXT, blocked INTEGER NOT NULL);
                 CREATE TABLE salt (id INTEGER PRIMARY KEY, value BLOB);",
            )
            .unwrap();
        registry
            .execute("INSERT INTO salt VALUES(1,?1)", [&SALT[..]])
            .unwrap();
        let config = json!({
            "profile": "studio", "campaign": "spring", "registry_id": old_key("registry"),
            "owner": "Alex Sample", "sender": "Alex Sample", "signature": "Alex Sample",
            "calendar": "https://calendar.example/alex", "offer": "A tool that reads orders",
            "target": "Distributors", "buyers": ["Head of operations"], "signals": [],
            "exclusions": [], "proof": [], "proof_sources": {}, "holidays": [], "budget_usd": 0,
        });
        std::fs::write(campaign.join("config.json"), config.to_string()).unwrap();
        let old = Old { dir };
        old.crm()
            .execute_batch(
                "CREATE TABLE accounts(domain TEXT PRIMARY KEY,campaign TEXT NOT NULL,record TEXT NOT NULL);
                 CREATE TABLE research (campaign TEXT NOT NULL, request_id TEXT PRIMARY KEY, domain TEXT NOT NULL,
                   operation TEXT NOT NULL, provider TEXT NOT NULL, charged_micro INTEGER,
                   day TEXT NOT NULL, status TEXT NOT NULL, result TEXT, call_id TEXT);",
            )
            .unwrap();
        old
    }

    fn crm(&self) -> Connection {
        Connection::open(self.dir.path().join("studio/spring/crm.db")).unwrap()
    }

    /// Adds a researched company. `changes` replaces fields of the record.
    fn account(&self, domain: &str, changes: Value) {
        let mut record = json!({
            "domain": domain, "campaign": "spring", "profile": "studio", "owner": "Alex Sample",
            "status": "researched", "touches": 0, "suppression": false, "approved": false,
            "expected_value": 0, "disqualifiers": [], "signal_type": "Hiring",
            "fact": "Hiring two order clerks.", "hypothesis": "Orders are typed in by hand.",
            "source_url": format!("https://{domain}/careers"), "signal_date": "2026-12-01",
            "score": 60, "next_action": null, "next_date": null,
            "history": [{"event": "research", "date": "2026-12-02"}],
        });
        for (key, value) in changes.as_object().unwrap() {
            record[key] = value.clone();
        }
        self.crm()
            .execute(
                "INSERT INTO accounts VALUES(?1,'spring',?2)",
                params![domain, record.to_string()],
            )
            .unwrap();
    }

    /// Adds a finished paid lookup, with the answer in the shape 1.x saved.
    fn lookup(&self, domain: &str, operation: &str, output: Value, charged: i64) {
        let id = hex(&Sha256::digest(format!("{domain} {operation} {output}")));
        let result = json!({
            "_treg": {"http_status": 200, "charged_micro": charged, "call_id": "old-call"},
            "result": {"output": output, "_treg": {"served_by": "fixture"}},
        });
        self.crm()
            .execute(
                "INSERT INTO research VALUES('spring',?1,?2,?3,'fixture',?4,'2026-12-03','done',?5,'old-call')",
                params![id, domain, operation, charged, result.to_string()],
            )
            .unwrap();
    }

    fn block(&self, value: &str) {
        Connection::open(self.dir.path().join("registry.db"))
            .unwrap()
            .execute("INSERT INTO guard VALUES(?1,'owner',1)", [old_key(value)])
            .unwrap();
    }

    fn import(&self, s: &mut Store) -> import::ImportReport {
        let plan = import::plan(self.dir.path()).unwrap();
        import::apply(s, &plan).unwrap()
    }
}

fn contact(name: &str) -> Value {
    json!({"contact": name, "role": "Head of operations", "source_url": "https://directory.example/people"})
}

fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            let bytes = std::fs::read(&path).unwrap();
            found.insert(path, bytes);
        }
    }
    found
}

/// The fit and reason of the one lead for this person.
fn fit(s: &Store, name: &str) -> (Fit, String) {
    s.read()
        .query_row(
            "SELECT l.fit, l.fit_reason FROM leads l JOIN people p ON p.id=l.person_id WHERE p.name=?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

fn addresses(s: &Store) -> Vec<(String, String, CheckResult)> {
    s.read()
        .prepare(
            "SELECT p.name, r.value, r.result FROM routes r JOIN people p ON p.id=r.person_id
             WHERE r.kind='email' ORDER BY p.name",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn importing_twice_adds_nothing_and_changes_no_old_file() {
    let old = Old::new();
    old.block("blocked.example");
    old.account(
        "kestrelfoods.example",
        json!({"contacts": [contact("Owen Achterberg")]}),
    );
    old.account(
        "aldersupply.example",
        json!({
            "status": "contacted", "touches": 1, "first_contact": "2026-12-08", "last_touch": "2026-12-08",
            "delivered": true, "approved": false, "contact": "Tom Okafor", "role": "Finance Director",
            "email": "tom@aldersupply.example", "verification": "valid", "verified_date": "2026-12-03",
            "draft": {"body": "Hi Tom, is the new finance system live yet?", "subject": "Invoices"},
            "history": [
                {"event": "research", "date": "2026-12-02"},
                {"event": "contacted", "date": "2026-12-08", "delivered": true,
                 "draft": {"body": "Hi Tom, is the new finance system live yet?", "subject": "Invoices"}},
            ],
        }),
    );
    old.lookup("aldersupply.example", "monitor", json!({"items": []}), 500);
    let before = files(old.dir.path());

    let Db { mut s, dir: _dir } = db();
    let first = old.import(&mut s);
    assert_eq!(first.counts.people, 2);
    assert_eq!(first.counts.companies, 2);
    assert_eq!(count(&s, "SELECT count(*) FROM people"), 2);
    assert_eq!(count(&s, "SELECT count(*) FROM campaign_companies"), 2);
    assert_eq!(count(&s, "SELECT sum(charged_micro) FROM lookups"), 500);
    let once = dump(s.read());

    let second = old.import(&mut s);
    assert_eq!(second.counts, import::ImportCounts::default());
    assert_eq!(dump(s.read()), once);
    assert!(files(old.dir.path()) == before, "the old folder changed");
}

#[test]
fn an_unreadable_registry_stops_the_import() {
    type Damage = fn(&Path);
    let damages: [(&str, Damage); 3] = [
        ("garbage", |p| std::fs::write(p, b"not a database").unwrap()),
        ("missing", |p| std::fs::remove_file(p).unwrap()),
        ("no table", |p| {
            Connection::open(p)
                .unwrap()
                .execute_batch("DROP TABLE guard")
                .unwrap()
        }),
    ];
    for (name, damage) in damages {
        let Db { mut s, dir: _dir } = db();
        let empty = dump(s.read());
        let old = Old::new();
        old.account(
            "kestrelfoods.example",
            json!({"contacts": [contact("Owen Achterberg")]}),
        );
        let plan = import::plan(old.dir.path()).unwrap();
        damage(&old.dir.path().join("registry.db"));

        let error = import::plan(old.dir.path()).unwrap_err();
        assert_eq!(error.code, "import_blocked", "{name}");
        // It can also become unreadable after the summary was shown.
        let error = import::apply(&mut s, &plan).unwrap_err();
        assert_eq!(error.code, "import_blocked", "{name}");
        assert_eq!(dump(s.read()), empty, "{name}");
    }
}

#[test]
fn old_opt_outs_still_block() {
    let old = Old::new();
    old.block("kestrelfoods.example");
    old.block("tom@aldersupply.example");
    let Db { mut s, dir: _dir } = db();
    assert_eq!(old.import(&mut s).counts.blocked, 2);

    assert!(blocked(&s, "kestrelfoods.example") && blocked(&s, "tom@aldersupply.example"));
    assert!(!blocked(&s, "aldersupply.example"));
    let a = profile(&mut s, "A");
    for new in [
        verified(
            "Owen Achterberg",
            "kestrelfoods.example",
            "owen@kestrelfoods.example",
        ),
        verified(
            "Tom Okafor",
            "aldersupply.example",
            "tom@aldersupply.example",
        ),
    ] {
        let error = service::add_contact(&mut s, a, new).unwrap_err();
        assert_eq!(error.code, "do_not_contact");
    }
    let colleague = verified(
        "Lena Moss",
        "aldersupply.example",
        "lena@aldersupply.example",
    );
    service::add_contact(&mut s, a, colleague).unwrap();
}

#[test]
fn a_low_score_becomes_maybe_and_a_real_reason_stays_no() {
    let old = Old::new();
    old.account(
        "kestrelfoods.example",
        json!({"status": "archived", "archive_reason": "Score below 50", "score": 40,
               "contacts": [contact("Owen Achterberg")]}),
    );
    old.account(
        "aldersupply.example",
        json!({"status": "archived", "archive_reason": "Sells to consumers only", "score": 40,
               "disqualifiers": ["Sells to consumers only"], "contacts": [contact("Tom Okafor")]}),
    );
    let Db { mut s, dir: _dir } = db();
    old.import(&mut s);
    assert_eq!(fit(&s, "Owen Achterberg").0, Fit::Maybe);
    let (no, reason) = fit(&s, "Tom Okafor");
    assert_eq!(no, Fit::No);
    assert!(reason.contains("Sells to consumers only"), "{reason}");
}

#[test]
fn a_paid_valid_email_reaches_its_one_match() {
    let old = Old::new();
    let email = "owen@kestrelfoods.example";
    old.account(
        "kestrelfoods.example",
        json!({"contacts": [contact("Owen Achterberg")]}),
    );
    old.account(
        "aldersupply.example",
        json!({"contacts": [contact("Tom Okafor")]}),
    );
    old.lookup(
        "kestrelfoods.example",
        "email",
        json!({"email": email}),
        990,
    );
    let verdict = json!({"email": email, "status": "valid", "valid": true});
    old.lookup("kestrelfoods.example", "verify", verdict, 750);
    let Db { mut s, dir: _dir } = db();
    let report = old.import(&mut s);
    assert_eq!(
        addresses(&s),
        [("Owen Achterberg".into(), email.into(), CheckResult::Valid)]
    );
    assert_eq!(report.unresolved, Vec::<String>::new());
    assert_eq!(count(&s, "SELECT sum(charged_micro) FROM lookups"), 1740);
}

#[test]
fn a_paid_email_that_fits_two_people_goes_to_neither() {
    let old = Old::new();
    let email = "j.moss@kestrelfoods.example";
    old.account(
        "kestrelfoods.example",
        json!({"contacts": [contact("Jane Moss"), contact("John Moss")]}),
    );
    old.lookup(
        "kestrelfoods.example",
        "email",
        json!({"email": email}),
        990,
    );
    let verdict = json!({"email": email, "status": "valid", "valid": true});
    old.lookup("kestrelfoods.example", "verify", verdict, 750);
    let Db { mut s, dir: _dir } = db();
    let plan = import::plan(old.dir.path()).unwrap();
    assert!(
        plan.unresolved.iter().any(|line| line.contains(email)),
        "{:?}",
        plan.unresolved
    );
    let report = import::apply(&mut s, &plan).unwrap();
    assert!(
        report.unresolved.iter().any(|line| line.contains(email)),
        "{:?}",
        report.unresolved
    );
    assert_eq!(count(&s, "SELECT count(*) FROM people"), 2);
    assert_eq!(addresses(&s), []);
}

#[test]
fn an_imported_source_is_the_site_it_came_from_or_empty() {
    let old = Old::new();
    old.account(
        "kestrelfoods.example",
        json!({"contacts": [contact("Owen Achterberg")]}),
    );
    old.account(
        "aldersupply.example",
        json!({"source_url": "", "contacts": [{"contact": "Tom Okafor", "role": "Finance Director"}]}),
    );
    let Db { mut s, dir: _dir } = db();
    old.import(&mut s);
    let sources: Vec<(String, String, String)> = s
        .read()
        .prepare("SELECT name, source_label, source_url FROM people ORDER BY name")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let row = |name: &str, label: &str, url: &str| (name.into(), label.into(), url.into());
    assert_eq!(
        sources,
        [
            row(
                "Owen Achterberg",
                "directory.example",
                "https://directory.example/people"
            ),
            row("Tom Okafor", "", ""),
        ]
    );
    let signals = "SELECT count(*) FROM signals WHERE label='Imported from version 1'";
    assert_eq!(count(&s, signals), 0);
}
