//! The SQLite database. Only this module and its children open or migrate it.

pub mod contacts;
pub mod leads;
pub mod lookups;
pub mod messages;
pub mod profiles;
pub mod requests;
pub mod suppression;

use std::path::{Path, PathBuf};

use rusqlite::{Connection, Transaction};

use crate::Result;

const SCHEMA: &str = include_str!("schema.sql");

pub struct Store {
    conn: Connection,
}

/// The data folder: `PIPELINE_HOME`, or the system's standard application data folder.
/// The database in it is `pipeline.db`.
pub fn home() -> Result<PathBuf> {
    todo!()
}

impl Store {
    /// Creates or migrates the database, with a backup before migrating.
    pub fn open(path: &Path) -> Result<Store> {
        todo!()
    }

    /// Runs `f` in one `BEGIN IMMEDIATE` transaction and increases `meta.revision`.
    pub fn write<T>(&mut self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        todo!()
    }

    pub fn read(&self) -> &Connection {
        &self.conn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_is_accepted() {
        Connection::open_in_memory()
            .unwrap()
            .execute_batch(SCHEMA)
            .unwrap();
    }
}
