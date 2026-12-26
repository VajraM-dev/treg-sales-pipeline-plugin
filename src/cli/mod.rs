//! The command line.

pub mod commands;
pub mod menu;
pub mod output;

use clap::Parser;
use std::process::ExitCode;

use crate::error::{Error, Kind};
use commands::{Answer, Cli};
use output::Output;

/// Reads the arguments, runs one command or the menu, and returns the exit code.
pub fn run() -> ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let wants_json = args.iter().any(|arg| arg == "--json");
    let cli = match Cli::try_parse_from(&args) {
        Ok(cli) => cli,
        Err(error) => {
            if error.exit_code() == 0 {
                let _ = error.print();
                return ExitCode::SUCCESS;
            }
            if wants_json {
                let message = error.to_string().trim().to_string();
                let failure = Error::new(Kind::Usage, "usage", message);
                output::Output::failure(&failure, &["pipeline --help"]).print(true, "");
            } else {
                let _ = error.print();
            }
            return ExitCode::from(error.exit_code() as u8);
        }
    };
    let json = cli.json;
    finish(commands::execute(cli), json)
}

fn finish(result: crate::Result<Answer>, json: bool) -> ExitCode {
    match result {
        Ok(answer) => {
            answer.output.print(json, &answer.text);
            ExitCode::SUCCESS
        }
        Err(error) => {
            let output = Output::failure(&error, next_for(&error));
            output.print(json, "");
            ExitCode::from(error.kind.exit_code())
        }
    }
}

fn next_for(error: &Error) -> &'static [&'static str] {
    match error.code {
        "not_found" => &["pipeline status"],
        "not_ready" => &["pipeline today"],
        "needs_person" => &["pipeline open"],
        "company_busy" => &["pipeline today"],
        "budget_missing" | "budget_exceeded" => &["pipeline budget"],
        "treg_missing" | "treg_failed" | "lookup_held" => &["pipeline doctor"],
        "newer_database" => &["pipeline update"],
        "do_not_contact" => &["pipeline contact list"],
        _ => &["pipeline --help"],
    }
}
