//! Phone numbers: international (+CC / 00CC) and Italian national formats.
//! Digit groups may be separated by spaces, dashes, dots or slashes.
//!
//! On receipts and forms, tax IDs, invoice and company numbers look like
//! phone numbers. The nearest label before a number decides: a phone label
//! ("TEL", "FAX", "H/P") keeps it, any other number label ("GST ID",
//! "INVOICE NO", "MEMBER") rules it out. Unlabelled numbers starting with
//! "00" need separators; numbers glued to another number, a "#" or a
//! company-registration letter ("123456-W") are not phone numbers.

use super::lazy_regex;
use crate::detect::util::{line_after, standalone, text_before};
use crate::detect::{Confidence, Finding, Rule, Source};
use std::ops::Range;

lazy_regex!(INTL, r"(?:\+|\b00)[1-9]\d{0,3}(?:[ .\-/]?\(?\d{1,5}\)?){1,8}");
lazy_regex!(IT_MOBILE, r"\b3\d{2}[ .\-]?\d{3}[ .\-]?\d{3,4}\b");
lazy_regex!(IT_LANDLINE, r"\b0\d{1,3}[ ./\-]?\d{2,4}[ ]?\d{3,5}\b");
lazy_regex!(DIGIT_RUN, r"\d+");
lazy_regex!(
    PHONE_LABEL,
    r"(?i)\b(?:tel(?:e?fono|ephone)?|phone|fax|cell(?:ulare)?|cel|mobile?|mob|h/?p|whats\s?apps?|hotline|care\s?line|call|contact|inqu?iries|recapito|numero\s+di\s+telefono)\b(?:\s*(?:no|nr|n|num(?:ber|ero)?)\b\.?)?"
);
lazy_regex!(
    OTHER_LABEL,
    r"(?i)\b(?:gst|vat|sst|tax(?:inv)?|p\.?\s?iva|c\.?f|invoice|inv|receipt|rcpt|bill|order|ordine|fattura|scontrino|member|reg(?:istration)?|co|company|doc(?:ument)?|ref|id|no|nr|n|code|serial|ticket|trans(?:action)?|table|cashier|acc(?:ount)?|card|batch|terminal|pos|survey|cod(?:ice)?|matricola|pratica|protocollo)\b|#"
);
// Glued to another number before it ("1008 001 0010325") or a registration
// letter after it ("002043319-W").
lazy_regex!(NUMBER_BEFORE, r"\d[ \-/.:]?$");
// An amount inside a "number": OCR joined an item code and its prices.
lazy_regex!(PRICE, r"\d[.,]\d{2}\b");
// A date inside the number: a time stamp ("001-2018/02/22 13:34").
lazy_regex!(DATE, r"\d{4}[/.\-]\d{1,2}[/.\-]\d{1,2}|\d{1,2}[/.\-]\d{1,2}[/.\-]\d{4}");
lazy_regex!(LETTER_AFTER, r"^\s?-\s?[A-Z]\b|^[#A-Za-z]");
// After a phone label, any number in phone shape: groups joined by a space
// or a dash/dot with optional spaces ("03 - 7781 8333", "(603) 6243 5520").
lazy_regex!(LABELLED_NUMBER, r"\(?\+?\d[\d()]*(?:(?: ?[.\-] ?| )\(?\d[\d()]*)*");

pub struct PhoneNumbers;

#[derive(PartialEq)]
enum Label {
    Phone,
    Other,
    None,
}

/// The nearest label before `pos` on its line (or, if none, a phone label
/// on the line above).
fn label(text: &str, pos: usize) -> Label {
    let line = text_before(text, pos, 0);
    let phone_end = PHONE_LABEL.find_iter(line).last().map(|m| m.end());
    let other_after = OTHER_LABEL.find_iter(line).any(|m| phone_end.is_none_or(|e| m.start() >= e));
    match phone_end {
        _ if other_after => Label::Other,
        Some(_) => Label::Phone,
        None if PHONE_LABEL.is_match(text_before(text, pos, 1)) && !line.contains(char::is_alphanumeric) => {
            Label::Phone
        }
        None => Label::None,
    }
}

/// Whether a phone-shaped number at `r` is kept, given its context.
fn keep(text: &str, r: &std::ops::Range<usize>) -> bool {
    let value = &text[r.clone()];
    match label(text, r.start) {
        Label::Phone => true,
        Label::Other => false,
        Label::None => {
            let separated = value.contains(|c: char| !c.is_ascii_digit() && c != '+');
            !(value.starts_with("00") && !separated)
                && !DATE.is_match(value)
                && !NUMBER_BEFORE.is_match(text_before(text, r.start, 0))
                && !LETTER_AFTER.is_match(line_after(text, r.end))
                // More digit groups after it: part of a longer number.
                && !line_after(text, r.end).trim_start_matches([' ', '-']).starts_with(|c: char| c.is_ascii_digit())
        }
    }
}

/// Cuts trailing digit groups until the number has at most `max` digits.
/// Returns `None` if fewer than `min` digits remain.
fn fit_digits(text: &str, r: Range<usize>, min: usize, max: usize) -> Option<Range<usize>> {
    let slice = &text[r.clone()];
    let mut count = 0;
    let mut end = None;
    for g in DIGIT_RUN.find_iter(slice) {
        if count + g.len() > max {
            break;
        }
        count += g.len();
        end = Some(r.start + g.end());
    }
    let end = end?;
    // A ")" right after the last kept digit belongs to the number.
    let end = if text[end..].starts_with(')') && slice.contains('(') { end + 1 } else { end };
    (count >= min).then_some(r.start..end)
}

impl Rule for PhoneNumbers {
    fn id(&self) -> &'static str {
        "phone"
    }
    fn label(&self) -> &'static str {
        "Phone numbers"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        let mut out = Vec::new();
        let not_part = |c: char| c.is_alphanumeric() || c == '_';

        for m in INTL.find_iter(text) {
            // 8..=15 digits per E.164, counting the country code.
            if let Some(r) = fit_digits(text, m.range(), 8, 15) {
                let digits_after = text[r.end..].starts_with(|c: char| c.is_ascii_digit());
                if !digits_after && standalone(text, &r, not_part) && keep(text, &r) {
                    // "00" instead of "+" without a phone label: on receipts these
                    // are item and tax numbers (whose labels OCR garbles), so shown
                    // only, and not at all when prices were read into them.
                    let conf = match (text[r.clone()].starts_with("00"), label(text, r.start)) {
                        (true, Label::None) if PRICE.is_match(&text[r.clone()]) => continue,
                        (true, Label::None) => Confidence::Low,
                        _ => Confidence::High,
                    };
                    out.push(Finding::new(r, conf).kind("International"));
                }
            }
        }
        for (re, min, max, kind) in [(&*IT_MOBILE, 9, 10, "Italian mobile"), (&*IT_LANDLINE, 8, 11, "Italian landline")]
        {
            for m in re.find_iter(text) {
                let r = m.range();
                let n = text[r.clone()].bytes().filter(u8::is_ascii_digit).count();
                // Overlaps with an international match are resolved by the registry
                // (the earlier, longer match wins).
                // "00" is the international prefix, never a national number.
                if (min..=max).contains(&n) && !text[r.clone()].starts_with("00") && keep(text, &r) {
                    // Without a label, a run of digits (or a short number) is as
                    // likely a document or item number: shown, not ticked.
                    // A bare 10-digit Italian mobile (31x-39x) stays ticked.
                    let mobile = n == 10 && kind == "Italian mobile" && !text[r.start..].starts_with("30");
                    // 9-digit mobiles are old and rare; unlabelled, they are prices
                    // or codes OCR ran together ("3.20 3.00 3.20").
                    let short_mobile = kind == "Italian mobile" && n < 10;
                    let bare =
                        (n == r.len() || n <= 8 || short_mobile) && !mobile && label(text, r.start) == Label::None;
                    let conf = if bare { Confidence::Low } else { Confidence::High };
                    out.push(Finding::new(r, conf).kind(kind));
                }
            }
        }
        // Labelled numbers in any national format: from a phone label to the
        // next label on its line ("TEL: 03-1234 5678 / 012-345 6789 FAX: ...").
        for l in PHONE_LABEL.find_iter(text) {
            let rest = line_after(text, l.end());
            let stop = [PHONE_LABEL.find(rest), OTHER_LABEL.find(rest)].into_iter().flatten().map(|m| m.start()).min();
            let segment = &rest[..stop.unwrap_or(rest.len())];
            for m in LABELLED_NUMBER.find_iter(segment) {
                let r = l.end() + m.start()..l.end() + m.end();
                let r = fit_digits(text, r, 7, 15).filter(|r| standalone(text, r, not_part));
                if let Some(r) = r {
                    out.push(Finding::new(r, Confidence::High).kind("Labelled"));
                }
            }
        }
        // The same number found by two patterns: keep the most confident.
        out.sort_by(|a, b| (a.range.start, a.range.end, b.confidence).cmp(&(b.range.start, b.range.end, a.confidence)));
        out.dedup_by(|a, b| a.range == b.range);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::strs;

    #[test]
    fn international_with_separators() {
        let t = "Call +39 333 123 4567, or +44 20-7946-0958 or 0049 30 123456.";
        let found = strs(&PhoneNumbers, t);
        assert!(found.contains(&"+39 333 123 4567".to_string()), "{found:?}");
        assert!(found.contains(&"+44 20-7946-0958".to_string()), "{found:?}");
        assert!(found.contains(&"0049 30 123456".to_string()), "{found:?}");
    }

    #[test]
    fn italian_formats() {
        let t = "cell 333-123-4567, ufficio 02 1234 5678, Roma 06/12345678";
        let found = strs(&PhoneNumbers, t);
        assert!(found.contains(&"333-123-4567".to_string()), "{found:?}");
        assert!(found.contains(&"02 1234 5678".to_string()), "{found:?}");
        assert!(found.contains(&"06/12345678".to_string()), "{found:?}");
    }

    #[test]
    fn receipt_numbers_are_not_phones() {
        // Made-up numbers in the layouts of real receipts.
        for t in [
            "GST ID NO: 001234567890",
            "GST REG NO. :001234567890",
            "INVOICE NUMBER: 01000123450",
            "RECEIPT NO.:003-1234567",
            "COMPANY REG NO. : (001234567-T)",
            "001234567-W",
            "MEMBER 0000012345",
            "#001-1234567#",
            "1008 001 0012345",
            "00012345 RAISIN BREAD",
            "GST ID: 0013 7941 8112",
            "TEL-03 7728 2288 (GST ID 001234567890)",
        ] {
            // The phone number in the last line is found; the GST ID is not.
            if t.starts_with("TEL") {
                assert_eq!(strs(&PhoneNumbers, t), ["03 7728 2288"], "{t}");
                continue;
            }
            assert!(strs(&PhoneNumbers, t).is_empty(), "{t}");
        }
    }

    #[test]
    fn labelled_and_separated_phones_are_kept() {
        for (t, want) in [
            ("TEL : 0123456789", "0123456789"),
            ("TEL NO.: 03-1234 5678", "03-1234 5678"),
            ("FAX: 0312345678", "0312345678"),
            ("H/P:012-3456789 FAX:0312345678", "012-3456789"),
            ("TEL:\n0612345678", "0612345678"),
            ("GST ID: 001234567890\nTEL: 03-1234 5678", "03-1234 5678"),
            ("03-6123 4567", "03-6123 4567"),
            ("+39 333 123 4567", "+39 333 123 4567"),
            ("0049 30 123456", "0049 30 123456"),
            ("Tel. 3331234567", "3331234567"),
            ("FAX:03- 12345678", "03- 12345678"),
            ("TEL: 012 - 3456789 FAX: 03 - 12345678", "012 - 3456789"),
            ("TEL: 012 - 3456789 FAX: 03 - 12345678", "03 - 12345678"),
            ("TEL: 603-12345678", "603-12345678"),
            ("TEL NO. 03-1234-5678", "03-1234-5678"),
            ("OUTLET TEL: (603) 1234 5678", "(603) 1234 5678"),
            ("TEL: 03-1234 5678 / 012-345 6789", "012-345 6789"),
            ("TEL : 62345678", "62345678"),
        ] {
            assert!(strs(&PhoneNumbers, t).contains(&want.to_string()), "{t}: {:?}", strs(&PhoneNumbers, t));
        }
    }

    #[test]
    fn bare_digit_runs_are_shown_unticked() {
        let conf = |t: &str| crate::detect::rules::test_util::hits(&PhoneNumbers, t, Source::Ocr);
        assert_eq!(conf("3331234567")[0].1, Confidence::High);
        for t in ["0612345678", "012700054", "01-145995", "3012345678"] {
            assert_eq!(conf(t)[0].1, Confidence::Low, "{t}");
        }
        assert!(conf("001-2018/02/22 13:34:27").is_empty());
        assert!(conf("SP-NULL-18/06/04-1016956").is_empty());
    }

    /// Shapes OCR makes of receipt lines (made-up numbers).
    #[test]
    fn ocr_joined_receipt_lines() {
        let conf = |t: &str| crate::detect::rules::test_util::hits(&PhoneNumbers, t, Source::Ocr);
        // Item code read together with its prices.
        assert!(conf("004321 1.00 19.00 19").is_empty());
        // "00" without a phone label (a tax number whose label OCR garbled).
        assert_eq!(conf("CST 0. 0012 3456 7890")[0].1, Confidence::Low);
        // But "00" after a phone label, or "+", is a phone.
        assert_eq!(conf("Tel: 0039 06 1234 5678")[0].1, Confidence::High);
        assert_eq!(conf("+39 06 1234 5678")[0].1, Confidence::High);
        // A time glued to the number.
        assert!(conf("10/01/2024 20:01 1010 008").is_empty());
        // The start of a longer number.
        assert!(conf("01 1010 005 0050063").is_empty());
        // Prices run together into a 9-digit "mobile".
        assert_eq!(conf("320 300 320")[0].1, Confidence::Low);
    }

    #[test]
    fn ignores_dates_and_short_numbers() {
        assert!(strs(&PhoneNumbers, "on 01-02-2024 at 10:30, order 12345").is_empty());
    }
}
