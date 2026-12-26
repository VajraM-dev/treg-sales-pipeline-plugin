use std::sync::LazyLock;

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

/// Used when a person agreed to email but their country has no rule.
const DEFAULT_LINES: [&str; 3] = [
    "{postal_address}",
    "I found your details here: {source}.",
    "If you would rather not hear from me, reply \"no thanks\" and I will not write again.",
];

fn lines(rule: Option<&CountryRule>) -> Vec<&str> {
    match rule {
        Some(rule) => rule.lines.iter().map(String::as_str).collect(),
        None => DEFAULT_LINES.to_vec(),
    }
}

/// The lines copied under a message, whatever the rule's result: consent does not remove them.
/// The sender's name goes before the postal address.
pub fn footer(
    rule: Option<&CountryRule>,
    sender_name: &str,
    postal_address: &str,
    source: &str,
) -> Vec<String> {
    let sender = [sender_name.trim(), postal_address.trim()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    // The source comes from a website, so it must not add lines of its own.
    let source = source.split_whitespace().collect::<Vec<_>>().join(" ");
    lines(rule)
        .into_iter()
        .map(|line| {
            line.replace("{postal_address}", &sender)
                .replace("{source}", &source)
        })
        .collect()
}

pub fn needs_postal_address(rule: Option<&CountryRule>) -> bool {
    lines(rule)
        .iter()
        .any(|line| line.contains("{postal_address}"))
}

pub fn needs_source(rule: Option<&CountryRule>) -> bool {
    lines(rule).iter().any(|line| line.contains("{source}"))
}

/// The name used in the rules, for the short forms people and lookups write.
fn full_name(country: &str) -> &str {
    let country = country.trim();
    match country.to_ascii_uppercase().as_str() {
        "UK" | "U.K." | "GB" | "GREAT BRITAIN" => "United Kingdom",
        "US" | "U.S." | "USA" | "U.S.A." | "UNITED STATES OF AMERICA" => "United States",
        "THE NETHERLANDS" | "NL" => "Netherlands",
        "DE" => "Germany",
        "DK" => "Denmark",
        "ES" => "Spain",
        "FI" => "Finland",
        "FR" => "France",
        "IE" => "Ireland",
        "IN" => "India",
        "IT" => "Italy",
        "LU" => "Luxembourg",
        "NO" => "Norway",
        "SE" => "Sweden",
        _ => country,
    }
}

impl CountryRules {
    /// The rules built into the program.
    pub fn shipped() -> &'static CountryRules {
        static RULES: LazyLock<CountryRules> = LazyLock::new(|| {
            serde_json::from_str(include_str!("../../data/country_rules.json"))
                .expect("built-in rules are valid")
        });
        &RULES
    }

    /// `named` is as in `email`.
    pub fn rule(&self, country: &str, named: bool) -> Option<&CountryRule> {
        let address = if named {
            AddressKind::Named
        } else {
            AddressKind::Generic
        };
        let country = full_name(country);
        self.rules
            .iter()
            .find(|rule| rule.country.eq_ignore_ascii_case(country) && rule.address == address)
    }

    /// `named` is true for a person's own address and false for one like `info@`.
    /// A country that is not listed is `Unknown`.
    pub fn email(&self, country: &str, named: bool) -> Permission {
        let Some(rule) = self.rule(country, named) else {
            return Permission::Unknown;
        };
        match rule.result {
            CountryResult::Allowed => Permission::Allowed {
                lines: rule.lines.clone(),
            },
            CountryResult::ConsentNeeded => Permission::ConsentNeeded,
            CountryResult::Unknown => Permission::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    const ADDRESS: &str = "1 Sample Street, Dublin, Ireland";

    fn rule(result: CountryResult, lines: &[&str]) -> CountryRule {
        CountryRule {
            country: "Ireland".into(),
            address: AddressKind::Named,
            result,
            conditions: vec![],
            lines: lines.iter().map(|line| line.to_string()).collect(),
            source_url: "https://regulator.example/email".into(),
            checked_on: date(2027, 1, 2),
            note: String::new(),
        }
    }

    #[test]
    fn a_rule_is_found_by_country_and_kind_of_address() {
        let rules = CountryRules {
            rules: vec![rule(CountryResult::Unknown, &[])],
        };
        assert!(rules.rule("ireland", true).is_some());
        assert!(rules.rule("Ireland", false).is_none());
        assert!(rules.rule("Atlantis", true).is_none());
    }

    #[test]
    fn short_country_names_find_the_same_rule() {
        let rules = CountryRules::shipped();
        for (short, full) in [
            ("UK", "United Kingdom"),
            (" usa ", "United States"),
            ("de", "Germany"),
        ] {
            assert_eq!(rules.rule(short, true).unwrap().country, full);
        }
        assert!(rules.rule("Irland", true).is_none());
    }

    #[test]
    fn the_footer_uses_the_rule_whatever_its_result() {
        for result in [
            CountryResult::Allowed,
            CountryResult::ConsentNeeded,
            CountryResult::Unknown,
        ] {
            let rule = rule(
                result,
                &["An advertisement.", "{postal_address}", "{source}"],
            );
            assert_eq!(
                footer(Some(&rule), "Alex Sample", ADDRESS, "Company\nnews"),
                [
                    "An advertisement.",
                    "Alex Sample, 1 Sample Street, Dublin, Ireland",
                    "Company news"
                ]
            );
        }
    }

    #[test]
    fn without_a_rule_the_default_lines_are_filled() {
        assert_eq!(
            footer(None, "Alex Sample", ADDRESS, "Company news"),
            [
                "Alex Sample, 1 Sample Street, Dublin, Ireland",
                "I found your details here: Company news.",
                "If you would rather not hear from me, reply \"no thanks\" and I will not write again.",
            ]
        );
        assert_eq!(footer(None, "", ADDRESS, "Company news")[0], ADDRESS);
    }

    #[test]
    fn a_postal_address_is_needed_only_when_a_line_uses_it() {
        assert!(needs_postal_address(None));
        let without = rule(CountryResult::Allowed, &["{source}"]);
        assert!(!needs_postal_address(Some(&without)));
        let with = rule(CountryResult::Allowed, &["{source}", "{postal_address}"]);
        assert!(needs_postal_address(Some(&with)));
    }
}
