//! The command line: JSON shape, exit codes, mistyped commands and no hidden prompts.

use std::path::Path;

use assert_cmd::Command;
use clap::CommandFactory;
use sales_pipeline::cli::commands::Cli;
use serde_json::Value;
use tempfile::tempdir;

fn run(home: &Path, args: &[&str]) -> std::process::Output {
    let mut command = Command::cargo_bin("pipeline").unwrap();
    command
        .args(args)
        .env("PIPELINE_HOME", home)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("LOCALAPPDATA", home)
        .write_stdin("")
        .output()
        .unwrap()
}

fn code(output: &std::process::Output) -> i32 {
    output.status.code().unwrap()
}

#[test]
fn every_help_page_has_an_example() {
    let home = tempdir().unwrap();
    let pages: &[&[&str]] = &[
        &["--help"],
        &["open", "--help"],
        &["today", "--help"],
        &["status", "--help"],
        &["profile", "--help"],
        &["profile", "list", "--help"],
        &["profile", "show", "--help"],
        &["profile", "create", "--help"],
        &["profile", "update", "--help"],
        &["profile", "switch", "--help"],
        &["plan", "--help"],
        &["plan", "show", "--help"],
        &["plan", "create", "--help"],
        &["plan", "approve", "--help"],
        &["plan", "wait", "--help"],
        &["plan", "allocate", "--help"],
        &["plan", "step", "--help"],
        &["plan", "note", "--help"],
        &["plan", "finish", "--help"],
        &["plan", "stop", "--help"],
        &["campaign", "--help"],
        &["campaign", "companies", "--help"],
        &["campaign", "check", "--help"],
        &["bet", "--help"],
        &["bet", "list", "--help"],
        &["bet", "show", "--help"],
        &["bet", "create", "--help"],
        &["bet", "update", "--help"],
        &["bet", "start", "--help"],
        &["bet", "stop", "--help"],
        &["bet", "state", "--help"],
        &["bet", "opportunity", "--help"],
        &["contact", "--help"],
        &["contact", "list", "--help"],
        &["contact", "search", "--help"],
        &["contact", "show", "--help"],
        &["contact", "add", "--help"],
        &["contact", "edit", "--help"],
        &["contact", "delete", "--help"],
        &["contact", "optout", "--help"],
        &["contact", "bounce", "--help"],
        &["contact", "correct-optout", "--help"],
        &["contact", "use", "--help"],
        &["lead", "--help"],
        &["lead", "status", "--help"],
        &["lead", "reply", "--help"],
        &["lead", "snooze", "--help"],
        &["lead", "close", "--help"],
        &["lead", "skip", "--help"],
        &["lead", "fit", "--help"],
        &["message", "--help"],
        &["message", "save", "--help"],
        &["message", "show", "--help"],
        &["message", "sent", "--help"],
        &["research", "--help"],
        &["research", "estimate", "--help"],
        &["research", "run", "--help"],
        &["budget", "--help"],
        &["budget", "show", "--help"],
        &["budget", "approve", "--help"],
        &["listen", "--help"],
        &["request", "--help"],
        &["request", "finish", "--help"],
        &["request", "add", "--help"],
        &["request", "list", "--help"],
        &["import", "--help"],
        &["export", "--help"],
        &["undo", "--help"],
        &["doctor", "--help"],
        &["update", "--help"],
        &["completions", "--help"],
        &["uninstall", "--help"],
    ];
    for page in pages {
        let output = run(home.path(), page);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(code(&output), 0, "{page:?}: {stdout}");
        assert!(
            stdout.contains("Example:"),
            "{page:?} has no example:\n{stdout}"
        );
        assert!(
            stdout.contains("Usage:"),
            "{page:?} has no usage:\n{stdout}"
        );
    }
}

#[test]
fn profile_update_keeps_the_fields_without_an_option() {
    let home = tempdir().unwrap();
    let output = run(
        home.path(),
        &[
            "--json",
            "profile",
            "create",
            "--name",
            "Studio North",
            "--kind",
            "agency",
            "--sender-name",
            "Sam Rao",
            "--signature",
            "Sam",
            "--postal-address",
            "1 Old Road",
            "--weekly-target",
            "30",
            "--calendar-url",
            "https://sample.example/calendar",
        ],
    );
    assert_eq!(
        code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let id = serde_json::from_slice::<Value>(&output.stdout).unwrap()["data"]["id"]
        .as_i64()
        .unwrap()
        .to_string();
    let output = run(
        home.path(),
        &[
            "--json",
            "profile",
            "update",
            &id,
            "--postal-address",
            "2 New Road",
        ],
    );
    assert_eq!(
        code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["data"]["name"], "Studio North");
    assert_eq!(value["data"]["kind"], "agency");
    assert_eq!(value["data"]["sender_name"], "Sam Rao");
    assert_eq!(value["data"]["signature"], "Sam");
    assert_eq!(value["data"]["postal_address"], "2 New Road");
    assert_eq!(value["data"]["weekly_target"], 30);
    assert_eq!(
        value["data"]["calendar_url"],
        "https://sample.example/calendar"
    );
}

#[test]
fn bet_update_keeps_what_is_not_given() {
    let home = tempdir().unwrap();
    create_profile(home.path());
    let json = |args: &[&str]| -> Value {
        let output = run(home.path(), args);
        assert_eq!(code(&output), 0, "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let created = json(&[
        "--json",
        "bet",
        "create",
        "--title",
        "Orders",
        "--buyer",
        "Head of operations",
        "--country",
        "Ireland",
    ]);
    let id = created["data"]["campaign_id"].to_string();
    json(&[
        "--json",
        "bet",
        "update",
        &id,
        "--offer",
        "A tool that reads orders",
    ]);
    let file = home.path().join("bet.json");
    std::fs::write(&file, r#"{"title":"Returns"}"#).unwrap();
    let bet = &json(&[
        "--json",
        "bet",
        "update",
        &id,
        "--file",
        file.to_str().unwrap(),
    ])["data"];
    assert_eq!(bet["title"], "Returns");
    assert_eq!(bet["buyer"], "Head of operations");
    assert_eq!(bet["offer"], "A tool that reads orders");
    assert_eq!(bet["countries"], serde_json::json!(["Ireland"]));
}

#[test]
fn json_success_has_the_documented_shape() {
    let home = tempdir().unwrap();
    let output = run(home.path(), &["--json", "doctor"]);
    assert_eq!(
        code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value.as_object().unwrap().len(), 4);
    assert_eq!(value["ok"], true);
    assert!(value["data"].is_object());
    assert_eq!(value["error"], Value::Null);
    assert!(value["next"].is_array());
    let names: Vec<&str> = value["data"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|check| check["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec!["version", "database", "browser", "port", "treg"]
    );
}

#[test]
fn json_failure_has_the_documented_shape_and_exit_one() {
    let home = tempdir().unwrap();
    let output = run(home.path(), &["--json", "status"]);
    assert_eq!(code(&output), 1);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["ok"], false);
    assert_eq!(value["data"], Value::Null);
    assert_eq!(value["error"]["code"], "not_found");
    assert!(value["error"]["message"].is_string());
    assert!(value["next"].is_array());
}

#[test]
fn mistyped_commands_exit_two_with_usage_json() {
    let home = tempdir().unwrap();
    let output = run(home.path(), &["--json", "todya"]);
    assert_eq!(code(&output), 2);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["code"], "usage");
    assert_eq!(value["data"], Value::Null);

    let output = run(home.path(), &["status", "--not-a-flag"]);
    assert_eq!(code(&output), 2);
}

#[test]
fn no_command_waits_for_typed_input_without_a_terminal() {
    let home = tempdir().unwrap();

    let output = run(home.path(), &["--json", "message", "save", "1"]);
    assert_eq!(code(&output), 3);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["code"], "needs_person");

    let output = run(home.path(), &["--json", "budget", "approve", "1", "3.00"]);
    assert_eq!(code(&output), 3);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["code"], "needs_person");

    let output = run(home.path(), &["--json", "plan", "approve", "10"]);
    assert_eq!(code(&output), 3);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["code"], "needs_person");

    let output = run(home.path(), &["--json", "contact", "delete", "1"]);
    assert_eq!(code(&output), 3);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["code"], "needs_person");

    let output = run(home.path(), &["--json", "uninstall", "--delete-data"]);
    assert_eq!(code(&output), 3);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["code"], "needs_person");
}

#[test]
fn bare_pipeline_without_a_terminal_prints_status() {
    let home = tempdir().unwrap();
    let output = run(home.path(), &["--json"]);
    assert_eq!(code(&output), 1);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["code"], "not_found");
}

#[test]
fn long_text_options_are_documented() {
    let home = tempdir().unwrap();
    let output = run(home.path(), &["message", "save", "--help"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--file"), "{stdout}");
    let output = run(home.path(), &["import", "--help"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--from"), "{stdout}");
    let output = run(home.path(), &["budget", "approve", "--help"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("--user-said"), "{stdout}");
}

#[test]
fn uninstall_deletes_only_program_files_and_keeps_user_files() {
    let home = tempdir().unwrap();
    let user_file = home.path().join("notes.txt");
    std::fs::write(&user_file, "keep me").unwrap();
    let other_file = home.path().join("running.json");
    std::fs::write(&other_file, "not a program file").unwrap();
    let program_files = [
        "pipeline.db",
        "pipeline.db-wal",
        "pipeline.db-shm",
        "pipeline.db.backup-1",
        "pipeline-export-1-2026-12-26.xlsx",
        "server.json",
    ];
    for name in program_files {
        std::fs::write(home.path().join(name), "saved").unwrap();
    }
    let install_home = tempdir().unwrap();
    let mut command = Command::cargo_bin("pipeline").unwrap();
    let output = command
        .args(["--json", "uninstall", "--delete-data", "--yes"])
        .env("PIPELINE_HOME", home.path())
        .env("HOME", install_home.path())
        .env("USERPROFILE", install_home.path())
        .env("LOCALAPPDATA", install_home.path())
        .write_stdin("")
        .output()
        .unwrap();
    assert_eq!(
        code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["data"]["data_removed"], true);
    assert_eq!(std::fs::read_to_string(&user_file).unwrap(), "keep me");
    assert_eq!(
        std::fs::read_to_string(&other_file).unwrap(),
        "not a program file"
    );
    for name in program_files {
        assert!(!home.path().join(name).exists(), "{name} survived");
    }
    assert!(home.path().is_dir());
}

#[test]
fn uninstall_removes_an_empty_data_folder() {
    let home = tempdir().unwrap();
    std::fs::write(home.path().join("pipeline.db"), "saved").unwrap();
    let install_home = tempdir().unwrap();
    let mut command = Command::cargo_bin("pipeline").unwrap();
    let output = command
        .args(["--json", "uninstall", "--delete-data", "--yes"])
        .env("PIPELINE_HOME", home.path())
        .env("HOME", install_home.path())
        .env("USERPROFILE", install_home.path())
        .env("LOCALAPPDATA", install_home.path())
        .write_stdin("")
        .output()
        .unwrap();
    assert_eq!(
        code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(!home.path().exists());
}

#[test]
fn completions_prints_a_plain_script() {
    let home = tempdir().unwrap();
    for shell in ["bash", "zsh", "powershell"] {
        let output = run(home.path(), &["completions", shell]);
        assert_eq!(
            code(&output),
            0,
            "{shell}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("pipeline"), "{shell}: {stdout}");
        assert!(
            !stdout.trim_start().starts_with('{'),
            "{shell} printed JSON instead of a plain script: {stdout}"
        );
    }
}

#[test]
fn research_run_has_no_custom_recipes_option() {
    let home = tempdir().unwrap();
    let output = run(home.path(), &["research", "run", "--help"]);
    assert_eq!(code(&output), 0);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("--recipes"), "{stdout}");
    assert!(stdout.contains("Example:"), "{stdout}");
}

#[test]
fn close_won_accepts_a_normal_amount_text() {
    let home = tempdir().unwrap();
    for args in [
        [
            "--json",
            "lead",
            "close",
            "1",
            "--won",
            "abc",
            "--currency",
            "USD",
        ],
        [
            "--json",
            "lead",
            "close",
            "1",
            "--won",
            "12.345",
            "--currency",
            "USD",
        ],
        [
            "--json",
            "lead",
            "close",
            "1",
            "--won",
            "500.5",
            "--currency",
            "JPY",
        ],
    ] {
        let output = run(home.path(), &args);
        assert_eq!(
            code(&output),
            2,
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["error"]["code"], "usage", "{args:?}");
    }
}

fn next_strings(source: &str) -> Vec<String> {
    let mut strings = Vec::new();
    let mut rest = source;
    while let Some(start) = rest.find("\"pipeline ") {
        let after_quote = &rest[start + 1..];
        let Some(end) = after_quote.find('"') else {
            break;
        };
        strings.push(after_quote[..end].to_string());
        rest = &after_quote[end + 1..];
    }
    strings
}

fn names_real_command(text: &str) -> bool {
    let mut words = text.split_whitespace();
    if words.next() != Some("pipeline") {
        return false;
    }
    let mut command = Cli::command();
    let mut saw_command = false;
    let mut failed = false;
    for word in words {
        if word.starts_with('-') || !command.has_subcommands() {
            break;
        }
        let found = command
            .get_subcommands()
            .find(|sub| sub.get_name() == word || sub.get_all_aliases().any(|alias| alias == word))
            .cloned();
        match found {
            Some(sub) => {
                command = sub;
                saw_command = true;
            }
            None => {
                failed = true;
                break;
            }
        }
    }
    if failed {
        return false;
    }
    !saw_command || !command.is_subcommand_required_set()
}

#[test]
fn every_pipeline_suggestion_in_next_names_a_real_command() {
    let mut suggestions = next_strings(include_str!("../src/cli/commands.rs"));
    suggestions.extend(next_strings(include_str!("../src/cli/mod.rs")));
    assert!(!suggestions.is_empty());
    for suggestion in suggestions {
        assert!(
            names_real_command(&suggestion),
            "{suggestion:?} does not name a real command"
        );
    }
}

fn create_profile(home: &Path) -> String {
    let output = run(
        home,
        &[
            "--json",
            "profile",
            "create",
            "--name",
            "Studio North",
            "--kind",
            "agency",
        ],
    );
    assert_eq!(
        code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    value["data"]["id"].as_i64().unwrap().to_string()
}

fn add_contact(home: &Path, name: &str, email: &str) -> String {
    let output = run(
        home,
        &[
            "--json",
            "contact",
            "add",
            "--name",
            name,
            "--email",
            email,
            "--company",
            "Sample Company",
            "--domain",
            "sample.example",
            "--source-label",
            "Team page",
            "--source-url",
            "https://sample.example/team",
        ],
    );
    assert_eq!(
        code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    value["data"]["person_id"].as_i64().unwrap().to_string()
}

#[test]
fn deleting_a_contact_removes_copies_and_names_them_in_text_and_json() {
    let home = tempdir().unwrap();
    create_profile(home.path());
    let id = add_contact(home.path(), "Ines Fabre", "ines@sample.example");
    std::fs::write(home.path().join("pipeline.db.backup-1"), "copy").unwrap();
    std::fs::write(
        home.path().join("pipeline-export-1-2026-12-26.xlsx"),
        "copy",
    )
    .unwrap();
    std::fs::write(home.path().join("notes.txt"), "keep").unwrap();
    let output = run(home.path(), &["contact", "delete", &id, "--yes"]);
    assert_eq!(
        code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("pipeline.db.backup-1"), "{stdout}");
    assert!(
        stdout.contains("pipeline-export-1-2026-12-26.xlsx"),
        "{stdout}"
    );
    assert!(stdout.contains("by hand"), "{stdout}");
    assert!(!home.path().join("pipeline.db.backup-1").exists());
    assert!(
        !home
            .path()
            .join("pipeline-export-1-2026-12-26.xlsx")
            .exists()
    );
    assert!(home.path().join("notes.txt").exists());

    let json_home = tempdir().unwrap();
    create_profile(json_home.path());
    let json_id = add_contact(json_home.path(), "Owen Achterberg", "owen@sample.example");
    std::fs::write(json_home.path().join("pipeline.db.backup-2"), "copy").unwrap();
    let output = run(
        json_home.path(),
        &["--json", "contact", "delete", &json_id, "--yes"],
    );
    assert_eq!(
        code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    let removed = value["data"]["removed"].as_array().unwrap();
    assert!(
        removed
            .iter()
            .any(|item| item.as_str() == Some("pipeline.db.backup-2")),
        "{value}"
    );
    assert!(
        value["data"]["note"].as_str().unwrap().contains("by hand"),
        "{value}"
    );
    assert!(!json_home.path().join("pipeline.db.backup-2").exists());
}

#[test]
fn export_never_replaces_an_existing_file() {
    let home = tempdir().unwrap();
    create_profile(home.path());
    let existing = home.path().join("leads.xlsx");
    std::fs::write(&existing, "old").unwrap();
    let output = run(
        home.path(),
        &["--json", "export", "--out", existing.to_str().unwrap()],
    );
    assert_eq!(code(&output), 2);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["code"], "usage");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap()
            .contains("leads.xlsx"),
        "{value}"
    );
    assert_eq!(std::fs::read_to_string(&existing).unwrap(), "old");

    let first = run(home.path(), &["--json", "export"]);
    assert_eq!(
        code(&first),
        0,
        "{}",
        String::from_utf8_lossy(&first.stdout)
    );
    let first: Value = serde_json::from_slice(&first.stdout).unwrap();
    let first_path = first["data"]["path"].as_str().unwrap().to_string();
    let second = run(home.path(), &["--json", "export"]);
    assert_eq!(
        code(&second),
        0,
        "{}",
        String::from_utf8_lossy(&second.stdout)
    );
    let second: Value = serde_json::from_slice(&second.stdout).unwrap();
    let second_path = second["data"]["path"].as_str().unwrap().to_string();
    assert_ne!(first_path, second_path);
    assert!(second_path.contains("-2"), "{second_path}");
    assert!(Path::new(&first_path).is_file());
    assert!(Path::new(&second_path).is_file());
}

#[test]
fn terminal_text_drops_control_characters_but_json_keeps_them() {
    let home = tempdir().unwrap();
    create_profile(home.path());
    let name = "\x1b[31mSam\x1b[0m Lee";
    let id = add_contact(home.path(), name, "sam@sample.example");
    let output = run(home.path(), &["contact", "show", &id]);
    assert_eq!(
        code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains('\x1b'), "{stdout:?}");
    assert!(stdout.contains("Sam"), "{stdout}");

    let output = run(home.path(), &["--json", "contact", "show", &id]);
    assert_eq!(
        code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        value["data"]["name"].as_str().unwrap().contains('\x1b'),
        "{value}"
    );
}
