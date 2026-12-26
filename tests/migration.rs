//! A version 1 database with real work in it opens as version 2 and loses nothing.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Barrier};

use common::*;
use rusqlite::Connection;
use sales_pipeline::model::*;
use sales_pipeline::store::{Store, VERSION, suppression};
use sales_pipeline::{demo, service};

const SCHEMA_1: &str = include_str!("fixtures/schema_1.sql");

fn names(conn: &Connection, sql: &str) -> Vec<String> {
    conn.prepare(sql)
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

const TABLES: &str =
    "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name";

/// A database as version 1 left it: the demo's rows, with something in every table.
fn version_1(path: &Path) {
    let dir = temp();
    let source = dir.path().join("source.db");
    let mut s = Store::open(&source).unwrap();
    demo::load(&mut s, TODAY).unwrap();
    s.write(|tx| {
        suppression::add(tx, "blocked.example", "optout")?;
        tx.execute_batch(
            "INSERT INTO requests(profile_id,action,text,state,created_at)
               VALUES(1,'custom','Look again','waiting','2027-01-12T09:00:00Z');
             UPDATE events SET text='Added to a bet.' WHERE text='Added to a campaign.';
             UPDATE events SET text='Created a bet.' WHERE text='Created a campaign.';
             UPDATE events SET text='Bet started.' WHERE text='Campaign started.';
             INSERT INTO events(profile_id,kind,text,at)
               VALUES(1,'note','Created a bet.','2027-01-12T09:00:00Z');",
        )?;
        Ok(())
    })
    .unwrap();
    drop(s);

    let old = Connection::open(path).unwrap();
    old.pragma_update(None, "journal_mode", "WAL").unwrap();
    old.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
    old.execute_batch(SCHEMA_1).unwrap();
    old.execute("ATTACH ?1 AS source", [source.to_str().unwrap()])
        .unwrap();
    for table in names(&old, TABLES) {
        let columns = names(
            &old,
            &format!("SELECT name FROM pragma_table_info('{table}')"),
        )
        .join(",");
        old.execute_batch(&format!(
            "INSERT INTO main.{table}({columns}) SELECT {columns} FROM source.{table}"
        ))
        .unwrap();
        assert!(!common::table(&old, &table).is_empty(), "{table} is empty");
    }
    old.execute_batch("DETACH source; PRAGMA user_version=1;")
        .unwrap();
}

/// The rows of every version 1 table, with only the columns it had.
fn old_rows(conn: &Connection) -> BTreeMap<String, Vec<String>> {
    let old = Connection::open_in_memory().unwrap();
    old.execute_batch(SCHEMA_1).unwrap();
    names(&old, TABLES)
        .into_iter()
        .map(|table| {
            let columns = names(
                &old,
                &format!("SELECT name FROM pragma_table_info('{table}')"),
            )
            .join(",");
            let rows = common::table(conn, &format!("(SELECT {columns} FROM {table})"));
            (table, rows)
        })
        .collect()
}

/// Every table, column, key and index, without how the statement was written.
fn shape(conn: &Connection) -> Vec<String> {
    let mut shape = Vec::new();
    for table in names(conn, TABLES) {
        for part in ["table_xinfo", "foreign_key_list", "index_list"] {
            for row in common::table(conn, &format!("pragma_{part}('{table}')")) {
                shape.push(format!("{table} {part} {row}"));
            }
        }
    }
    shape.extend(names(
        conn,
        "SELECT name || ' ' || sql FROM sqlite_schema WHERE type='index' AND sql IS NOT NULL ORDER BY name",
    ));
    shape
}

fn version(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn a_filled_version_1_database_keeps_every_row_and_matches_a_new_one() {
    let dir = temp();
    let path = dir.path().join("pipeline.db");
    version_1(&path);
    let mut before = old_rows(&Connection::open(&path).unwrap());

    let mut s = Store::open(&path).unwrap();
    assert_eq!(version(s.read()), VERSION);
    assert_eq!(names(s.read(), "PRAGMA integrity_check"), ["ok"]);
    assert_eq!(
        count(&s, "SELECT count(*) FROM pragma_foreign_key_check"),
        0
    );

    let backup = Connection::open(dir.path().join("pipeline.db.backup-1")).unwrap();
    assert_eq!(version(&backup), 1);
    assert_eq!(old_rows(&backup), before);

    // Only the program's own old lines use the new word. What a person wrote stays.
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM events WHERE text='Created a bet.'"
        ),
        1
    );
    assert!(
        count(
            &s,
            "SELECT count(*) FROM events WHERE text='Added to a campaign.'"
        ) > 0
    );
    for row in before.get_mut("events").unwrap() {
        if !row.contains("Text(\"note\")") {
            *row = row
                .replace("Added to a bet.", "Added to a campaign.")
                .replace("Created a bet.", "Created a campaign.")
                .replace("Bet started.", "Campaign started.");
        }
    }
    assert_eq!(old_rows(s.read()), before);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM campaign_companies WHERE fit IS NOT NULL OR fit_reason<>''"
        ),
        0
    );

    let new = db();
    assert_eq!(shape(s.read()), shape(new.s.read()));

    // It works, and opening it again changes nothing.
    let profile = service::state(&mut s, 1, TODAY).unwrap().profile.id;
    let campaign = service::bets(&mut s, profile).unwrap().bets[0].campaign_id;
    let new = NewPlan {
        campaigns: vec![campaign],
        suggested_usd: "2".into(),
    };
    service::create_plan(&mut s, profile, new).unwrap();
    let after = dump(s.read());
    drop(s);
    assert_eq!(dump(Store::open(&path).unwrap().read()), after);
}

#[test]
fn a_migration_that_fails_leaves_the_old_database() {
    let dir = temp();
    let path = dir.path().join("pipeline.db");
    version_1(&path);
    let old = Connection::open(&path).unwrap();
    // The first tables can be made, and the last one cannot.
    old.execute_batch("CREATE TABLE plan_log(x)").unwrap();
    let before = dump(&old);
    drop(old);
    assert!(Store::open(&path).is_err());
    let old = Connection::open(&path).unwrap();
    assert_eq!(version(&old), 1);
    assert_eq!(dump(&old), before);
}

#[test]
fn two_programs_can_open_an_old_database_at_the_same_time() {
    let dir = temp();
    let path = dir.path().join("pipeline.db");
    version_1(&path);
    // Both read version 1 before either of them may write.
    let lock = Connection::open(&path).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    let barrier = Arc::new(Barrier::new(3));
    let threads: Vec<_> = (0..2)
        .map(|_| {
            let (path, barrier) = (path.clone(), barrier.clone());
            std::thread::spawn(move || {
                barrier.wait();
                Store::open(&path).map(|_| ())
            })
        })
        .collect();
    barrier.wait();
    std::thread::sleep(std::time::Duration::from_millis(500));
    lock.execute_batch("COMMIT").unwrap();
    for thread in threads {
        thread.join().unwrap().unwrap();
    }
    assert_eq!(version(&lock), VERSION);
}
