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
    fn find(&self, text: &str, source: Source) -> Vec<Finding> {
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
        if source == Source::Ocr {
            out.extend(ocr_misread(text, &out));
        }
        out
    }
}

// An IBAN-shaped run as OCR may misread it: 4 characters, then groups.
lazy_regex!(OCR_SHAPE, r"\b[A-Za-z0-9]{4}(?:[ \-]?[A-Za-z0-9]{4}){2,7}(?:[ \-]?[A-Za-z0-9]{1,4})?\b");
lazy_regex!(OCR_LABEL, r"(?i)\b(?:iban|conto|c/c|account|bank)\b[^\n\w]{0,4}$");

/// Letters OCR reads for a letter / for a digit.
fn as_letters(c: char) -> &'static [char] {
    match c.to_ascii_uppercase() {
        '0' | 'O' | 'D' | 'Q' => &['O', 'D'],
        '1' | 'I' | 'L' => &['I', 'L'],
        '5' | 'S' => &['S'],
        '8' | 'B' => &['B'],
        '2' | 'Z' => &['Z'],
        '6' | 'G' => &['G'],
        _ => &[],
    }
}

fn as_digit(c: char) -> Option<char> {
    match c.to_ascii_uppercase() {
        d @ '0'..='9' => Some(d),
        'O' | 'D' | 'Q' => Some('0'),
        'I' | 'L' => Some('1'),
        'S' => Some('5'),
        'B' => Some('8'),
        'Z' => Some('2'),
        _ => None,
    }
}

/// OCR text only: IBANs whose country or check digits were misread
/// ("ITIO M521 ...", "OE03 6109 ..."), not found above. Shown, unticked,
/// when an IBAN/account label is right before them, or when look-alike
/// fixes give a known country, two check digits and about its length.
fn ocr_misread(text: &str, found: &[Finding]) -> Vec<Finding> {
    let mut out = Vec::new();
    for m in OCR_SHAPE.find_iter(text) {
        if found.iter().any(|f| f.range.start < m.end() && m.start() < f.range.end) {
            continue;
        }
        let compact: Vec<char> = m.as_str().chars().filter(char::is_ascii_alphanumeric).collect();
        let digits = compact[4..].iter().filter(|c| c.is_ascii_digit()).count();
        // Mostly digits after the first four, as in most IBANs.
        if digits * 10 < (compact.len() - 4) * 6 {
            continue;
        }
        let labelled = OCR_LABEL.is_match(crate::detect::util::text_before(text, m.start(), 0));
        let country = as_letters(compact[0]).iter().any(|&a| {
            as_letters(compact[1])
                .iter()
                .chain(std::iter::once(&compact[1].to_ascii_uppercase()))
                .any(|&b| iban_len(&format!("{a}{b}")).is_some_and(|len| compact.len().abs_diff(len) <= 2))
        }) || iban_len(&compact[..2].iter().collect::<String>().to_uppercase())
            .is_some_and(|len| compact.len().abs_diff(len) <= 2);
        let check_digits = as_digit(compact[2]).is_some() && as_digit(compact[3]).is_some();
        // Unlabelled, only IBAN lengths of 18 or more: shorter runs after
        // "No" on receipts read as Norwegian (15) or Belgian (16) IBANs.
        if labelled || (country && check_digits && compact.len() >= 18) {
            out.push(Finding::new(m.range(), Confidence::Low).kind("Misread by OCR"));
        }
    }
    out
}

// BIC / SWIFT code: bank (4 letters), country, location, optional branch.
lazy_regex!(BIC_RE, r"\b[A-Z]{4}([A-Z]{2})[A-Z0-9]{2}(?:[A-Z0-9]{3})?\b");
lazy_regex!(BIC_LABEL, r"(?i)\b(?:bic|swift)\b");
// A label ending the line above (forms: label, then value below).
lazy_regex!(BIC_LABEL_ABOVE, r"(?i)\b(?:bic|swift)(?:\s*code)?\W*\n[^\n]*$");

pub struct Bic;

impl Rule for Bic {
    fn id(&self) -> &'static str {
        "bic"
    }
    fn label(&self) -> &'static str {
        "BIC / SWIFT codes"
    }
    /// After a BIC/SWIFT label: ticked. Unlabelled within two lines of an
    /// IBAN: shown, unticked. Elsewhere 8 capitals are just a word.
    fn find(&self, text: &str, source: Source) -> Vec<Finding> {
        // Countries with an IBAN, and the largest without one.
        const OTHER: [&str; 12] = ["US", "CA", "MX", "CN", "JP", "KR", "IN", "AU", "NZ", "HK", "SG", "ZA"];
        let ibans = Iban.find(text, source);
        let mut out = Vec::new();
        for c in BIC_RE.captures_iter(text) {
            let m = c.get(0).expect("match");
            if iban_len(&c[1]).is_none() && !OTHER.contains(&&c[1]) {
                continue;
            }
            let line_of = |p: usize| text[..p].matches('\n').count();
            let near_iban = ibans.iter().any(|f| line_of(f.range.start).abs_diff(line_of(m.start())) <= 2);
            let above = crate::detect::util::text_before(text, m.start(), 1).replace('_', " ");
            if crate::detect::util::label_before(&BIC_LABEL, text, m.start(), 0) || BIC_LABEL_ABOVE.is_match(&above) {
                out.push(Finding::new(m.range(), Confidence::High));
            } else if near_iban {
                out.push(Finding::new(m.range(), Confidence::Low));
            }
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
    fn ocr_misreads_are_shown_unticked() {
        // Made-up IBANs as Windows OCR misread them in the synthetic set.
        for t in [
            "Conto: ITIO M521 5681 8209 6790 4227 113",
            "IBAN: ITIe-s5e4-1027-6747-8366-7428-604",
            "OE03 6109 0202 4418 9190 19",
        ] {
            let h = hits(&Iban, t, Source::Ocr);
            assert_eq!(h.len(), 1, "{t}: {h:?}");
            assert_eq!(h[0].1, Confidence::Low, "{t}");
            // Text files are read exactly: no guessing there.
            assert!(strs(&Iban, t).is_empty(), "{t}");
        }
        // Digit runs without an IBAN shape or label are not IBANs.
        for t in [
            "Totale 4111 2222 3333 4444 5555",
            "1234 5678 9012 3456",
            "GST ID NO: 001234567890 REF 1234 5678",
            "Inv No000123456789",
        ] {
            assert!(hits(&Iban, t, Source::Ocr).is_empty(), "{t}");
        }
    }

    #[test]
    fn bic_codes() {
        let c = |t: &str| hits(&Bic, t, Source::Text);
        assert_eq!(c("BIC/SWIFT: FAKEITMMXXX"), [("FAKEITMMXXX".into(), Confidence::High)]);
        assert_eq!(c("swift code FAKEDEFF"), [("FAKEDEFF".into(), Confidence::High)]);
        assert_eq!(c("BIC/SWIFT\nFAKEDEFF"), [("FAKEDEFF".into(), Confidence::High)]);
        // A label with its own value above doesn't make the next line a BIC.
        assert_eq!(c("BIC: FAKEITMM\nDATABASE URL: x"), [("FAKEITMM".into(), Confidence::High)]);
        // Next to an IBAN (the fake one used elsewhere in these tests).
        let t = "IT60 X054 2811 1010 0000 0123 456\nFAKEITMM";
        assert_eq!(c(t), [("FAKEITMM".into(), Confidence::Low)]);
        // Capitalised words, and codes with no real country, are not BICs.
        for t in ["BANK TRANSFER CONFIRMED", "IT60 X054 2811 1010 0000 0123 456 TRANSFER", "SWIFT ABCDQQ12"] {
            assert!(c(t).is_empty(), "{t}");
        }
    }

    #[test]
    fn bad_checksum_is_low_confidence() {
        let t = "IT61 X054 2811 1010 0000 0123 456";
        assert_eq!(hits(&Iban, t, Source::Text)[0].1, Confidence::Low);
        assert_eq!(hits(&Iban, t, Source::Ocr)[0].1, Confidence::Low);
    }
}
