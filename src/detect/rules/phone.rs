//! Phone numbers: international (+CC / 00CC) and Italian national formats.
//! Digit groups may be separated by spaces, dashes, dots or slashes.

use super::lazy_regex;
use crate::detect::util::standalone;
use crate::detect::{Confidence, Finding, Rule, Source};
use std::ops::Range;

lazy_regex!(INTL, r"(?:\+|\b00)[1-9]\d{0,3}(?:[ .\-/]?\(?\d{1,5}\)?){1,8}");
lazy_regex!(IT_MOBILE, r"\b3\d{2}[ .\-]?\d{3}[ .\-]?\d{3,4}\b");
lazy_regex!(IT_LANDLINE, r"\b0\d{1,3}[ ./\-]?\d{2,4}[ ]?\d{3,5}\b");
lazy_regex!(DIGIT_RUN, r"\d+");

pub struct PhoneNumbers;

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
                if !digits_after && standalone(text, &r, not_part) {
                    out.push(Finding::new(r, Confidence::High).kind("International"));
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
                if (min..=max).contains(&n) {
                    out.push(Finding::new(r, Confidence::High).kind(kind));
                }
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
    fn ignores_dates_and_short_numbers() {
        assert!(strs(&PhoneNumbers, "on 01-02-2024 at 10:30, order 12345").is_empty());
    }
}
