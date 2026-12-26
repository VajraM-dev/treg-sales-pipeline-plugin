use crate::Result;
use crate::error::{Error, Kind};

const SHARED_DOMAINS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "msn.com",
    "yahoo.com",
    "ymail.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "aol.com",
    "protonmail.com",
    "proton.me",
    "gmx.com",
    "gmx.net",
    "mail.com",
    "zoho.com",
    "yandex.com",
    "fastmail.com",
    "hey.com",
    "linkedin.com",
    "facebook.com",
    "instagram.com",
    "twitter.com",
    "x.com",
    "github.com",
    "gitlab.com",
    "youtube.com",
    "tiktok.com",
    "wixsite.com",
    "wordpress.com",
    "blogspot.com",
    "squarespace.com",
    "shopify.com",
    "web.de",
    "t-online.de",
    "freenet.de",
    "posteo.de",
    "mailbox.org",
    "orange.fr",
    "free.fr",
    "laposte.net",
    "wanadoo.fr",
    "sfr.fr",
    "libero.it",
    "virgilio.it",
    "tiscali.it",
    "wp.pl",
    "o2.pl",
    "onet.pl",
    "interia.pl",
    "seznam.cz",
    "ziggo.nl",
    "kpnmail.nl",
    "planet.nl",
    "telenet.be",
    "skynet.be",
    "btinternet.com",
    "sky.com",
    "eircom.net",
    "telia.com",
    "rediffmail.com",
    "tutanota.com",
    "tuta.io",
    "pm.me",
    "qq.com",
    "163.com",
];

/// Free mail brands that are shared under every public suffix, such as `yahoo.co.uk`.
const SHARED_DOMAIN_LABELS: &[&str] = &["yahoo", "ymail", "hotmail", "outlook", "live", "gmx"];

/// Shared mailboxes such as `info@` are not a named person's address.
const SHARED_MAILBOXES: &[&str] = &[
    "info",
    "contact",
    "hello",
    "sales",
    "office",
    "support",
    "admin",
    "team",
    "help",
    "hi",
    "hey",
    "billing",
    "accounts",
    "enquiries",
    "enquiry",
    "jobs",
    "careers",
    "press",
    "media",
    "marketing",
    "reception",
    "general",
    "service",
    "services",
    "customerservice",
    "customercare",
    "hr",
    "finance",
    "orders",
    "mail",
    "email",
    "webmaster",
    "postmaster",
    "noreply",
    "donotreply",
    "privacy",
    "legal",
    "welcome",
];

/// The host of a web address in lowercase, without its port. Empty when there is none.
pub fn url_host(url: &str) -> String {
    let trimmed = url.trim();
    let after_scheme = trimmed.split_once("://").map_or(trimmed, |(_, rest)| rest);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match host_port.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => host_port,
    };
    host.trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

/// The registrable domain in lowercase, from a domain or web address.
pub fn normalize_domain(input: &str) -> Result<String> {
    let bad = || Error::new(Kind::Usage, "usage", "Enter a valid web domain.");
    let host = url_host(input);
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || host.parse::<std::net::IpAddr>().is_ok()
        || host
            .split('.')
            .all(|label| !label.is_empty() && label.bytes().all(|b| b.is_ascii_digit()))
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return Err(bad());
    }
    psl::domain_str(&host).map(str::to_owned).ok_or_else(bad)
}

/// The company domain in an email address. `None` for free mail and shared platforms.
pub fn email_domain(email: &str) -> Option<String> {
    let (_, host) = email.trim().rsplit_once('@')?;
    let domain = normalize_domain(host).unwrap_or_else(|_| host.to_lowercase());
    (!domain.is_empty() && !is_shared_domain(&domain)).then_some(domain)
}

/// True for a person's own mailbox, false for shared mailboxes such as `info@`.
pub fn is_named_address(email: &str) -> bool {
    let local = email
        .split('@')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let local = local.split('+').next().unwrap_or("");
    let compact: String = local.chars().filter(char::is_ascii_alphanumeric).collect();
    if compact.is_empty() {
        return true;
    }
    !SHARED_MAILBOXES.iter().any(|shared| *shared == compact)
}

/// True for free mail providers and shared platforms.
pub fn is_shared_domain(domain: &str) -> bool {
    let lower = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    let registrable = psl::domain_str(&lower).unwrap_or(&lower);
    let brand = registrable.split('.').next().unwrap_or("");
    SHARED_DOMAIN_LABELS.contains(&brand)
        || SHARED_DOMAINS
            .iter()
            .any(|shared| shared.eq_ignore_ascii_case(registrable))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_mailboxes_are_not_named() {
        for shared in [
            "info@example.com",
            "contact@example.com",
            "hello@example.com",
            "sales@example.com",
            "office@example.com",
            "support@example.com",
            "admin@example.com",
            "Info+alerts@example.com",
        ] {
            assert!(!is_named_address(shared), "{shared}");
        }
        for named in [
            "owen@example.com",
            "owen.smith@example.com",
            "OWEN@example.com",
        ] {
            assert!(is_named_address(named), "{named}");
        }
    }

    #[test]
    fn european_free_mail_is_shared() {
        for shared in [
            "web.de",
            "t-online.de",
            "freenet.de",
            "posteo.de",
            "mailbox.org",
            "orange.fr",
            "free.fr",
            "laposte.net",
            "wanadoo.fr",
            "sfr.fr",
            "libero.it",
            "virgilio.it",
            "tiscali.it",
            "wp.pl",
            "o2.pl",
            "onet.pl",
            "interia.pl",
            "seznam.cz",
            "ziggo.nl",
            "kpnmail.nl",
            "planet.nl",
            "telenet.be",
            "skynet.be",
            "btinternet.com",
            "sky.com",
            "eircom.net",
            "telia.com",
            "rediffmail.com",
            "tutanota.com",
            "tuta.io",
            "pm.me",
            "qq.com",
            "163.com",
        ] {
            assert!(is_shared_domain(shared), "{shared}");
        }
        for shared in [
            "yahoo.co.uk",
            "ymail.co.uk",
            "hotmail.de",
            "outlook.fr",
            "live.co.jp",
            "gmx.at",
        ] {
            assert!(is_shared_domain(shared), "{shared}");
        }
        assert!(!is_shared_domain("kestrelfoods.example"));
    }

    #[test]
    fn ip_addresses_are_not_domains() {
        for bad in [
            "192.168.1.1",
            "http://10.0.0.1:8080/path",
            "http://127.0.0.1/",
            "http://[::1]/",
        ] {
            assert!(normalize_domain(bad).is_err(), "{bad}");
        }
    }
}
