//! Shared helpers for rules: boundaries, checksums, confidence.

use super::Confidence;
use std::ops::Range;

/// True if `c` would continue a "word" (so a match next to it is not standalone).
pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub fn char_before(text: &str, pos: usize) -> Option<char> {
    text[..pos].chars().next_back()
}

pub fn char_after(text: &str, pos: usize) -> Option<char> {
    text[pos..].chars().next()
}

/// True if the characters just outside `range` do not satisfy `continues`.
pub fn standalone(text: &str, range: &Range<usize>, continues: impl Fn(char) -> bool) -> bool {
    !char_before(text, range.start).is_some_and(&continues) && !char_after(text, range.end).is_some_and(&continues)
}

/// Confidence for a checksum-validated rule. A failing checksum is kept as
/// low confidence (shown, unchecked) instead of dropped: an OCR misread or a
/// single typo breaks the checksum, yet the value still exposes most of the
/// real data.
pub fn checksum_confidence(valid: bool) -> Confidence {
    if valid { Confidence::High } else { Confidence::Low }
}

pub fn digits(s: &str) -> Vec<u8> {
    s.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect()
}

/// Luhn mod-10 check over a digit slice.
pub fn luhn(d: &[u8]) -> bool {
    if d.is_empty() {
        return false;
    }
    let sum: u32 = d
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &x)| {
            let x = u32::from(x);
            if i % 2 == 1 {
                let y = x * 2;
                if y > 9 { y - 9 } else { y }
            } else {
                x
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

/// Moves `pos` back to the nearest char boundary at or before it.
pub fn floor_boundary(text: &str, mut pos: usize) -> usize {
    pos = pos.min(text.len());
    while !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

/// The text before `pos`: the start of its line plus up to `lines` whole
/// lines above it. Labels ("TEL:", "CARD NO") sit there on receipts and
/// forms, often on the line above the value.
pub fn text_before(text: &str, pos: usize, lines: usize) -> &str {
    let mut start = pos;
    for _ in 0..=lines {
        match text[..start].rfind('\n') {
            Some(nl) if start > 0 => start = nl,
            _ => return &text[..pos],
        }
    }
    &text[start + 1..pos]
}

/// Whether `label` matches in [`text_before`], reading '_' as a space so
/// JSON keys and identifiers ("date_of_birth", "bic_8") count as labels.
pub fn label_before(label: &regex::Regex, text: &str, pos: usize, lines: usize) -> bool {
    label.is_match(&text_before(text, pos, lines).replace('_', " "))
}

/// The rest of the line after `pos`.
pub fn line_after(text: &str, pos: usize) -> &str {
    let rest = &text[pos..];
    &rest[..rest.find('\n').unwrap_or(rest.len())]
}

/// Strips trailing punctuation that is usually sentence punctuation, not
/// part of the match (URLs and the like). Closing brackets are only removed
/// when unbalanced.
pub fn trim_trailing_punct(s: &str) -> usize {
    let mut end = s.len();
    while let Some(c) = s[..end].chars().next_back() {
        let strip = match c {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' => true,
            ')' => s[..end].matches('(').count() < s[..end].matches(')').count(),
            ']' => s[..end].matches('[').count() < s[..end].matches(']').count(),
            '}' => s[..end].matches('{').count() < s[..end].matches('}').count(),
            _ => false,
        };
        if !strip {
            break;
        }
        end -= c.len_utf8();
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luhn_known() {
        assert!(luhn(&digits("4111111111111111")));
        assert!(!luhn(&digits("4111111111111112")));
    }

    #[test]
    fn text_around() {
        let t = "a\nCARD NO\nx 4111\ny";
        let pos = t.find("4111").unwrap();
        assert_eq!(text_before(t, pos, 0), "x ");
        assert_eq!(text_before(t, pos, 1), "CARD NO\nx ");
        assert_eq!(text_before(t, pos, 5), "a\nCARD NO\nx ");
        assert_eq!(text_before("ab", 1, 0), "a");
        assert_eq!(line_after(t, pos), "4111");
        assert_eq!(line_after(t, t.len()), "");
    }

    #[test]
    fn trims_sentence_punct() {
        assert_eq!(trim_trailing_punct("https://x.y/a)."), "https://x.y/a".len());
        assert_eq!(trim_trailing_punct("https://x.y/(a)"), "https://x.y/(a)".len());
    }
}
