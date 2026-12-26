//! Runs the user's own `treg` command.

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use crate::Result;
use crate::error::{Error, Kind};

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
    /// Looks only in the absolute folders of `path`, the value of PATH.
    pub fn find(path: &OsStr) -> Result<TregCommand> {
        let name = format!("treg{}", std::env::consts::EXE_SUFFIX);
        for folder in std::env::split_paths(path) {
            if !folder.is_absolute() {
                continue;
            }
            let candidate = folder.join(&name);
            if candidate.is_file() {
                return Ok(TregCommand {
                    program: candidate,
                    timeout: Duration::from_secs(120),
                });
            }
        }
        Err(Error::new(
            Kind::Failure,
            "treg_missing",
            "treg was not found on the system path. Install the Treg CLI and try again.",
        ))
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
        let args = call_args(method, endpoint, body, cap_micro, idem_key)?;
        let body_text = match method {
            Method::Post => Some(
                serde_json::to_string(body)
                    .map_err(|_| failed("The lookup request could not be prepared."))?,
            ),
            Method::Get => None,
        };
        let input = body_text.as_deref().map(str::as_bytes);
        match run_program(&self.program, &args, input, self.timeout)? {
            Finished::Timeout => Err(Error::new(
                Kind::Failure,
                "lookup_held",
                "treg did not answer in time. The lookup is on hold and can be retried with the same key.",
            )),
            Finished::Done(out) => {
                // For an HTTP error such as 404, treg exits with 1 but still prints the answer and charge.
                let reply = parse_reply(&out.stdout);
                if out.success || reply.as_ref().is_ok_and(|reply| reply.http_status >= 400) {
                    reply
                } else {
                    Err(failed("treg could not complete the lookup."))
                }
            }
        }
    }

    fn price(&self, endpoint: &str, rows: u32, ceiling_micro: i64) -> Result<Price> {
        let args = vec![
            "catalog".to_string(),
            "get".to_string(),
            endpoint.to_string(),
            "--json".to_string(),
        ];
        match run_program(&self.program, &args, None, self.timeout)? {
            Finished::Timeout => Err(failed("treg did not answer in time.")),
            Finished::Done(out) => {
                if !out.success {
                    return Err(failed("treg could not read the lookup price."));
                }
                let catalog: Value = serde_json::from_str(out.stdout.trim())
                    .map_err(|_| failed("treg sent a price that could not be read."))?;
                price_from_catalog(&catalog, rows, ceiling_micro)
            }
        }
    }

    fn check(&self) -> Result<String> {
        let args = vec!["--version".to_string()];
        match run_program(&self.program, &args, None, self.timeout)? {
            Finished::Timeout => Err(failed("treg did not answer in time.")),
            Finished::Done(out) => {
                if !out.success {
                    let detail = out.stderr.trim();
                    return Err(if detail.is_empty() {
                        failed("treg is not ready.")
                    } else {
                        failed(&format!("treg is not ready: {detail}"))
                    });
                }
                let version = out.stdout.trim();
                if version.is_empty() {
                    Err(failed("treg did not report its version."))
                } else {
                    Ok(version.to_string())
                }
            }
        }
    }
}

fn failed(message: &str) -> Error {
    Error::new(Kind::Failure, "treg_failed", message)
}

fn needs_person(message: &str) -> Error {
    Error::new(Kind::NeedsPerson, "needs_person", message)
}

fn usage_error() -> Error {
    Error::new(
        Kind::Usage,
        "usage",
        "Each field of a GET lookup body must be text, a number or true or false.",
    )
}

fn format_usd(micro: i64) -> String {
    let sign = if micro < 0 { "-" } else { "" };
    let value = micro.unsigned_abs();
    let whole = value / 1_000_000;
    let frac = value % 1_000_000;
    if frac == 0 {
        format!("{sign}{whole}")
    } else {
        let mut text = format!("{frac:06}");
        while text.ends_with('0') {
            text.pop();
        }
        format!("{sign}{whole}.{text}")
    }
}

fn query_value(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn call_args(
    method: Method,
    endpoint: &str,
    body: &Value,
    cap_micro: i64,
    idem_key: &str,
) -> Result<Vec<String>> {
    let mut args = vec![
        "--json".to_string(),
        "call".to_string(),
        endpoint.to_string(),
    ];
    match method {
        Method::Post => {
            args.push("--method".to_string());
            args.push("POST".to_string());
            args.push("--data".to_string());
            args.push("@-".to_string());
        }
        Method::Get => {
            args.push("--method".to_string());
            args.push("GET".to_string());
            let fields = body.as_object().ok_or_else(usage_error)?;
            for (name, value) in fields {
                let text = query_value(value).ok_or_else(usage_error)?;
                args.push("--query".to_string());
                args.push(format!("{name}={text}"));
            }
        }
    }
    args.push("-H".to_string());
    args.push(format!("X-Treg-Route-Max-Cost: {}", format_usd(cap_micro)));
    args.push("-H".to_string());
    args.push(format!("Idempotency-Key: {idem_key}"));
    // Without strict filters a provider may ignore the country or the company.
    // hunter ignores the country even then.
    let routing: &[&str] = match endpoint {
        "treg.companies.search" => &[
            "X-Treg-Route-Strict-Filters: 1",
            "X-Treg-Route-Prefer: leadocean,aiark",
            "X-Treg-Route-Exclude: hunter",
        ],
        "treg.people.search" => &["X-Treg-Route-Strict-Filters: 1"],
        _ => &[],
    };
    for header in routing {
        args.push("-H".to_string());
        args.push(header.to_string());
    }
    Ok(args)
}

fn parse_reply(stdout: &str) -> Result<Reply> {
    let root: Value = serde_json::from_str(stdout.trim())
        .map_err(|_| failed("treg sent an answer that could not be read."))?;
    let meta = root
        .get("_treg")
        .and_then(Value::as_object)
        .ok_or_else(|| failed("treg sent an answer without call details."))?;
    let http_status = meta
        .get("http_status")
        .and_then(Value::as_u64)
        .and_then(|v| u16::try_from(v).ok())
        .ok_or_else(|| failed("treg sent an answer without a status."))?;
    let call_id = meta
        .get("call_id")
        .and_then(Value::as_str)
        .ok_or_else(|| failed("treg sent an answer without a call id."))?
        .to_string();
    let charged_micro = meta
        .get("charged_micro")
        .and_then(Value::as_i64)
        .filter(|&charge| charge >= 0);
    let result = root.get("result").cloned().unwrap_or(Value::Null);
    Ok(Reply {
        result,
        charged_micro,
        call_id,
        http_status,
    })
}

struct Ran {
    stdout: String,
    stderr: String,
    success: bool,
}

enum Finished {
    Done(Ran),
    Timeout,
}

fn run_program(
    program: &Path,
    args: &[String],
    input: Option<&[u8]>,
    timeout: Duration,
) -> Result<Finished> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            Error::new(
                Kind::Failure,
                "treg_missing",
                "treg was not found. Install the Treg CLI and try again.",
            )
        } else {
            failed("treg could not be started.")
        }
    })?;

    let writer = match (input, child.stdin.take()) {
        (Some(bytes), Some(mut stdin)) => {
            let bytes = bytes.to_vec();
            Some(std::thread::spawn(move || {
                let _ = stdin.write_all(&bytes);
            }))
        }
        _ => None,
    };
    let stdout = child.stdout.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            pipe.read_to_end(&mut buf).map(|_| buf)
        })
    });
    let stderr = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            pipe.read_to_end(&mut buf).map(|_| buf)
        })
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Ok(Finished::Timeout);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return Err(failed("treg could not be checked.")),
        }
    };

    loop {
        let writer_done = writer.as_ref().is_none_or(|handle| handle.is_finished());
        let stdout_done = stdout.as_ref().is_none_or(|handle| handle.is_finished());
        let stderr_done = stderr.as_ref().is_none_or(|handle| handle.is_finished());
        if writer_done && stdout_done && stderr_done {
            break;
        }
        if start.elapsed() >= timeout {
            return Ok(Finished::Timeout);
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    if let Some(handle) = writer {
        let _ = handle.join();
    }
    let out_bytes = stdout
        .and_then(|handle| handle.join().ok())
        .and_then(|read| read.ok())
        .unwrap_or_default();
    let err_bytes = stderr
        .and_then(|handle| handle.join().ok())
        .and_then(|read| read.ok())
        .unwrap_or_default();
    let stdout = String::from_utf8(out_bytes)
        .map_err(|_| failed("treg sent an answer that could not be read."))?;
    let stderr = String::from_utf8_lossy(&err_bytes).trim().to_string();
    Ok(Finished::Done(Ran {
        stdout,
        stderr,
        success: status.success(),
    }))
}

#[derive(Debug, Clone, Copy)]
struct Decimal {
    negative: bool,
    mantissa: u128,
    scale: u32,
}

fn parse_decimal(input: &str) -> Option<Decimal> {
    let text = input.trim();
    let (negative, rest) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    if rest.is_empty() {
        return None;
    }
    let (number, exponent) = match rest.find(['e', 'E']) {
        Some(index) => (&rest[..index], Some(&rest[index + 1..])),
        None => (rest, None),
    };
    let mut digits = String::new();
    let mut frac_len = 0i64;
    let mut seen_dot = false;
    let mut seen_digit = false;
    for ch in number.chars() {
        if ch == '.' {
            if seen_dot {
                return None;
            }
            seen_dot = true;
        } else if ch.is_ascii_digit() {
            seen_digit = true;
            digits.push(ch);
            if seen_dot {
                frac_len += 1;
            }
        } else {
            return None;
        }
    }
    if !seen_digit {
        return None;
    }
    let exp: i64 = match exponent {
        Some(text) => {
            if text.is_empty() {
                return None;
            }
            let value: i64 = text.parse().ok()?;
            if !(-100..=100).contains(&value) {
                return None;
            }
            value
        }
        None => 0,
    };
    let mut mantissa = 0u128;
    for byte in digits.bytes() {
        mantissa = mantissa
            .checked_mul(10)?
            .checked_add(u128::from(byte - b'0'))?;
    }
    let mut scale = frac_len - exp;
    if scale < 0 {
        let power = u32::try_from(-scale).ok()?;
        mantissa = mantissa.checked_mul(10u128.checked_pow(power)?)?;
        scale = 0;
    }
    let mut scale = u32::try_from(scale).ok()?;
    while scale > 0 && mantissa.is_multiple_of(10) {
        mantissa /= 10;
        scale -= 1;
    }
    Some(Decimal {
        negative,
        mantissa,
        scale,
    })
}

fn decimal_from_value(value: &Value) -> Option<Decimal> {
    match value {
        Value::Number(number) => parse_decimal(&number.to_string()),
        Value::String(text) => parse_decimal(text),
        _ => None,
    }
}

fn decimal_micros_ceil(decimal: Decimal, factor: u128) -> Option<u128> {
    if decimal.negative {
        return None;
    }
    let numerator = decimal.mantissa.checked_mul(factor)?;
    if numerator == 0 {
        return Some(0);
    }
    if decimal.scale <= 6 {
        let multiplier = 10u128.checked_pow(6 - decimal.scale)?;
        numerator.checked_mul(multiplier)
    } else {
        let denominator = 10u128.checked_pow(decimal.scale - 6)?;
        Some(numerator.div_ceil(denominator))
    }
}

fn decimal_micros(decimal: Decimal, factor: u128) -> Option<i64> {
    let micros = decimal_micros_ceil(decimal, factor)?;
    i64::try_from(micros).ok()
}

fn positive_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Number(number) => {
            if let Some(value) = number.as_u64() {
                (value > 0).then_some(value)
            } else if let Some(value) = number.as_i64() {
                u64::try_from(value).ok().filter(|&value| value > 0)
            } else {
                let value = number.as_f64()?;
                if value > 0.0 && value.fract() == 0.0 && value <= u64::MAX as f64 {
                    Some(value as u64)
                } else {
                    None
                }
            }
        }
        _ => None,
    }
}

fn cost_per(cost: &Value) -> Result<u64> {
    match cost.get("per") {
        None | Some(Value::Null) => Ok(1),
        Some(value) => {
            positive_u64(value).ok_or_else(|| needs_person("The cost of this lookup is not known."))
        }
    }
}

fn routed_cap(cost: Option<&Value>, ceiling_micro: i64) -> i64 {
    let mut cap = ceiling_micro;
    let Some(fields) = cost.and_then(Value::as_object) else {
        return cap;
    };
    for name in ["max_usd", "usd_max"] {
        let Some(Value::Number(number)) = fields.get(name) else {
            continue;
        };
        let Some(decimal) = parse_decimal(&number.to_string()) else {
            continue;
        };
        if decimal.negative || decimal.mantissa == 0 {
            continue;
        }
        let Some(Ok(value)) = decimal_micros_ceil(decimal, 1).map(i64::try_from) else {
            continue;
        };
        if value > 0 && value < cap {
            cap = value;
        }
    }
    cap
}

fn routed_likely(cost: Option<&Value>, cap: i64) -> i64 {
    let Some(cost) = cost else {
        return cap;
    };
    let Some(value) = cost.get("usd").filter(|value| !value.is_null()) else {
        return cap;
    };
    let Some(decimal) = decimal_from_value(value) else {
        return cap;
    };
    if decimal.negative {
        return cap;
    }
    let Some(likely) = decimal_micros(decimal, 1) else {
        return cap;
    };
    let varies = cost.get("varies").and_then(Value::as_bool) == Some(true);
    if likely == 0 && varies {
        return cap;
    }
    likely.min(cap)
}

fn direct_price(cost: Option<&Value>, rows: u32, ceiling_micro: i64) -> Result<Price> {
    let unknown = || needs_person("The cost of this lookup is not known.");
    let over = || needs_person("The cost of this lookup may be more than allowed.");
    let Some(cost) = cost else {
        return Err(unknown());
    };
    if cost.get("varies").and_then(Value::as_bool) == Some(true) {
        return Err(unknown());
    }
    let kind = cost
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(unknown)?;
    let usd = || {
        cost.get("usd")
            .filter(|value| !value.is_null())
            .and_then(decimal_from_value)
            .ok_or_else(unknown)
    };
    let worst = match kind {
        "free" => 0,
        "per_call" | "per_success" => {
            let per = cost_per(cost)?;
            decimal_micros(usd()?, u128::from(per)).ok_or_else(unknown)?
        }
        "per_result" => {
            let has_rows = cost
                .get("reserve")
                .and_then(|reserve| reserve.get("rows"))
                .is_some_and(|rows| !rows.is_null());
            if !has_rows {
                return Err(unknown());
            }
            let per = cost_per(cost)?;
            let blocks = u64::from(rows).div_ceil(per);
            let effective = blocks.checked_mul(per).ok_or_else(unknown)?;
            decimal_micros(usd()?, u128::from(effective)).ok_or_else(unknown)?
        }
        _ => return Err(unknown()),
    };
    if worst > ceiling_micro {
        return Err(over());
    }
    Ok(Price {
        likely_micro: worst,
        max_micro: worst,
        free_left: None,
    })
}

fn price_from_catalog(catalog: &Value, rows: u32, ceiling_micro: i64) -> Result<Price> {
    if ceiling_micro < 0 {
        return Err(needs_person(
            "The allowed cost for this lookup is not valid.",
        ));
    }
    let endpoint = catalog.get("endpoint");
    let kind = endpoint
        .and_then(|endpoint| endpoint.get("kind"))
        .and_then(Value::as_str);
    let cost = endpoint.and_then(|endpoint| endpoint.get("cost"));
    if kind == Some("routed") {
        let cap = routed_cap(cost, ceiling_micro);
        let likely = routed_likely(cost, cap);
        return Ok(Price {
            likely_micro: likely,
            max_micro: cap,
            free_left: None,
        });
    }
    direct_price(cost, rows, ceiling_micro)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_reply_metadata() {
        let reply = parse_reply(
            r#"{"_treg":{"http_status":201,"call_id":"call-7","charged_micro":4000},"result":{"output":{"email":"a@b.example"}}}"#,
        )
        .unwrap();
        assert_eq!(reply.result["output"]["email"], "a@b.example");
        assert_eq!((reply.http_status, reply.call_id.as_str()), (201, "call-7"));
        assert_eq!(reply.charged_micro, Some(4_000));

        let missing =
            parse_reply(r#"{"_treg":{"http_status":200,"call_id":"c"},"result":{}}"#).unwrap();
        assert_eq!(missing.charged_micro, None);

        let negative = parse_reply(
            r#"{"_treg":{"http_status":200,"call_id":"c","charged_micro":-1},"result":{}}"#,
        )
        .unwrap();
        assert_eq!(negative.charged_micro, None);

        assert_eq!(
            parse_reply(r#"{"_treg": not json"#).unwrap_err().code,
            "treg_failed"
        );
        assert_eq!(
            parse_reply(r#"{"result":{}}"#).unwrap_err().code,
            "treg_failed"
        );
    }

    #[test]
    fn builds_post_and_get_arguments() {
        let post = call_args(
            Method::Post,
            "treg.people.email.find",
            &json!({"name": "Ada"}),
            250_000,
            "key-1",
        )
        .unwrap();
        assert_eq!(post[0], "--json");
        assert_eq!(post[1], "call");
        assert_eq!(post[2], "treg.people.email.find");
        assert!(post.windows(2).any(|pair| pair == ["--method", "POST"]));
        assert!(post.windows(2).any(|pair| pair == ["--data", "@-"]));
        assert!(post.contains(&"X-Treg-Route-Max-Cost: 0.25".to_string()));
        assert!(post.contains(&"Idempotency-Key: key-1".to_string()));

        let get = call_args(
            Method::Get,
            "treg.people.search",
            &json!({"full_name": "Owen O'Neil & Sons", "limit": 5, "exact": true}),
            100_000,
            "key-2",
        )
        .unwrap();
        assert!(get.windows(2).any(|pair| pair == ["--method", "GET"]));
        assert!(!get.contains(&"--data".to_string()));
        assert!(get.contains(&"full_name=Owen O'Neil & Sons".to_string()));
        assert!(get.contains(&"limit=5".to_string()));
        assert!(get.contains(&"exact=true".to_string()));
        assert!(get.contains(&"X-Treg-Route-Max-Cost: 0.1".to_string()));

        for body in [
            json!({"value": ["x"]}),
            json!({"value": {"x": 1}}),
            json!(["x"]),
        ] {
            let error = call_args(Method::Get, "ep", &body, 100_000, "key").unwrap_err();
            assert_eq!(error.code, "usage");
        }
    }

    #[test]
    fn finds_only_in_absolute_folders() {
        let folder = tempfile::tempdir().unwrap();
        let bin = folder.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let name = format!("treg{}", std::env::consts::EXE_SUFFIX);
        std::fs::write(bin.join(&name), b"").unwrap();

        assert_eq!(
            TregCommand::find(OsStr::new(".")).err().unwrap().code,
            "treg_missing"
        );
        assert_eq!(
            TregCommand::find(OsStr::new("")).err().unwrap().code,
            "treg_missing"
        );

        let path = std::env::join_paths([OsStr::new("."), bin.as_os_str()]).unwrap();
        let found = TregCommand::find(&path).unwrap();
        assert_eq!(found.program, bin.join(name));
        assert_eq!(found.timeout, Duration::from_secs(120));
    }

    #[test]
    fn prices_routed_endpoints_with_our_ceiling() {
        let varies = json!({"type": "per_success", "value": 0.0, "usd": 0.0,
            "currency": "USD", "per": 1, "unit": "call", "varies": true,
            "note": "a call is capped at $1"});
        let listed = json!({"type": "per_success", "value": 0.004, "usd": 0.004,
            "currency": "USD", "per": 1, "unit": "call"});
        let lower = json!({"type": "per_success", "value": 0.004, "usd": 0.003,
            "currency": "USD", "per": 1, "unit": "call", "max_usd": 0.05});
        for (cost, likely, cap) in [
            (varies, 100_000, 100_000),
            (listed, 4_000, 100_000),
            (lower, 3_000, 50_000),
        ] {
            let catalog = json!({"endpoint": {"id": "fixture", "kind": "routed", "cost": cost}});
            let price = price_from_catalog(&catalog, 5, 100_000).unwrap();
            assert_eq!((price.likely_micro, price.max_micro), (likely, cap));
        }
    }

    #[test]
    fn routed_cap_reads_only_positive_usd_maximums() {
        let cost = json!({
            "type": "per_success",
            "usd": 0.004,
            "per": 1,
            "max_rows": 5,
            "max_micro": 1,
            "max_usd": 0,
            "usd_max": 0.02
        });
        let catalog = json!({"endpoint": {
            "id": "fixture",
            "kind": "routed",
            "max_usd": 0.000001,
            "cost": cost
        }});
        let price = price_from_catalog(&catalog, 5, 100_000).unwrap();
        assert_eq!(price.max_micro, 20_000);

        let zero = json!({"type": "per_success", "usd": 0.004, "per": 1,
            "max_usd": 0, "usd_max": 0});
        let catalog = json!({"endpoint": {"id": "fixture", "kind": "routed", "cost": zero}});
        let price = price_from_catalog(&catalog, 5, 100_000).unwrap();
        assert_eq!(price.max_micro, 100_000);
    }

    #[test]
    fn prices_direct_endpoints_at_the_worst_case() {
        let rows = json!({"rows": {"param": "body.limit", "default": {"value": 10}, "max": 100}});
        let per_result = json!({"type": "per_result", "value": 1, "usd": 0.001,
            "currency": "credit", "per": 1, "unit": "record", "reserve": rows});
        let block = json!({"type": "per_result", "value": 1.5, "usd": 0.0015,
            "currency": "credit", "per": 50, "unit": "review", "reserve": rows});
        let per_call = json!({"type": "per_call", "value": 2, "usd": 0.04,
            "currency": "credit", "per": 1, "unit": "call"});
        let free =
            json!({"type": "free", "value": 0, "usd": 0.0, "currency": "USD", "unit": "call"});
        for (cost, worst) in [
            (per_result, 5_000),
            (block, 75_000),
            (per_call, 40_000),
            (free, 0),
        ] {
            let catalog = json!({"endpoint": {"id": "fixture", "kind": "data", "cost": cost}});
            let price = price_from_catalog(&catalog, 5, 100_000).unwrap();
            assert_eq!(price.max_micro, worst);
            assert_eq!(price.likely_micro, worst);
            if worst > 0 {
                assert_eq!(
                    price_from_catalog(&catalog, 5, worst - 1).unwrap_err().code,
                    "needs_person"
                );
            }
        }

        let tiny = json!({"type": "per_call", "usd": 0.0000003, "per": 1});
        let price =
            price_from_catalog(&json!({"endpoint": {"kind": "data", "cost": tiny}}), 5, 100)
                .unwrap();
        assert_eq!(price.max_micro, 1, "rounds up to a whole millionth");
    }

    #[test]
    fn refuses_unknown_direct_prices() {
        let rows = json!({"rows": {"param": "body.limit", "default": {"value": 10}, "max": 100}});
        for cost in [
            json!({"type": "per_success", "value": null, "currency": "credit", "per": 1, "unit": "page"}),
            json!({"type": "per_success", "value": 0, "usd": 0.0, "per": 1, "unit": "call", "varies": true}),
            json!({"type": "per_result", "value": 0.003, "usd": 0.003, "unit": "record"}),
            json!({"type": "table", "usd": 0.01}),
            json!({"type": "per_result", "per": 1, "reserve": rows}),
            Value::Null,
        ] {
            let catalog = json!({"endpoint": {"id": "fixture", "kind": "data", "cost": cost}});
            let error = price_from_catalog(&catalog, 5, 100_000).unwrap_err();
            assert_eq!(error.code, "needs_person", "{cost}");
        }
    }
}
