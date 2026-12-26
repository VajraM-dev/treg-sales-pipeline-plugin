//! Stand-in for the `treg` command. It reads `fake.json` from its own folder, so every test can
//! have its own copy with its own behaviour, and adds one line per run to `log.jsonl` there.
//!
//! `fake.json`: `{"calls":[{"if":"text in the body","do":["timeout","success"],"output":{},"charged":4000}],
//! "catalog":{}}`. The first rule whose `if` is in the body or query answers. `do` lists what each call in turn
//! does, and its last entry repeats.

use std::io::{Read, Write};

use serde_json::{Value, json};

fn main() {
    let folder = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let config: Value =
        serde_json::from_str(&std::fs::read_to_string(folder.join("fake.json")).unwrap()).unwrap();
    let has = |word: &str| args.iter().any(|a| a == word);
    let calling = has("call");

    let mut stdin = String::new();
    if calling {
        std::io::stdin().read_to_string(&mut stdin).unwrap();
    }
    let query: Vec<&String> = args
        .windows(2)
        .filter(|pair| pair[0] == "--query")
        .map(|pair| &pair[1])
        .collect();
    let input = format!("{stdin} {query:?}");
    let rule = config["calls"].as_array().and_then(|rules| {
        rules
            .iter()
            .position(|r| calling && input.contains(r["if"].as_str().unwrap_or("")))
    });
    let key = args
        .iter()
        .find_map(|a| a.strip_prefix("Idempotency-Key:"))
        .map(str::trim);
    let log = folder.join("log.jsonl");
    let earlier = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|l| calling && l["rule"] == json!(rule))
        .count();
    let line = json!({"args": args, "key": key, "stdin": stdin, "query": query, "rule": rule});
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .unwrap()
        .write_all(format!("{line}\n").as_bytes())
        .unwrap();

    if !calling {
        match () {
            _ if has("catalog") => println!("{}", config["catalog"]),
            _ if has("whoami") => println!(r#"{{"registry":"https://treg.to","team":"fixture"}}"#),
            _ => println!("treg 0.0.0"),
        }
        return;
    }
    let Some(rule) = rule else {
        eprintln!("fake treg has no rule for this call");
        std::process::exit(1);
    };
    let rule = &config["calls"][rule];
    let steps = rule["do"].as_array().unwrap();
    let step = steps[earlier.min(steps.len() - 1)].as_str().unwrap();

    let mut output = rule["output"].clone();
    let mut meta = json!({"http_status": 200, "call_id": format!("call-{earlier}"),
        "charged_micro": rule["charged"].as_i64().unwrap_or(0)});
    match step {
        "success" => {}
        "empty" => {
            for (_, value) in output.as_object_mut().unwrap() {
                *value = if value.is_array() {
                    json!([])
                } else {
                    Value::Null
                };
            }
            meta["charged_micro"] = json!(0);
        }
        "missing_charge" => {
            meta.as_object_mut().unwrap().remove("charged_micro");
        }
        // Longer than any limit a test sets.
        "timeout" => std::thread::sleep(std::time::Duration::from_secs(30)),
        "malformed" => {
            println!("{{\"_treg\": not json");
            return;
        }
        "crash" => std::process::exit(101),
        // The real command prints the answer and exits with 1 for an HTTP error.
        "not_found" => {
            meta["http_status"] = json!(404);
            meta["charged_micro"] = json!(0);
            println!(
                "{}",
                json!({"_treg": meta, "result": {"detail": "Not found."}})
            );
            std::process::exit(1);
        }
        other => panic!("fake treg cannot do {other}"),
    }
    println!(
        "{}",
        json!({"_treg": meta, "result": {"output": output, "_treg": {"served_by": "fixture"}}})
    );
}
