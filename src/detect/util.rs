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
    fn trims_sentence_punct() {
        assert_eq!(trim_trailing_punct("https://x.y/a)."), "https://x.y/a".len());
        assert_eq!(trim_trailing_punct("https://x.y/(a)"), "https://x.y/(a)".len());
    }
}
