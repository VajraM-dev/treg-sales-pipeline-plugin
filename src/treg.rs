//! Runs the user's own `treg` command.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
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
    /// Equals `max_micro` when the catalog does not say what a call usually costs.
    pub likely_micro: i64,
    /// The cap for the call. Never more than the ceiling passed to `price`.
    pub max_micro: i64,
    pub free_left: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    #[default]
    Post,
    /// Each field of the body is sent as its own query argument, and there is no body.
    Get,
}

pub trait Treg {
    fn call(
        &self,
        method: Method,
        endpoint: &str,
        body: &Value,
        cap_micro: i64,
        idem_key: &str,
    ) -> Result<Reply>;
    /// The price of one call that returns up to `rows` rows. `ceiling_micro` is the step's
    /// `max_usd`. A direct endpoint that could cost more, or does not say, is `needs_person`.
    fn price(&self, endpoint: &str, rows: u32, ceiling_micro: i64) -> Result<Price>;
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
    fn call(
        &self,
        method: Method,
        endpoint: &str,
        body: &Value,
        cap_micro: i64,
        idem_key: &str,
    ) -> Result<Reply> {
        todo!()
    }

    fn price(&self, endpoint: &str, rows: u32, ceiling_micro: i64) -> Result<Price> {
        todo!()
    }

    fn check(&self) -> Result<String> {
        todo!()
    }
}
