//! Italian codice fiscale (persons) and partita IVA.

use super::lazy_regex;
use crate::detect::util::{checksum_confidence, digits, floor_boundary, luhn};
use crate::detect::{Confidence, Finding, Rule, Source};

// Digits may be replaced by letters (omocodia): LMNPQRSTUV.
lazy_regex!(CF_RE, r"(?i)\b[A-Z]{6}[0-9LMNPQRSTUV]{2}[ABCDEHLMPRST][0-9LMNPQRSTUV]{2}[A-Z][0-9LMNPQRSTUV]{3}[A-Z]\b");
lazy_regex!(CF_OCR, r"(?i)\b[A-Z0-9]{16}\b");
lazy_regex!(PIVA_RE, r"\b(?:IT[ ]?)?\d{11}\b");

/// Check character of a 16-char codice fiscale.
pub fn cf_valid(cf: &str) -> bool {
    const ODD: [u32; 26] =
        [1, 0, 5, 7, 9, 13, 15, 17, 19, 21, 2, 4, 18, 20, 11, 3, 6, 8, 12, 14, 16, 10, 22, 25, 24, 23];
    let b = cf.as_bytes();
    if b.len() != 16 || !b.iter().all(u8::is_ascii_alphanumeric) {
        return false;
    }
    let mut sum = 0;
    for (i, &c) in b[..15].iter().enumerate() {
        // Digits map to the same values as A..J.
        let idx = if c.is_ascii_digit() { u32::from(c - b'0') } else { u32::from(c - b'A') };
        // Positions are 1-based in the spec: index 0 is "odd".
        sum += if i % 2 == 0 { ODD[idx as usize] } else { idx };
    }
    u32::from(b[15] - b'A') == sum % 26
}

pub struct CodiceFiscale;

impl Rule for CodiceFiscale {
    fn id(&self) -> &'static str {
        "codice_fiscale"
    }
    fn label(&self) -> &'static str {
        "Codice fiscale"
    }
    fn find(&self, text: &str, source: Source) -> Vec<Finding> {
        // Omocodia replaces a few of the 7 digits with letters, never (in
        // practice) all of them: 16-letter words ("HASPOSSIBILITIRS") are
        // not codes, though 1 in 26 passes the check character.
        let digits = |s: &str| s.bytes().filter(u8::is_ascii_digit).count() >= 3;
        let mut out: Vec<Finding> = CF_RE
            .find_iter(text)
            .filter(|m| digits(m.as_str()))
            .map(|m| Finding::new(m.range(), checksum_confidence(cf_valid(&m.as_str().to_ascii_uppercase()))))
            .collect();
        if source == Source::Ocr {
            // OCR swaps look-alike letters and digits ("T10A" read as "T1OA").
            // Fix them by position (letters vs digits); the result must then
            // have the codice fiscale shape.
            for m in CF_OCR.find_iter(text).filter(|m| !CF_RE.is_match(m.as_str()) && digits(m.as_str())) {
                let fixed = fix_cf_lookalikes(m.as_str());
                if CF_RE.is_match(&fixed) {
                    out.push(Finding::new(m.range(), checksum_confidence(cf_valid(&fixed))));
                }
            }
        }
        out
    }
}

/// Undoes OCR digit/letter confusions in a 16-char codice fiscale candidate.
fn fix_cf_lookalikes(s: &str) -> String {
    const LETTER_POS: [usize; 9] = [0, 1, 2, 3, 4, 5, 8, 11, 15];
    s.to_ascii_uppercase()
        .chars()
        .enumerate()
        .map(|(i, c)| match (LETTER_POS.contains(&i), c) {
            (true, '0') => 'O',
            (true, '1') => 'I',
            (true, '5') => 'S',
            (true, '8') => 'B',
            (false, 'O') => '0',
            (false, 'I') => '1',
            (false, 'B') => '8',
            (_, c) => c,
        })
        .collect()
}

/// Partita IVA check digit (same algorithm as Luhn on 11 digits).
pub fn piva_valid(d: &str) -> bool {
    let d = digits(d);
    d.len() == 11 && luhn(&d)
}

const PIVA_CONTEXT: &[&str] = &[
    "p.iva",
    "p. iva",
    "piva",
    "p_iva",
    "partita iva",
    "partita_iva",
    "p.i.",
    "vat",
    "c.f.",
    "codice fiscale",
    "cod. fisc",
];

pub struct PartitaIva;

impl Rule for PartitaIva {
    fn id(&self) -> &'static str {
        "partita_iva"
    }
    fn label(&self) -> &'static str {
        "Partita IVA"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        PIVA_RE
            .find_iter(text)
            .filter_map(|m| {
                let window = &text[floor_boundary(text, m.start().saturating_sub(40))..m.start()];
                let window = window.to_lowercase();
                let context = m.as_str().starts_with("IT") || PIVA_CONTEXT.iter().any(|k| window.contains(k));
                let valid = piva_valid(m.as_str());
                // Any 11-digit number has a 1 in 10 chance of passing the check,
                // so without context it is only a low-confidence hint.
                let conf = match (valid, context) {
                    (true, true) => Some(Confidence::High),
                    (true, false) => Some(Confidence::Low),
                    (false, true) => Some(checksum_confidence(false)),
                    (false, false) => None,
                };
                conf.map(|c| Finding::new(m.range(), c))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::{hits, strs};

    #[test]
    fn cf_ocr_lookalikes() {
        // RSSMRA85T10A562S read with "0" as "O" and "S" (letter) as "5".
        let t = "CF: R5SMRA85T1OA562S";
        assert_eq!(hits(&CodiceFiscale, t, Source::Ocr), [("R5SMRA85T1OA562S".to_string(), Confidence::High)]);
        assert!(hits(&CodiceFiscale, t, Source::Text).is_empty());
        // 16 random alphanumerics without the CF shape are ignored.
        assert!(hits(&CodiceFiscale, "A1B2C3D4E5F6G7H8", Source::Ocr).is_empty());
    }

    #[test]
    fn cf_checksum() {
        assert!(cf_valid("RSSMRA85T10A562S"));
        assert!(!cf_valid("RSSMRA85T10A562T"));
    }

    #[test]
    fn finds_cf() {
        assert_eq!(strs(&CodiceFiscale, "CF: rssmra85t10a562s."), ["rssmra85t10a562s"]);
        assert_eq!(hits(&CodiceFiscale, "RSSMRA85T10A562T", Source::Text)[0].1, Confidence::Low);
        assert_eq!(hits(&CodiceFiscale, "RSSMRA85T10A562T", Source::Ocr)[0].1, Confidence::Low);
        // All seven digits as omocodia letters: in practice a word, even
        // with a valid check character.
        let word =
            ('A'..='Z').map(|c| format!("ABCDEFLMAMNALMN{c}")).find(|w| cf_valid(w)).expect("one check letter fits");
        assert!(hits(&CodiceFiscale, &word, Source::Ocr).is_empty());
        assert!(hits(&CodiceFiscale, &word.to_lowercase(), Source::Text).is_empty());
    }

    #[test]
    fn piva() {
        assert!(piva_valid("12345678903"));
        let h = hits(&PartitaIva, "P.IVA 12345678903 e IT12345678903", Source::Text);
        assert_eq!(h.len(), 2);
        assert!(h.iter().all(|x| x.1 == Confidence::High));
        // No context: low confidence.
        assert_eq!(hits(&PartitaIva, "num 12345678903", Source::Text)[0].1, Confidence::Low);
        // Bad check digit with context: low confidence in text and OCR.
        assert_eq!(hits(&PartitaIva, "P.IVA 12345678904", Source::Text)[0].1, Confidence::Low);
        assert!(hits(&PartitaIva, "num 12345678904", Source::Text).is_empty(), "no context + bad check: dropped");
        assert_eq!(hits(&PartitaIva, "P.IVA 12345678904", Source::Ocr)[0].1, Confidence::Low);
    }
}
