//! Payment card numbers (13-19 digits, Luhn). Groups may be separated by
//! spaces or dashes.
//!
//! Luhn alone passes one random number in ten, so on receipts it ticked
//! product barcodes and invoice numbers. A number is ticked when it passes
//! Luhn and has a card network's prefix and length (or a card label is
//! near). A 13-digit number needs a card label: on receipts those are
//! product barcodes, and 13-digit Visa cards are no longer issued.
//! Invoice/reference labels rule a number out, an item line (a price after
//! it, a quantity before it) lowers it.

use super::lazy_regex;
use crate::detect::util::{line_after, luhn, text_before};
use crate::detect::{Confidence, Finding, Rule, Source};

lazy_regex!(RUN, r"\b\d+(?:[ \-]\d+)*\b");
lazy_regex!(GROUP, r"\d+");
// Card labels on the value's line or up to two lines above it.
lazy_regex!(
    LABEL,
    r"(?i)\b(?:visa|master\s?card|maestro|amex|american\s+express|diners|discover|jcb|union\s?pay|carta\s+di\s+credito|credit\s*card|debit\s*card|loyalty\s+card|card\s*(?:no|nr|n\.|num(?:ber)?|#)|cc\s*(?:no|#))\b"
);
// A bare "Card:" / "Carta" right before the value.
lazy_regex!(LABEL_HERE, r"(?i)\b(?:card|carta|cc)\b[^\d\n]{0,12}$");
// Labels on the value's line that make it some other number, or a time
// right before it (OCR joins "12:53" and a receipt number).
lazy_regex!(
    NOT_CARD,
    r"(?i)\b(?:inv(?:oice)?|receipt|rcpt|ref|reference|order|gst|reg|bill|doc(?:ument)?|ticket|trans(?:action)?|serial|survey|tracking|awb|fattura|ordine|scontrino|tel|fax|phone|telefono)\b|\d:\d{0,2}\s?$"
);
lazy_regex!(PRICE_AFTER, r"^\s*(?:[x@*]\s*)?\d+[.,]\d{2}\b");
lazy_regex!(QTY_BEFORE, r"(?i)\b\d+\s*[x@*]\s*$");

pub struct CreditCards;

/// The card network whose prefix (IIN) and length fit the digits.
fn network(d: &[u8]) -> Option<&'static str> {
    let n = d.len();
    let p = |k: usize| d[..k.min(n)].iter().fold(0u32, |a, &x| a * 10 + u32::from(x));
    let len = |lo: usize, hi: usize| (lo..=hi).contains(&n);
    Some(match () {
        _ if d[0] == 4 && matches!(n, 13 | 16 | 19) => "Visa",
        _ if ((51..=55).contains(&p(2)) || (2221..=2720).contains(&p(4))) && n == 16 => "Mastercard",
        _ if matches!(p(2), 34 | 37) && n == 15 => "American Express",
        _ if (p(4) == 6011 || (644..=649).contains(&p(3)) || p(2) == 65) && len(16, 19) => "Discover",
        _ if p(2) == 62 && len(16, 19) => "UnionPay",
        _ if (3528..=3589).contains(&p(4)) && len(16, 19) => "JCB",
        _ if ((300..=305).contains(&p(3)) || matches!(p(2), 36 | 38 | 39)) && len(14, 19) => "Diners Club",
        _ if (2200..=2204).contains(&p(4)) && len(16, 19) => "Mir",
        _ if [5018, 5020, 5038, 5893, 6304, 6759, 6761, 6762, 6763].contains(&p(4)) && len(12, 19) => "Maestro",
        _ => return None,
    })
}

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

            // Every span of whole groups with 13-19 digits, longest first for
            // each start group, with the confidence it would get (if any).
            let mut spans = Vec::new();
            for si in 0..groups.len() {
                let start = groups[si].0;
                let before = text_before(text, start, 0);
                let labelled = LABEL.is_match(text_before(text, start, 2)) || LABEL_HERE.is_match(before);
                let other_number = NOT_CARD.is_match(before) && !labelled;
                for ei in (si..groups.len()).rev() {
                    let d = crate::detect::util::digits(&text[start..groups[ei].1]);
                    if !(13..=19).contains(&d.len()) || other_number {
                        continue;
                    }
                    let net = network(&d);
                    let barcode = d.len() == 13;
                    let item = PRICE_AFTER.is_match(line_after(text, groups[ei].1)) || QTY_BEFORE.is_match(before);
                    let conf = match (luhn(&d), labelled) {
                        (true, true) => Some(Confidence::High),
                        (true, false) if net.is_some() && !barcode => {
                            Some(if item { Confidence::Low } else { Confidence::High })
                        }
                        // A failed checksum is kept, unticked, when it still
                        // looks like a card (an OCR misread or a typo).
                        (false, true) => Some(Confidence::Low),
                        (false, false) if net.is_some() && !barcode && !item => Some(Confidence::Low),
                        _ => None,
                    };
                    if let Some(c) = conf {
                        spans.push((si, ei, c, net.unwrap_or("")));
                    }
                }
            }

            let mut next_free = 0;
            let mut any_high = false;
            for &(si, ei, c, kind) in &spans {
                if c == Confidence::High && si >= next_free {
                    out.push(Finding::new(groups[si].0..groups[ei].1, c).kind(kind));
                    next_free = ei + 1;
                    any_high = true;
                }
            }
            if !any_high && let Some(&(si, ei, c, kind)) = spans.first() {
                out.push(Finding::new(groups[si].0..groups[ei].1, c).kind(kind));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::{hits, strs};

    fn conf(t: &str) -> Vec<(String, Confidence)> {
        hits(&CreditCards, t, Source::Ocr)
    }

    #[test]
    fn leading_number_does_not_hide_card() {
        assert_eq!(strs(&CreditCards, "qty 2 4111 1111 1111 1111"), ["4111 1111 1111 1111"]);
    }

    #[test]
    fn finds_cards() {
        let t = "Visa 4111 1111 1111 1111 exp 12/29, MC 5555-5555-5555-4444, Amex 378282246310005";
        assert_eq!(strs(&CreditCards, t), ["4111 1111 1111 1111", "5555-5555-5555-4444", "378282246310005"]);
        for t in
            ["4111 1111 1111 1111", "5555 5555 5555 4444", "2223003122003222", "6011111111111117", "3530111333300000"]
        {
            assert_eq!(conf(t), [(t.to_string(), Confidence::High)], "{t}");
        }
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

    #[test]
    fn network_prefix_and_length() {
        assert!(network(&crate::detect::util::digits("4111111111111")).is_some()); // 13-digit Visa
        assert!(network(&crate::detect::util::digits("411111111111111")).is_none()); // Visa has no 15
        assert!(network(&crate::detect::util::digits("5611111111111111")).is_none());
        assert!(network(&crate::detect::util::digits("2721000000000000")).is_none());
    }

    #[test]
    fn product_barcodes_are_not_cards() {
        // All numbers in these tests are made up. Valid EAN-13 and Luhn,
        // Visa-like prefix and length: a product barcode.
        assert!(conf("4900000000023").is_empty());
        assert!(conf("MINERAL WATER 6X1.5L\n4900000000023\n2 X 6.50").is_empty());
        // ...unless a card label says otherwise.
        assert_eq!(conf("VISA 4900000000023")[0].1, Confidence::High);
    }

    #[test]
    fn invoice_numbers_are_not_cards() {
        assert!(conf("INVOICE NO: 2018000000000000000").is_empty());
        assert!(conf("INV-NO.4111111111111111").is_empty());
        assert!(conf("REF NO: 4111 1111 1111 1111").is_empty());
        // OCR joins phone lines and date/time + receipt number lines.
        assert!(conf("TEL: 03- 5512 3228 / FAX:03- 5512 3213").is_empty());
        assert!(conf("20/04/2024 20:48 4009 001 0010411").is_empty());
        // A card label still wins.
        assert_eq!(conf("12:53 VISA 4111 1111 1111 1111")[0].1, Confidence::High);
    }

    #[test]
    fn no_network_needs_a_label() {
        assert!(conf("7890000000000123").is_empty());
        assert_eq!(conf("CARD NUMBER\n7890000000000123")[0].1, Confidence::High);
        assert_eq!(conf("FUEL LOYALTY CARD\n6018000000000122\nPOINTS")[0].1, Confidence::High);
    }

    #[test]
    fn item_lines_lower_confidence() {
        assert_eq!(conf("4111111111111111 12.90")[0].1, Confidence::Low);
        assert_eq!(conf("2 X 4111111111111111")[0].1, Confidence::Low);
    }

    #[test]
    fn card_on_a_receipt_with_its_label_above() {
        assert_eq!(conf("MASTER CARD\n63.80\n5100000000001238")[0].1, Confidence::High);
    }
}
