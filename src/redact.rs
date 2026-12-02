//! Redaction of text: every selected range becomes a run of █ with the same
//! number of characters, so line layout is preserved.

use std::ops::Range;
use zeroize::Zeroizing;

pub const BLOCK: char = '█';

/// Replaces each byte range (on char boundaries) with one █ per char.
/// Overlapping or unsorted ranges are fine. Line breaks inside a range are
/// kept so multi-line matches (private keys) don't collapse the layout.
pub fn redact_text(text: &str, ranges: &[Range<usize>]) -> Zeroizing<String> {
    let mut sorted: Vec<Range<usize>> = ranges.iter().filter(|r| !r.is_empty()).cloned().collect();
    sorted.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in sorted {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }

    let mut out = Zeroizing::new(String::with_capacity(text.len() * 3));
    let mut pos = 0;
    for r in merged {
        out.push_str(&text[pos..r.start]);
        for c in text[r.clone()].chars() {
            out.push(if c == '\n' || c == '\r' { c } else { BLOCK });
        }
        pos = r.end;
    }
    out.push_str(&text[pos..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_char_length() {
        let t = "pw=hunter2 mail ma@x.it";
        let out = redact_text(t, &[3..10, 16..23]);
        assert_eq!(out.as_str(), "pw=███████ mail ███████");
        assert_eq!(out.chars().count(), t.chars().count());
    }

    #[test]
    fn overlapping_and_multiline() {
        let out = redact_text("ab\ncdè", &[0..4, 2..7]);
        assert_eq!(out.as_str(), "██\n███");
    }
}
