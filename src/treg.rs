//! Runs the user's own `treg` command.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use crate::Result;

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub result: Value,
    /// `None` when `treg` did not state a charge. That is not the same as free.
    pub charged_micro: Option<i64>,
    pub call_id: String,
    pub http_status: u16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Price {
    pub likely_micro: i64,
    pub max_micro: i64,
    pub free_left: Option<u32>,
}

pub trait Treg {
    fn call(&self, endpoint: &str, body: &Value, cap_micro: i64, idem_key: &str) -> Result<Reply>;
    fn price(&self, endpoint: &str) -> Result<Price>;
    /// The installed version, or why `treg` cannot be used.
    fn check(&self) -> Result<String>;
}

pub struct TregCommand {
    pub program: PathBuf,
    /// 120 seconds, except in tests.
    pub timeout: Duration,
}

impl TregCommand {
    /// Looks only in the absolute folders of `path`, the value of the PATH variable.
    pub fn find(path: &OsStr) -> Result<TregCommand> {
        todo!()
    }
}

impl Treg for TregCommand {
    fn call(&self, endpoint: &str, body: &Value, cap_micro: i64, idem_key: &str) -> Result<Reply> {
        todo!()
    }

    fn price(&self, endpoint: &str) -> Result<Price> {
        todo!()
    }

    fn check(&self) -> Result<String> {
        todo!()
    }
}
