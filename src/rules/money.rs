use crate::Result;
use crate::error::{Error, Kind};

/// "3.50" gives 3_500_000. Refuses zero, negatives, exponents and more than six decimals.
pub fn parse_usd(input: &str) -> Result<i64> {
    let bad = || Error::new(Kind::Usage, "usage", "Enter a positive US dollar amount.");
    let (whole, fraction) = match input.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (input, None),
    };
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let fraction = match fraction {
        Some(part) => {
            if part.is_empty() || part.len() > 6 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            part
        }
        None => "",
    };
    let whole: i64 = whole.parse().map_err(|_| bad())?;
    let mut micros = whole.checked_mul(1_000_000).ok_or_else(bad)?;
    let mut scaled = 0i64;
    for byte in fraction.bytes() {
        scaled = scaled * 10 + i64::from(byte - b'0');
    }
    for _ in fraction.len()..6 {
        scaled *= 10;
    }
    micros = micros.checked_add(scaled).ok_or_else(bad)?;
    if micros <= 0 {
        return Err(bad());
    }
    Ok(micros)
}

/// 1_200_000 gives "$1.20". Smaller parts than a cent are shown in full.
pub fn usd(micro: i64) -> String {
    let sign = if micro < 0 { "-" } else { "" };
    let value = micro.unsigned_abs();
    let whole = value / 1_000_000;
    let frac = value % 1_000_000;
    if frac.is_multiple_of(10_000) {
        format!("${sign}{whole}.{:02}", frac / 10_000)
    } else {
        format!("${sign}{whole}.{frac:06}")
    }
}
