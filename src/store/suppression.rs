//! The do-not-contact list, kept as keyed hashes and shared by all profiles.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use sha2::Sha256;

use crate::model::{Salt, Suppression, SuppressionKind};
use crate::{Error, Kind, Result};

pub(crate) fn hash(salt: &[u8], value: &str) -> Result<String> {
    let mut mac = Hmac::<Sha256>::new_from_slice(salt).map_err(|_| {
        Error::new(
            Kind::Failure,
            "storage",
            "The saved security key could not be used.",
        )
    })?;
    mac.update(value.trim().to_lowercase().as_bytes());
    Ok(crate::hex(&mac.finalize().into_bytes()))
}

/// `value` is an email address or a domain. `kind` is `optout` or `bounce`.
pub fn add(tx: &Transaction, value: &str, kind: &str) -> Result<()> {
    let kind: SuppressionKind = kind.parse()?;
    let (salt_id, salt): (i64, Vec<u8>) =
        tx.query_row("SELECT id, value FROM salts ORDER BY id LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let key_hash = hash(&salt, value)?;
    tx.execute(
        "INSERT INTO suppressions(key_hash, salt_id, kind, at) VALUES(?1, ?2, ?3, ?4)
         ON CONFLICT(key_hash) DO UPDATE SET kind = excluded.kind, at = excluded.at
         WHERE NOT (suppressions.kind = 'optout' AND excluded.kind = 'bounce')",
        params![key_hash, salt_id, kind, jiff::Timestamp::now()],
    )?;
    Ok(())
}

/// Removes the entries for these values under every salt.
pub fn remove(tx: &Transaction, values: &[&str]) -> Result<()> {
    let salts = salts(tx)?;
    let mut delete = tx.prepare("DELETE FROM suppressions WHERE key_hash = ?1")?;
    for value in values {
        for salt in &salts {
            delete.execute([hash(&salt.value, value)?])?;
        }
    }
    Ok(())
}

/// Adds an entry whose hash was made under the given salt, as an old registry stored it.
pub fn add_hash(
    tx: &Transaction,
    key_hash: &str,
    salt_id: i64,
    kind: SuppressionKind,
) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO suppressions(key_hash, salt_id, kind, at) VALUES(?1, ?2, ?3, ?4)",
        params![key_hash, salt_id, kind, jiff::Timestamp::now()],
    )?;
    Ok(())
}

/// Why any of these values is on the list, under any salt. An opt-out goes before a bounce.
pub fn kind(conn: &Connection, values: &[&str]) -> Result<Option<SuppressionKind>> {
    let salts = salts(conn)?;
    let mut stmt = conn.prepare("SELECT kind FROM suppressions WHERE key_hash = ?1")?;
    let mut found = None;
    for value in values.iter().filter(|value| !value.trim().is_empty()) {
        for salt in &salts {
            match stmt
                .query_row([hash(&salt.value, value)?], |r| r.get(0))
                .optional()?
            {
                Some(SuppressionKind::OptOut) => return Ok(Some(SuppressionKind::OptOut)),
                Some(SuppressionKind::Bounce) => found = Some(SuppressionKind::Bounce),
                None => {}
            }
        }
    }
    Ok(found)
}

/// True when any value is on the list, under any salt.
pub fn hit(conn: &Connection, values: &[&str]) -> Result<bool> {
    Ok(kind(conn, values)?.is_some())
}

/// Every opt-out, read once. Each value is hashed at most once.
pub(crate) struct OptOuts {
    salts: Vec<Salt>,
    hashes: HashSet<String>,
    seen: RefCell<HashMap<String, bool>>,
}

impl OptOuts {
    pub fn load(conn: &Connection) -> Result<OptOuts> {
        let mut stmt = conn.prepare("SELECT key_hash FROM suppressions WHERE kind = 'optout'")?;
        let hashes = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(OptOuts {
            salts: salts(conn)?,
            hashes,
            seen: RefCell::default(),
        })
    }

    pub fn has(&self, value: &str) -> Result<bool> {
        let value = value.trim().to_lowercase();
        if self.hashes.is_empty() || value.is_empty() {
            return Ok(false);
        }
        if let Some(known) = self.seen.borrow().get(&value) {
            return Ok(*known);
        }
        let mut found = false;
        for salt in &self.salts {
            found = found || self.hashes.contains(&hash(&salt.value, &value)?);
        }
        self.seen.borrow_mut().insert(value, found);
        Ok(found)
    }
}

pub fn salts(conn: &Connection) -> Result<Vec<Salt>> {
    let mut stmt = conn.prepare("SELECT id, value FROM salts ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok(Salt {
            id: r.get(0)?,
            value: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn insert_salt(tx: &Transaction, value: &[u8]) -> Result<i64> {
    tx.execute("INSERT INTO salts(value) VALUES(?1)", params![value])?;
    Ok(tx.last_insert_rowid())
}

pub fn entries(conn: &Connection) -> Result<Vec<Suppression>> {
    let mut stmt =
        conn.prepare("SELECT key_hash, salt_id, kind, at FROM suppressions ORDER BY key_hash")?;
    let rows = stmt.query_map([], |r| {
        Ok(Suppression {
            key_hash: r.get(0)?,
            salt_id: r.get(1)?,
            kind: r.get(2)?,
            at: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn an_entry_is_found_across_case_and_spaces_after_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        {
            let mut s = Store::open(&path).unwrap();
            s.write(|tx| add(tx, " Ines@KestrelFoods.Example ", "optout"))
                .unwrap();
            assert!(hit(s.read(), &["ines@kestrelfoods.example"]).unwrap());
        }
        let s = Store::open(&path).unwrap();
        assert!(hit(s.read(), &["other.example", "INES@KESTRELFOODS.EXAMPLE"]).unwrap());
        assert!(!hit(s.read(), &["other.example"]).unwrap());
        assert_eq!(entries(s.read()).unwrap().len(), 1);
    }

    #[test]
    fn a_hash_under_another_salt_is_also_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        s.write(|tx| {
            let salt = insert_salt(tx, &[9u8; 32])?;
            let key = hash(&[9u8; 32], "used.example")?;
            add_hash(tx, &key, salt, SuppressionKind::Bounce)?;
            Ok(())
        })
        .unwrap();
        assert!(hit(s.read(), &["used.example"]).unwrap());
        assert_eq!(salts(s.read()).unwrap().len(), 2);
    }

    #[test]
    fn a_bounce_never_replaces_an_optout_and_an_optout_replaces_a_bounce() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        let salt = salts(s.read()).unwrap().remove(0).value;
        s.write(|tx| {
            add(tx, "first.example", "optout")?;
            add(tx, "first.example", "bounce")?;
            add(tx, "second.example", "bounce")?;
            add(tx, "second.example", "optout")?;
            Ok(())
        })
        .unwrap();
        for value in ["first.example", "second.example"] {
            let key = hash(&salt, value).unwrap();
            let kind: SuppressionKind = s
                .read()
                .query_row(
                    "SELECT kind FROM suppressions WHERE key_hash = ?1",
                    [&key],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(kind, SuppressionKind::OptOut);
        }
    }

    #[test]
    fn remove_deletes_a_value_under_every_salt() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("pipeline.db")).unwrap();
        s.write(|tx| {
            let extra = insert_salt(tx, &[9u8; 32])?;
            add(tx, "gone.example", "optout")?;
            let key = hash(&[9u8; 32], "gone.example")?;
            add_hash(tx, &key, extra, SuppressionKind::Bounce)?;
            add(tx, "kept.example", "optout")?;
            remove(tx, &["gone.example", "absent.example"])?;
            Ok(())
        })
        .unwrap();
        assert!(!hit(s.read(), &["gone.example"]).unwrap());
        assert!(hit(s.read(), &["kept.example"]).unwrap());
        assert_eq!(entries(s.read()).unwrap().len(), 1);
    }
}
