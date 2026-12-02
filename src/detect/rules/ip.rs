//! IPv4 and IPv6 addresses. Candidates are validated with the standard
//! library parsers (no networking involved).

use super::lazy_regex;
use crate::detect::util::{char_after, char_before};
use crate::detect::{Confidence, Finding, Rule, Source};
use std::net::{Ipv4Addr, Ipv6Addr};

lazy_regex!(V4, r"\d{1,3}(?:\.\d{1,3}){3}");
lazy_regex!(V6, r"(?i)[0-9a-f:]*:[0-9a-f]*:[0-9a-f:.]*");

pub struct IpAddresses;

impl Rule for IpAddresses {
    fn id(&self) -> &'static str {
        "ip"
    }
    fn label(&self) -> &'static str {
        "IP addresses"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        let mut out = Vec::new();
        for m in V4.find_iter(text) {
            let before_ok = !char_before(text, m.start()).is_some_and(|c| c.is_alphanumeric() || c == '.');
            let rest = &text[m.end()..];
            let after_ok = !char_after(text, m.end()).is_some_and(char::is_alphanumeric)
                && !(rest.starts_with('.') && rest[1..].starts_with(|c: char| c.is_ascii_digit()));
            if before_ok && after_ok && m.as_str().parse::<Ipv4Addr>().is_ok() {
                out.push(Finding::new(m.range(), Confidence::High).kind("IPv4"));
            }
        }
        for m in V6.find_iter(text) {
            if char_before(text, m.start()).is_some_and(|c| c.is_alphanumeric() || c == ':')
                || char_after(text, m.end()).is_some_and(char::is_alphanumeric)
            {
                continue;
            }
            // Drop sentence punctuation; keep "::" endings.
            let s = m.as_str().trim_end_matches('.');
            let s = if s.ends_with(':') && !s.ends_with("::") { &s[..s.len() - 1] } else { s };
            let has_hex = s.chars().filter(char::is_ascii_hexdigit).count() >= 1;
            if s.matches(':').count() >= 2 && has_hex && s.parse::<Ipv6Addr>().is_ok() {
                out.push(Finding::new(m.start()..m.start() + s.len(), Confidence::High).kind("IPv6"));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::strs;

    #[test]
    fn finds_ips() {
        let t = "host 192.168.1.20, gw 10.0.0.1. v6 2001:db8::8a2e:370:7334 and ::1 and fe80::1.";
        assert_eq!(strs(&IpAddresses, t), ["192.168.1.20", "10.0.0.1", "2001:db8::8a2e:370:7334", "::1", "fe80::1"]);
    }

    #[test]
    fn ignores_non_ips() {
        let t = "time 12:30:45, version 1.2.3.4.5, 999.1.1.1, mac 00:1A:2B:3C:4D:5E";
        assert!(strs(&IpAddresses, t).is_empty(), "{:?}", strs(&IpAddresses, t));
    }
}
