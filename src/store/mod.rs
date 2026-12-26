//! The SQLite database. Only this module and its children open or migrate it.

pub mod contacts;
pub mod leads;
pub mod lookups;
pub mod messages;
pub mod plans;
pub mod profiles;
pub mod requests;
pub mod suppression;

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Error, Kind, Result};

/// The newest schema. An older database gets there with the `migrate_` files.
const SCHEMA: &str = include_str!("schema.sql");
const MIGRATE_2: &str = include_str!("migrate_2.sql");
pub const VERSION: i64 = 2;

pub struct Store {
    conn: Connection,
}

/// The data folder: `PIPELINE_HOME`, or the system's standard application data folder.
/// The database in it is `pipeline.db`.
pub fn home() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("PIPELINE_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let dirs = directories::ProjectDirs::from("", "", "sales-pipeline").ok_or_else(|| {
        Error::new(
            Kind::Failure,
            "storage",
            "The data folder could not be found.",
        )
    })?;
    Ok(dirs.data_dir().to_path_buf())
}

fn storage(message: impl Into<String>) -> Error {
    Error::new(Kind::Failure, "storage", message)
}

/// Removes backup and export copies in `folder` that may still hold deleted text. Returns the paths
/// that were removed, and those that could not be, such as a file that is open in Excel.
pub fn remove_copies(folder: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(error) => return Err(error.into()),
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            if !path.is_file() {
                return false;
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                return false;
            };
            name.starts_with("pipeline.db.backup-")
                || (name.starts_with("pipeline-export-") && name.ends_with(".xlsx"))
        })
        .collect();
    paths.sort();
    let (mut removed, mut left) = (Vec::new(), Vec::new());
    for path in paths {
        match std::fs::remove_file(&path) {
            Ok(()) => removed.push(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => left.push(path),
        }
    }
    Ok((removed, left))
}

impl Store {
    /// Creates or migrates the database, with a backup before migrating.
    pub fn open(path: &Path) -> Result<Store> {
        let existed = path.exists();
        let old_version = if existed {
            let probe = Connection::open(path)?;
            let version: i64 = probe.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            if version > VERSION {
                return Err(Error::new(
                    Kind::Failure,
                    "newer_database",
                    "This data was saved by a newer version of Sales Pipeline. Update the program before opening it.",
                ));
            }
            version
        } else {
            0
        };

        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            create_private_dir(parent)?;
        }

        let has_content = existed && std::fs::metadata(path)?.len() > 0;
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;

        if old_version < VERSION {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            // Another process may have created or migrated it since the version was read.
            let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            if has_content && version < VERSION {
                back_up(path, version)?;
            }
            let has_meta: i64 = tx.query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name='meta'",
                [],
                |r| r.get(0),
            )?;
            if has_meta == 0 {
                tx.execute_batch(SCHEMA)?;
            } else if version < 2 {
                tx.execute_batch(MIGRATE_2)?;
            }
            if version == 0 {
                seed(&tx)?;
            }
            tx.pragma_update(None, "user_version", VERSION)?;
            tx.commit()?;
        }

        Ok(Store { conn })
    }

    /// Runs `f` in one `BEGIN IMMEDIATE` transaction and increases `meta.revision`.
    pub fn write<T>(&mut self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let out = f(&tx)?;
        bump_revision(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    /// Runs `f` in one `BEGIN IMMEDIATE` transaction without changing the revision.
    /// For the agent heartbeat and claiming a request.
    pub fn write_keep_revision<T>(
        &mut self,
        f: impl FnOnce(&Transaction) -> Result<T>,
    ) -> Result<T> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn read(&self) -> &Connection {
        &self.conn
    }

    /// The folder that holds this store's database file, when it is on disk.
    pub fn folder(&self) -> Option<PathBuf> {
        let path = self.conn.path()?;
        if path.is_empty() {
            return None;
        }
        let parent = Path::new(path).parent()?;
        if parent.as_os_str().is_empty() {
            Some(PathBuf::from("."))
        } else {
            Some(parent.to_path_buf())
        }
    }
}

/// Copies the database next to itself. Uses its own connection, because the caller holds the write
/// lock, which keeps other processes from changing the data or this copy.
fn back_up(path: &Path, version: i64) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("pipeline.db");
    let backup = path.with_file_name(format!("{name}.backup-{version}"));
    let temp = path.with_file_name(format!("{name}.backup-{version}.tmp"));
    if temp.exists() {
        std::fs::remove_file(&temp)?;
    }
    let temp_text = temp
        .to_str()
        .ok_or_else(|| storage("The backup path could not be used."))?;
    Connection::open(path)?.execute("VACUUM INTO ?1", [temp_text])?;
    if backup.exists() {
        std::fs::remove_file(&backup)?;
    }
    std::fs::rename(&temp, &backup)?;
    Ok(())
}

fn create_private_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(path)?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(path)?;
    }
    Ok(())
}

fn seed(tx: &Transaction) -> Result<()> {
    let salts: i64 = tx.query_row("SELECT count(*) FROM salts", [], |r| r.get(0))?;
    if salts == 0 {
        let mut value = [0u8; 32];
        getrandom::fill(&mut value)
            .map_err(|e| storage(format!("The security key could not be generated: {e}")))?;
        tx.execute(
            "INSERT INTO salts(id, value) VALUES(1, ?1)",
            params![value.as_slice()],
        )?;
    }
    tx.execute(
        "INSERT OR IGNORE INTO meta(key, value) VALUES('revision', '0')",
        [],
    )?;
    Ok(())
}

pub(crate) fn bump_revision(tx: &Transaction) -> Result<()> {
    let changed = tx.execute(
        "UPDATE meta SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT) WHERE key = 'revision'",
        [],
    )?;
    if changed == 0 {
        tx.execute("INSERT INTO meta(key, value) VALUES('revision', '1')", [])?;
    }
    Ok(())
}

/// The value saved under one key in `meta`.
pub fn get_meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    let value = conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?;
    Ok(value)
}

/// Saves one key in `meta`, replacing its old value.
pub fn set_meta(tx: &Transaction, key: &str, value: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO meta(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn revision(conn: &Connection) -> Result<i64> {
    match get_meta(conn, "revision")? {
        Some(value) => value
            .parse()
            .map_err(|_| storage("The saved revision could not be read.")),
        None => Ok(0),
    }
}

pub(crate) fn json<T: Serialize>(value: &T) -> Result<String> {
    Ok(serde_json::to_string(value)?)
}

pub(crate) fn decode_json<T: DeserializeOwned>(text: &str) -> rusqlite::Result<T> {
    serde_json::from_str(text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn a_copy_that_is_in_use_is_reported_and_the_rest_removed() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let open = dir.path().join("pipeline-export-1-2027-01-12.xlsx");
        let backup = dir.path().join("pipeline.db.backup-1");
        std::fs::write(&open, "copy").unwrap();
        std::fs::write(&backup, "copy").unwrap();
        let _held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&open)
            .unwrap();
        let (removed, left) = remove_copies(dir.path()).unwrap();
        assert_eq!(removed, [backup]);
        assert_eq!(left, [open]);
    }

    use rusqlite::Connection;

    #[test]
    fn creation_sets_version_salt_and_revision() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new").join("pipeline.db");
        let mut s = Store::open(&path).unwrap();
        assert_eq!(revision(s.read()).unwrap(), 0);
        let version: i64 = s
            .read()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, VERSION);
        let salt: Vec<u8> = s
            .read()
            .query_row("SELECT value FROM salts WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(salt.len(), 32);
        s.write(|tx| {
            set_meta(tx, "demo", "1")?;
            Ok(())
        })
        .unwrap();
        assert_eq!(revision(s.read()).unwrap(), 1);
    }

    #[test]
    fn reopening_keeps_the_data_and_salt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let salt = {
            let mut s = Store::open(&path).unwrap();
            s.write(|tx| {
                set_meta(tx, "note", "kept")?;
                Ok(())
            })
            .unwrap();
            let salt: Vec<u8> = s
                .read()
                .query_row("SELECT value FROM salts WHERE id = 1", [], |r| r.get(0))
                .unwrap();
            salt
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(get_meta(s.read(), "note").unwrap().as_deref(), Some("kept"));
        assert_eq!(revision(s.read()).unwrap(), 1);
        let again: Vec<u8> = s
            .read()
            .query_row("SELECT value FROM salts WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(again, salt);
    }

    #[test]
    fn a_newer_database_is_refused_and_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE later(x); INSERT INTO later VALUES(1); PRAGMA user_version = 99;",
        )
        .unwrap();
        conn.close().unwrap();
        let before = std::fs::read(&path).unwrap();
        let error = Store::open(&path).err().expect("must refuse");
        assert_eq!(error.code, "newer_database");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn an_older_database_is_backed_up_before_migrating() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipeline.db");
        let source = Connection::open(&path).unwrap();
        source.pragma_update(None, "journal_mode", "WAL").unwrap();
        source
            .execute_batch("CREATE TABLE old_note(x TEXT); INSERT INTO old_note VALUES('x');")
            .unwrap();
        assert!(
            path.with_file_name("pipeline.db-wal").exists(),
            "the row must still be in the WAL"
        );
        let _s = Store::open(&path).unwrap();
        let backup = dir.path().join("pipeline.db.backup-0");
        let backup_conn = Connection::open(backup).unwrap();
        let text: String = backup_conn
            .query_row("SELECT x FROM old_note", [], |r| r.get(0))
            .unwrap();
        assert_eq!(text, "x");
        drop(source);
    }
}
