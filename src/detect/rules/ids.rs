//! Identity documents: passport / ID card machine-readable zones (MRZ), and
//! ID numbers of Italy (CIE, driving licence, Tessera Sanitaria), Spain
//! (DNI, NIE), France (INSEE / NIR), Germany (Steuer-ID) and the UK
//! (National Insurance number).

use super::lazy_regex;
use crate::detect::util::{char_after, char_before, digits, label_before, luhn};
use crate::detect::{Confidence, Finding, Rule, Source};
use std::ops::Range;

// ---- MRZ ----

// A run of MRZ characters, usually a line of its own but possibly after a
// label ("MRZ: ..."). OCR reads '<' as '«' and puts spaces into it.
lazy_regex!(MRZ_LINE, r"[A-Z0-9<«][A-Z0-9<« ]{26,50}[A-Z0-9<«]");

/// ICAO 9303 check digit: weights 7, 3, 1; '<' is 0, A-Z are 10-35.
fn mrz_check(field: &[u8], check: u8) -> bool {
    let value = |c: u8| match c {
        b'0'..=b'9' => Some(u32::from(c - b'0')),
        b'A'..=b'Z' => Some(u32::from(c - b'A') + 10),
        b'<' => Some(0),
        _ => None,
    };
    let sum: Option<u32> = field.iter().zip([7, 3, 1].iter().cycle()).map(|(&c, &w)| value(c).map(|v| v * w)).sum();
    sum.is_some_and(|s| check.is_ascii_digit() && s % 10 == u32::from(check - b'0'))
}

/// Check digits that hold on one normalised MRZ line, of those its format
/// has: TD3 (passport) line 2, TD2 line 2, TD1 (ID card) lines 1 and 2.
fn mrz_checks(l: &[u8]) -> usize {
    let ok = |a: usize, b: usize, c: usize| usize::from(l.len() > c && mrz_check(&l[a..b], l[c]));
    match l.len() {
        // Number, birth date, expiry (TD3 at 44, TD2 at 36).
        44 | 36 => ok(0, 9, 9) + ok(13, 19, 19) + ok(21, 27, 27),
        // TD1 line 1: document number at 5..14; line 2: birth date, expiry.
        30 => ok(5, 14, 14) + ok(0, 6, 6) + ok(8, 14, 14),
        _ => 0,
    }
}

/// Byte offset of `part` (a subslice) in `whole`.
fn offset(whole: &str, part: &str) -> usize {
    part.as_ptr() as usize - whole.as_ptr() as usize
}

pub struct Mrz;

impl Rule for Mrz {
    fn id(&self) -> &'static str {
        "mrz"
    }
    fn label(&self) -> &'static str {
        "Passport / ID card MRZ"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        // MRZ-looking lines: (range, filler count, check digits that hold).
        let lines: Vec<(Range<usize>, usize, usize)> = MRZ_LINE
            .find_iter(text)
            .filter_map(|m| {
                // The whole run, or one of its space-separated pieces when
                // capitals around it joined in ("... 0505170F28<<<<0 Punta").
                let pieces = std::iter::once((m.start(), m.as_str())).chain(
                    m.as_str().split(' ').filter(|p| p.len() >= 28).map(|p| (m.start() + offset(m.as_str(), p), p)),
                );
                let (start, s, norm) = pieces
                    .map(|(start, s)| {
                        let norm: Vec<u8> = s.trim().replace('«', "<").bytes().filter(|&b| b != b' ').collect();
                        (start + s.len() - s.trim_start().len(), s.trim(), norm)
                    })
                    .max_by_key(|(_, s, norm)| (mrz_checks(norm), s.len()))?;
                let fill = norm.iter().filter(|&&b| b == b'<').count();
                // Real MRZ lines have filler; plain capitals or digits don't.
                (fill >= 2).then(|| (start..start + s.len(), fill, mrz_checks(&norm)))
            })
            .collect();
        // A block is MRZ lines one after another; two holding check digits
        // tick it, otherwise it is shown when its lines look like an MRZ.
        let mut out = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            let mut j = i;
            while j + 1 < lines.len() && text[lines[j].0.end..lines[j + 1].0.start].trim().is_empty() {
                j += 1;
            }
            let block = &lines[i..=j];
            let checks: usize = block.iter().map(|l| l.2).sum();
            let fill: usize = block.iter().map(|l| l.1).sum();
            let range = block[0].0.start..block[block.len() - 1].0.end;
            if checks >= 2 {
                out.push(Finding::new(range, Confidence::High));
            } else if block.len() >= 2 && fill >= 6 {
                out.push(Finding::new(range, Confidence::Low));
            }
            i = j + 1;
        }
        out
    }
}

// ---- ID numbers ----

lazy_regex!(DNI, r"(?i)\b([XYZ]|\d)[ \-]?(\d{7})[ \-]?([A-Z])\b");
lazy_regex!(DNI_LABEL, r"(?i)\b(?:dni|nie|nif|documento|d\.n\.i)\b");
lazy_regex!(INSEE, r"\b([12])[ .]?(\d{2})[ .]?(\d{2})[ .]?(\d{2}|2[AB])[ .]?(\d{3})[ .]?(\d{3})[ .]?(\d{2})\b");
lazy_regex!(STEUER, r"\b[1-9]\d(?:[ ]?\d{3}){3}\b");
lazy_regex!(STEUER_LABEL, r"(?i)\b(?:steuer[- ]?id|steueridentifikationsnummer|identifikationsnummer|idnr|tin)\b");
lazy_regex!(NINO, r"\b([A-CEGHJ-PR-TW-Z][A-CEGHJ-NPR-TW-Z]) ?\d{2} ?\d{2} ?\d{2} ?[A-D]\b");
lazy_regex!(CIE, r"\b[A-Z]{2}\d{5}[A-Z]{2}\b");
lazy_regex!(CIE_LABEL, r"(?i)\b(?:carta\s+d.identit[aà]|c\.i\.|cie|identity\s+card|id(?:\s+card)?|documento)\b");
lazy_regex!(PATENTE, r"\b(?:[A-Z]{2}\d{7}[A-Z]|U1[A-Z0-9]{7}[A-Z])\b");
lazy_regex!(
    PATENTE_LABEL,
    r"(?i)\b(?:patente|driving\s+licen[cs]e|driver.?s\s+licen[cs]e|licen[cs]e\s+(?:no|number))\b"
);
lazy_regex!(TESSERA, r"\b80380(?:[ ]?\d){15}\b");
lazy_regex!(TESSERA_LABEL, r"(?i)\b(?:tessera\s+sanitaria|team|health\s+card)\b");

/// A label on the value's line or the two lines above it.
fn labelled(re: &regex::Regex, text: &str, pos: usize) -> bool {
    label_before(re, text, pos, 2)
}

fn dni_valid(prefix: &str, body: &str, letter: char) -> bool {
    const LETTERS: &[u8] = b"TRWAGMYFPDXBNJZSQVHLCKE";
    let lead = match prefix.to_ascii_uppercase().as_str() {
        "X" => "0".to_string(),
        "Y" => "1".to_string(),
        "Z" => "2".to_string(),
        d => d.to_string(),
    };
    let n: u32 = format!("{lead}{body}").parse().unwrap_or(u32::MAX);
    n != u32::MAX && char::from(LETTERS[(n % 23) as usize]) == letter.to_ascii_uppercase()
}

fn insee_valid(c: &regex::Captures) -> bool {
    let month: u32 = c[3].parse().unwrap_or(0);
    // 01-12, or 20-42 / 50-99 for people born abroad or not registered at birth.
    if !(1..=12).contains(&month) && !(20..=42).contains(&month) && month < 50 {
        return false;
    }
    // Corsica: 2A and 2B count as 19 and 18.
    let dept = match &c[4] {
        "2A" => "19",
        "2B" => "18",
        d => d,
    };
    let number = format!("{}{}{}{}{}{}", &c[1], &c[2], &c[3], dept, &c[5], &c[6]);
    let n: u64 = number.parse().unwrap_or(0);
    let key: u64 = c[7].parse().unwrap_or(0);
    n > 0 && key == 97 - n % 97
}

/// German tax ID: ISO 7064 MOD 11,10, and in the first ten digits one digit
/// appears two or three times, every other at most once.
fn steuer_valid(d: &[u8]) -> bool {
    if d.len() != 11 || d[0] == 0 {
        return false;
    }
    let mut counts = [0u8; 10];
    d[..10].iter().for_each(|&x| counts[x as usize] += 1);
    let repeated = counts.iter().filter(|&&c| c >= 2).count();
    if repeated != 1 || counts.iter().any(|&c| c > 3) {
        return false;
    }
    let mut product = 10;
    for &x in &d[..10] {
        let mut sum = (u32::from(x) + product) % 10;
        if sum == 0 {
            sum = 10;
        }
        product = (sum * 2) % 11;
    }
    let check = (11 - product) % 10;
    check == u32::from(d[10])
}

pub struct IdNumbers;

impl Rule for IdNumbers {
    fn id(&self) -> &'static str {
        "id_numbers"
    }
    fn label(&self) -> &'static str {
        "ID numbers (EU)"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        let mut out = Vec::new();
        let mut push = |r: Range<usize>, c: Confidence, kind: &'static str| out.push(Finding::new(r, c).kind(kind));

        for c in DNI.captures_iter(text) {
            let m = c.get(0).expect("match");
            let nie = c[1].chars().next().is_some_and(|ch| ch.is_ascii_alphabetic());
            let kind = if nie { "NIE" } else { "DNI" };
            match (dni_valid(&c[1], &c[2], c[3].chars().next().unwrap_or(' ')), labelled(&DNI_LABEL, text, m.start())) {
                (true, _) => push(m.range(), Confidence::High, kind),
                (false, true) => push(m.range(), Confidence::Low, kind),
                _ => {}
            }
        }
        for c in INSEE.captures_iter(text) {
            if insee_valid(&c) {
                push(c.get(0).expect("match").range(), Confidence::High, "INSEE");
            }
        }
        for m in STEUER.find_iter(text) {
            if labelled(&STEUER_LABEL, text, m.start()) {
                let conf = if steuer_valid(&digits(m.as_str())) { Confidence::High } else { Confidence::Low };
                push(m.range(), conf, "Steuer-ID");
            }
        }
        for c in NINO.captures_iter(text) {
            let r = c.get(0).expect("match").range();
            // A hyphen joins it to a longer code (company numbers like 1234567-V).
            let joined = char_after(text, r.end) == Some('-') || char_before(text, r.start) == Some('-');
            if !joined && !["BG", "GB", "NK", "KN", "TN", "NT", "ZZ"].contains(&&c[1]) {
                push(r, Confidence::High, "NI number");
            }
        }
        for (re, label, kind) in [(&CIE, &CIE_LABEL, "CIE"), (&PATENTE, &PATENTE_LABEL, "Driving licence")] {
            for m in re.find_iter(text) {
                if labelled(label, text, m.start()) {
                    push(m.range(), Confidence::High, kind);
                }
            }
        }
        // The card's ISO 7812 number (80380 = Italy) has a Luhn check digit.
        for m in TESSERA.find_iter(text) {
            match (luhn(&digits(m.as_str())), labelled(&TESSERA_LABEL, text, m.start())) {
                (true, _) => push(m.range(), Confidence::High, "Tessera Sanitaria"),
                (false, true) => push(m.range(), Confidence::Low, "Tessera Sanitaria"),
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::hits;

    fn conf(rule: &dyn Rule, t: &str) -> Vec<(String, Confidence)> {
        hits(rule, t, Source::Text)
    }

    // ICAO 9303 specimen (the fictional "Utopia" passport and ID card).
    const TD3: &str = "P<UTOERIKSSON<<ANNA<MARIA<<<<<<<<<<<<<<<<<<<\nL898902C36UTO7408122F1204159ZE184226B<<<<<10";
    const TD1: &str = "I<UTOD231458907<<<<<<<<<<<<<<<\n7408122F1204159UTO<<<<<<<<<<<6\nERIKSSON<<ANNA<MARIA<<<<<<<<<<";

    #[test]
    fn mrz_blocks() {
        for t in [TD3, TD1] {
            assert_eq!(conf(&Mrz, &format!("Passport\n{t}\nend")), [(t.to_string(), Confidence::High)], "{t}");
        }
        // After a label on the same line, or in a CSV cell.
        let line2 = TD3.lines().nth(1).expect("two lines");
        for t in [format!("MRZ: {line2}"), format!("Rossi;Passaporto;{line2}"), format!("linea {line2} Punta")] {
            assert_eq!(conf(&Mrz, &t), [(line2.to_string(), Confidence::High)], "{t}");
        }
        // OCR: '«' for '<', a space inside.
        let ocr = TD3.replace("<<<<", "««««").replacen("L898902C3", "L898 902C3", 1);
        assert_eq!(conf(&Mrz, &ocr)[0].1, Confidence::High);
        // Check digits broken: shown, unticked.
        let bad = TD3.replace("L898902C36", "L898902C35").replace("7408122", "7408125");
        assert_eq!(conf(&Mrz, &bad), [(bad.clone(), Confidence::Low)]);
        // Headings and code lines are not MRZ.
        for t in ["TOTAL AMOUNT INCLUDING GST 6 PERCENT", "<<<<<<<<<<<<<<<<<<<<<<<<<<<<<<", "ABC<DEF"] {
            assert!(conf(&Mrz, t).is_empty(), "{t}");
        }
    }

    #[test]
    fn spanish_ids() {
        // Made-up numbers with valid letters (12345678 % 23 = 14 -> Z).
        assert_eq!(conf(&IdNumbers, "DNI 12345678Z")[0].1, Confidence::High);
        assert_eq!(conf(&IdNumbers, "NIE X-1234567-L")[0].1, Confidence::High);
        assert_eq!(conf(&IdNumbers, "DNI: 12345678A")[0].1, Confidence::Low);
        assert!(conf(&IdNumbers, "ref 12345678A").is_empty());
    }

    #[test]
    fn insee() {
        // 1 85 05 78 006 084 + key 97 - (1850578006084 % 97).
        let n: u64 = 1_850_578_006_084;
        let t = format!("NIR 1 85 05 78 006 084 {:02}", 97 - n % 97);
        assert_eq!(conf(&IdNumbers, &t)[0].0, t[4..]);
        assert!(conf(&IdNumbers, "1 85 05 78 006 084 00").is_empty());
        // Corsica.
        let n: u64 = 2_900_119_123_456;
        assert_eq!(conf(&IdNumbers, &format!("2 90 01 2A 123 456 {:02}", 97 - n % 97)).len(), 1);
    }

    #[test]
    fn steuer_id() {
        // Made up; passes the check (digit 1 twice in the first ten).
        let id = (0..10u8)
            .map(|c| format!("1121456789{c}"))
            .find(|s| steuer_valid(&digits(s)))
            .expect("one check digit fits");
        assert_eq!(conf(&IdNumbers, &format!("Steuer-ID: {id}"))[0].1, Confidence::High);
        // Without its label an 11-digit number is not a tax ID.
        assert!(conf(&IdNumbers, &id).is_empty());
        assert!(!steuer_valid(&digits("11111111111")));
    }

    #[test]
    fn uk_ni_number() {
        assert_eq!(conf(&IdNumbers, "NI number: JT 12 34 56 C")[0].0, "JT 12 34 56 C");
        assert_eq!(conf(&IdNumbers, "AB123456D").len(), 1);
        for t in ["GB123456A", "QQ123456E", "DA123456A", "AB123456B-v"] {
            assert!(conf(&IdNumbers, t).is_empty(), "{t}");
        }
    }

    #[test]
    fn italian_documents() {
        assert_eq!(conf(&IdNumbers, "Carta d'identità n. CA12345BB")[0].0, "CA12345BB");
        assert_eq!(conf(&IdNumbers, "Patente: AB1234567C")[0].0, "AB1234567C");
        assert!(conf(&IdNumbers, "Codice prodotto CA12345BB").is_empty());
        // A made-up 20-digit card number with a valid Luhn digit.
        let body = "8038000012345678901";
        let tessera = (0..10).map(|c| format!("{body}{c}")).find(|s| luhn(&digits(s))).expect("one check digit fits");
        assert_eq!(conf(&IdNumbers, &tessera)[0].1, Confidence::High);
    }
}
