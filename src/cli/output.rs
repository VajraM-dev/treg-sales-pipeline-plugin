//! The one shape for results, used by `--json` and by the local server.

use serde::Serialize;
use serde_json::Value;

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Output {
    pub ok: bool,
    pub data: Option<Value>,
    pub error: Option<OutputError>,
    /// Sensible following commands.
    pub next: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OutputError {
    pub code: &'static str,
    pub message: String,
}

impl Output {
    pub fn success(data: impl Serialize, next: &[&str]) -> Result<Output> {
        todo!()
    }

    pub fn failure(error: &Error, next: &[&str]) -> Output {
        todo!()
    }

    /// Prints JSON, or `text` for people. A failure prints its message instead of `text`.
    pub fn print(&self, json: bool, text: &str) {
        todo!()
    }
}

/// A plain text table that fits `width` columns.
pub fn table(headers: &[&str], rows: &[Vec<String>], width: usize) -> String {
    todo!()
}
