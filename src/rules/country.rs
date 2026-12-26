use jiff::civil::Date;
use serde::Deserialize;

/// The contents of `data/country_rules.json`, a plain list.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(transparent)]
pub struct CountryRules {
    pub rules: Vec<CountryRule>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CountryRule {
    /// English name, such as "Ireland".
    pub country: String,
    pub address: AddressKind,
    pub result: CountryResult,
    pub conditions: Vec<String>,
    /// Text the message must include. May use `{postal_address}` and `{source}`.
    pub lines: Vec<String>,
    pub source_url: String,
    pub checked_on: Date,
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddressKind {
    Named,
    Generic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CountryResult {
    Allowed,
    ConsentNeeded,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Permission {
    Allowed { lines: Vec<String> },
    ConsentNeeded,
    Unknown,
}

impl CountryRules {
    /// The rules built into the program.
    pub fn shipped() -> CountryRules {
        serde_json::from_str(include_str!("../../data/country_rules.json"))
            .expect("built-in rules are valid")
    }

    /// `named` is true for a person's own address and false for one like `info@`.
    /// A country that is not listed is `Unknown`.
    pub fn email(&self, country: &str, named: bool) -> Permission {
        todo!()
    }
}
