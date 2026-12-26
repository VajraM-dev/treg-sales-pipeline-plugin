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
        Ok(Output {
            ok: true,
            data: Some(serde_json::to_value(data)?),
            error: None,
            next: next.iter().map(|s| (*s).to_string()).collect(),
        })
    }

    pub fn failure(error: &Error, next: &[&str]) -> Output {
        Output {
            ok: false,
            data: None,
            error: Some(OutputError {
                code: error.code,
                message: error.message.clone(),
            }),
            next: next.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    /// Prints JSON, or `text` for people. A failure prints its message instead of `text`.
    pub fn print(&self, json: bool, text: &str) {
        if json {
            if let Ok(line) = serde_json::to_string(self) {
                println!("{line}");
            }
            return;
        }
        if !self.ok
            && let Some(error) = &self.error
        {
            println!("{}", clean(&error.message));
            return;
        }
        println!("{}", clean(text));
    }
}

/// Removes control characters from text for the terminal, keeping newline and tab.
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

fn one_line(text: &str) -> String {
    clean(text)
        .chars()
        .map(|c| if matches!(c, '\n' | '\t') { ' ' } else { c })
        .collect()
}

/// A plain text table that fits `width` columns.
pub fn table(headers: &[&str], rows: &[Vec<String>], width: usize) -> String {
    let cols = headers.len();
    if cols == 0 {
        return String::new();
    }

    let header: Vec<String> = headers.iter().map(|h| one_line(h)).collect();
    let rows: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            (0..cols)
                .map(|i| match row.get(i) {
                    Some(cell) => one_line(cell),
                    None => String::new(),
                })
                .collect()
        })
        .collect();

    let mut widths: Vec<usize> = header.iter().map(|h| h.chars().count()).collect();
    for row in &rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }

    let gaps = 2 * cols.saturating_sub(1);
    let available = width.saturating_sub(gaps);
    let min = usize::from(available >= cols);
    loop {
        let total: usize = widths.iter().sum();
        if total <= available {
            break;
        }
        let widest = widths
            .iter()
            .enumerate()
            .filter(|(_, w)| **w > min)
            .max_by_key(|(_, w)| **w)
            .map(|(i, _)| i);
        match widest {
            Some(i) => widths[i] -= 1,
            None => break,
        }
    }

    let render = |cells: &[String]| {
        let line = cells
            .iter()
            .enumerate()
            .map(|(i, cell)| {
                if i + 1 == cols {
                    fit(cell, widths[i])
                } else {
                    pad(cell, widths[i])
                }
            })
            .collect::<Vec<_>>()
            .join("  ");
        clip(&line, width)
    };

    let mut lines = vec![render(&header)];
    for row in &rows {
        lines.push(render(row));
    }
    lines.join("\n")
}

fn fit(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    if width == 1 {
        return "…".to_string();
    }
    let mut out: String = text.chars().take(width - 1).collect();
    out.push('…');
    out
}

fn pad(text: &str, width: usize) -> String {
    let mut out = fit(text, width);
    let len = out.chars().count();
    for _ in len..width {
        out.push(' ');
    }
    out
}

fn clip(line: &str, width: usize) -> String {
    line.chars().take(width).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Error, Kind};

    #[test]
    fn success_has_data_and_next() {
        let out = Output::success(serde_json::json!({"n": 2}), &["pipeline today"]).unwrap();
        assert!(out.ok);
        assert_eq!(out.data, Some(serde_json::json!({"n": 2})));
        assert_eq!(out.error, None);
        assert_eq!(out.next, vec!["pipeline today"]);
    }

    #[test]
    fn failure_has_code_and_message() {
        let err = Error::new(Kind::NeedsPerson, "needs_person", "Approve a budget first.");
        let out = Output::failure(&err, &["pipeline open"]);
        assert!(!out.ok);
        assert_eq!(out.data, None);
        let value = serde_json::to_value(&out).unwrap();
        assert_eq!(value["error"]["code"], "needs_person");
        assert_eq!(value["error"]["message"], "Approve a budget first.");
        assert_eq!(value["next"][0], "pipeline open");
    }

    #[test]
    fn table_fits_width() {
        let rows = vec![vec!["Sam Lee".into(), "Example Company Limited".into()]];
        let out = table(&["Name", "Company"], &rows, 24);
        assert!(out.lines().all(|line| line.chars().count() <= 24));
        assert!(out.lines().next().unwrap().starts_with("Name"));
    }

    #[test]
    fn clean_removes_control_characters_and_keeps_newline_and_tab() {
        assert_eq!(
            clean("\x1b[31mSam\x1b[0m\x07\r\nnext\tline"),
            "[31mSam[0m\nnext\tline"
        );
    }
}
