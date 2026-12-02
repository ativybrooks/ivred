//! Combo-list lines (leaked credential lists): `email:password`,
//! `user:password`, `email:password:extra`, with `:` or `;` separators.
//! Only the password field is redacted; the email is found by the email rule.

use super::lazy_regex;
use crate::detect::{Confidence, Finding, Rule, Source};

lazy_regex!(EMAIL, r"^[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}$");
lazy_regex!(USERNAME, r"^[A-Za-z0-9._\-]{3,64}$");

/// `user:password` lines without an email are only reported when the text
/// holds at least this many combo-shaped lines (a list, not a stray
/// "Server:nginx").
const MIN_LIST_LINES: usize = 3;

struct Candidate {
    password: std::ops::Range<usize>,
    email: bool,
    /// Exactly `user:password`, no extra fields.
    two_fields: bool,
}

/// Parses one line (without its newline) starting at byte `offset`.
fn parse(line: &str, offset: usize) -> Option<Candidate> {
    let lead = line.len() - line.trim_start().len();
    let body = line.trim();
    if body.is_empty() || body.contains(char::is_whitespace) || body.contains("//") {
        return None;
    }
    let sep = body.find([':', ';']).map(|i| body.as_bytes()[i] as char)?;
    let fields: Vec<&str> = body.split(sep).collect();
    let (user, password) = (fields[0], *fields.get(1)?);
    if password.is_empty() || password.len() > 128 || !user.chars().any(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    // IPv6 addresses and MAC addresses are colon-separated hex, not combos.
    let hex = |f: &str| f.len() <= 4 && f.chars().all(|c| c.is_ascii_hexdigit());
    if (fields.len() >= 4 && fields.iter().all(|f| hex(f))) || body.parse::<std::net::Ipv6Addr>().is_ok() {
        return None;
    }
    let email = EMAIL.is_match(user);
    if !email && !USERNAME.is_match(user) {
        return None;
    }
    let start = offset + lead + user.len() + 1;
    Some(Candidate { password: start..start + password.len(), email, two_fields: fields.len() == 2 })
}

pub struct ComboList;

impl Rule for ComboList {
    fn id(&self) -> &'static str {
        "combo_list"
    }
    fn label(&self) -> &'static str {
        "Combo-list passwords"
    }
    fn find(&self, text: &str, source: Source) -> Vec<Finding> {
        let mut candidates = Vec::new();
        let (mut offset, mut lines) = (0, 0);
        for line in text.split('\n') {
            let content = line.strip_suffix('\r').unwrap_or(line);
            if !content.trim().is_empty() {
                lines += 1;
            }
            candidates.extend(parse(content, offset));
            offset += line.len() + 1;
        }
        // `user:password` without an email is only trusted in a real list:
        // a text file (OCR drops the space in "Phone:0123"), mostly made of
        // combo lines, that has email combos or is mostly two-field lines
        // (a `surname;label;value` CSV is neither).
        let n = candidates.len();
        let two = candidates.iter().filter(|c| c.two_fields).count();
        let emails = candidates.iter().any(|c| c.email);
        let list = source == Source::Text && n >= MIN_LIST_LINES && n * 2 > lines && (emails || two * 2 > n);
        candidates
            .into_iter()
            .filter(|c| c.email || list)
            .map(|c| Finding::new(c.password, Confidence::High).kind("Password"))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::strs;

    #[test]
    fn email_combos_redact_only_the_password() {
        let t = "mario.rossi@example.com:Hunter2!\r\nanna@example.org;qwerty123;extra_field\n";
        assert_eq!(strs(&ComboList, t), ["Hunter2!", "qwerty123"]);
    }

    #[test]
    fn username_combos_need_a_list() {
        assert!(strs(&ComboList, "Server:nginx").is_empty());
        let list = "gamer_01:dragon99\nalice:s3cret!\nbob.smith;letmein:2024\n";
        // The first separator wins; a ':' after ';' may be part of the
        // password, so it is redacted too (over-redacting is the safe side).
        assert_eq!(strs(&ComboList, list), ["dragon99", "s3cret!", "letmein:2024"]);
    }

    #[test]
    fn mixed_list_with_extra_fields() {
        let t = "a@example.com:pw1:IT\nuser_x:pw2:valid\nb@example.org;pw3;DE\nuser_y;pw4\n";
        assert_eq!(strs(&ComboList, t), ["pw1", "pw2", "pw3", "pw4"]);
    }

    #[test]
    fn ocr_form_labels_are_not_combos() {
        let t = "Telefono:09877911505\nIBAN:DE39013639649965650282\nCliente:Mario-Rossi\nVAT:23105920575";
        assert!(ComboList.find(t, Source::Ocr).is_empty());
        // CSV rows with more than two fields are not a user:password list.
        assert!(strs(&ComboList, "Rossi;IBAN;IT60X0542811101000000123456\nBianchi;phone;3331234567\na;b;c").is_empty());
    }

    #[test]
    fn ignores_lookalikes() {
        let t = "12:30:45\nhttps://example.com:8080/x\nfe80::1\naa:bb:cc:dd:ee:ff\nkey: value\nC:\\Users\\x\n\
                 2001:db8::ff00:42:8329\n10:20\nnote: see below";
        assert!(strs(&ComboList, t).is_empty(), "{:?}", strs(&ComboList, t));
    }
}
