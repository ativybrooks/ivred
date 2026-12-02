//! Payment card numbers (13-19 digits, Luhn). Groups may be separated by
//! spaces or dashes.

use super::lazy_regex;
use crate::detect::util::{checksum_confidence, luhn};
use crate::detect::{Confidence, Finding, Rule, Source};

lazy_regex!(RUN, r"\b\d+(?:[ \-]\d+)*\b");
lazy_regex!(GROUP, r"\d+");

pub struct CreditCards;

impl Rule for CreditCards {
    fn id(&self) -> &'static str {
        "card"
    }
    fn label(&self) -> &'static str {
        "Credit card numbers"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        let mut out = Vec::new();
        for m in RUN.find_iter(text) {
            // Digit groups as byte ranges in `text`.
            let groups: Vec<(usize, usize)> =
                GROUP.find_iter(m.as_str()).map(|g| (m.start() + g.start(), m.start() + g.end())).collect();
            let digits = |a: usize, b: usize| -> Vec<u8> { crate::detect::util::digits(&text[a..b]) };

            // Every span of whole groups with 13-19 digits and a plausible
            // first digit, longest first for each start group.
            let mut spans = Vec::new();
            for si in 0..groups.len() {
                if !(b'2'..=b'6').contains(&text.as_bytes()[groups[si].0]) {
                    continue;
                }
                for ei in (si..groups.len()).rev() {
                    let d = digits(groups[si].0, groups[ei].1);
                    if (13..=19).contains(&d.len()) {
                        spans.push((si, ei, luhn(&d)));
                    }
                }
            }

            let mut next_free = 0;
            let mut any_valid = false;
            for &(si, ei, ok) in &spans {
                if ok && si >= next_free {
                    out.push(Finding::new(groups[si].0..groups[ei].1, Confidence::High));
                    next_free = ei + 1;
                    any_valid = true;
                }
            }
            if !any_valid && let Some(&(si, ei, _)) = spans.first() {
                out.push(Finding::new(groups[si].0..groups[ei].1, checksum_confidence(false)));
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
    fn leading_number_does_not_hide_card() {
        assert_eq!(strs(&CreditCards, "qty 2 4111 1111 1111 1111"), ["4111 1111 1111 1111"]);
    }

    #[test]
    fn finds_cards() {
        let t = "Visa 4111 1111 1111 1111 exp 12/29, MC 5555-5555-5555-4444, Amex 378282246310005";
        assert_eq!(strs(&CreditCards, t), ["4111 1111 1111 1111", "5555-5555-5555-4444", "378282246310005"]);
    }

    #[test]
    fn trailing_group_is_not_swallowed() {
        assert_eq!(strs(&CreditCards, "4111 1111 1111 1111 2029"), ["4111 1111 1111 1111"]);
    }

    #[test]
    fn luhn_failure() {
        let t = "4111 1111 1111 1112";
        assert_eq!(hits(&CreditCards, t, Source::Text)[0].1, Confidence::Low);
        assert_eq!(hits(&CreditCards, t, Source::Ocr)[0].1, Confidence::Low);
    }
}
