use crate::Result;

/// "3.50" gives 3_500_000. Refuses zero, negatives, exponents and more than six decimals.
pub fn parse_usd(input: &str) -> Result<i64> {
    todo!()
}
