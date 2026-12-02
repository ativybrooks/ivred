//! IBAN with per-country length and ISO 7064 mod-97 validation.
//! Groups may be separated by single spaces or dashes.

use super::lazy_regex;
use crate::detect::util::{char_after, checksum_confidence, is_word};
use crate::detect::{Confidence, Finding, Rule, Source};

lazy_regex!(START, r"\b[A-Z]{2}\d{2}");

/// Shortest wrong-length IBAN still reported (as low confidence).
const MIN_PARTIAL: usize = 15;

/// IBAN length per country (SWIFT IBAN registry).
fn iban_len(cc: &str) -> Option<usize> {
    Some(match cc {
        "NO" => 15,
        "BE" => 16,
        "DK" | "FI" | "FO" | "GL" | "NL" => 18,
        "MK" | "SI" => 19,
        "AT" | "BA" | "EE" | "KZ" | "LT" | "LU" | "XK" => 20,
        "CH" | "CR" | "HR" | "LI" | "LV" => 21,
        "BG" | "BH" | "DE" | "GB" | "GE" | "IE" | "ME" | "RS" | "VA" => 22,
        "AE" | "GI" | "IL" | "IQ" | "TL" => 23,
        "AD" | "CZ" | "ES" | "MD" | "PK" | "RO" | "SA" | "SE" | "SK" | "TN" | "VG" => 24,
        "PT" | "ST" => 25,
        "IS" | "TR" => 26,
        "FR" | "GR" | "IT" | "MC" | "MR" | "SM" => 27,
        "AL" | "AZ" | "BY" | "CY" | "DO" | "GT" | "HU" | "LB" | "PL" | "SV" => 28,
        "BR" | "EG" | "PS" | "QA" | "UA" => 29,
        "JO" | "KW" | "MU" => 30,
        "MT" | "SC" => 31,
        "LC" => 32,
        _ => return None,
    })
}

/// ISO 7064 mod-97-10 over an uppercase alphanumeric IBAN.
pub fn iban_valid(iban: &str) -> bool {
    if iban.len() < 5 || !iban.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return false;
    }
    let (head, tail) = iban.split_at(4);
    let mut rem: u32 = 0;
    for b in tail.bytes().chain(head.bytes()) {
        let v = if b.is_ascii_digit() { u32::from(b - b'0') } else { u32::from(b - b'A') + 10 };
        rem = if v >= 10 { (rem * 100 + v) % 97 } else { (rem * 10 + v) % 97 };
    }
    rem == 1
}

pub struct Iban;

impl Rule for Iban {
    fn id(&self) -> &'static str {
        "iban"
    }
    fn label(&self) -> &'static str {
        "IBAN"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        let mut out = Vec::new();
        let mut skip_until = 0;
        for m in START.find_iter(text) {
            if m.start() < skip_until {
                continue;
            }
            let Some(len) = iban_len(&m.as_str()[..2]) else { continue };

            // Walk forward collecting `len` alphanumerics, allowing one
            // separator between characters.
            let mut compact = String::with_capacity(len);
            let mut end = m.start();
            let mut prev_sep = false;
            for (i, c) in text[m.start()..].char_indices() {
                if compact.len() == len {
                    break;
                }
                if c.is_ascii_alphanumeric() {
                    compact.push(c.to_ascii_uppercase());
                    end = m.start() + i + 1;
                    prev_sep = false;
                } else if (c == ' ' || c == '-') && !prev_sep && !compact.is_empty() {
                    prev_sep = true;
                } else {
                    break;
                }
            }
            if char_after(text, end).is_some_and(is_word) {
                continue;
            }
            let conf = if compact.len() == len {
                checksum_confidence(iban_valid(&compact))
            } else if compact.len() >= MIN_PARTIAL {
                // Too short: OCR dropped a group, or a typo. Still mostly the
                // real account number, so keep it as low confidence.
                Confidence::Low
            } else {
                continue;
            };
            out.push(Finding::new(m.start()..end, conf));
            skip_until = end;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::{hits, strs};

    #[test]
    fn group_missing_is_low_confidence() {
        // OCR dropped "X054": 23 of 27 chars.
        let h = hits(&Iban, "IBAN: IT60 2811 1010 0000 0123 456", Source::Ocr);
        assert_eq!(h, [("IT60 2811 1010 0000 0123 456".to_string(), Confidence::Low)]);
        // Too short to be meaningful: ignored.
        assert!(strs(&Iban, "IT60 2811 1010").is_empty());
    }

    #[test]
    fn checksum() {
        assert!(iban_valid("GB82WEST12345698765432"));
        assert!(iban_valid("IT60X0542811101000000123456"));
        assert!(!iban_valid("IT61X0542811101000000123456"));
    }

    #[test]
    fn finds_spaced_and_dashed() {
        let t = "IBAN: IT60 X054 2811 1010 0000 0123 456, also DE89-3704-0044-0532-0130-00 ok";
        assert_eq!(strs(&Iban, t), ["IT60 X054 2811 1010 0000 0123 456", "DE89-3704-0044-0532-0130-00"]);
    }

    #[test]
    fn bad_checksum_is_low_confidence() {
        let t = "IT61 X054 2811 1010 0000 0123 456";
        assert_eq!(hits(&Iban, t, Source::Text)[0].1, Confidence::Low);
        assert_eq!(hits(&Iban, t, Source::Ocr)[0].1, Confidence::Low);
    }
}
