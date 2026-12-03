//! Text folding shared by the verification re-scan and "My info": two
//! readings of the same value compare equal despite case, accents, spacing,
//! punctuation and the characters OCR confuses.

use std::ops::Range;
use zeroize::Zeroizing;

/// `s` folded for comparison, plus, per byte of the result, the byte range
/// of `s` it came from.
pub fn normalize(s: &str) -> (Zeroizing<String>, Vec<Range<usize>>) {
    let mut out = Zeroizing::new(String::with_capacity(s.len()));
    let mut map = Vec::with_capacity(s.len());
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let mut end = i + c.len_utf8();
        let lower = c.to_lowercase().next().unwrap_or(c);
        let folded = match lower {
            // "rn" read for "m", and back.
            'r' if chars.peek().is_some_and(|(_, n)| n.eq_ignore_ascii_case(&'n')) => {
                let (j, n) = chars.next().expect("peeked");
                end = j + n.len_utf8();
                'm'
            }
            'o' | 'ò' | 'ó' | 'ô' | 'ö' | 'õ' | 'ø' => '0',
            'i' | 'l' | '|' | '!' | 'ì' | 'í' | 'î' | 'ï' => '1',
            's' => '5',
            'b' => '8',
            'z' => '2',
            'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c if c.is_alphanumeric() || c == '@' => c,
            // Spaces, separators, punctuation, NULs of UTF-16 text.
            _ => continue,
        };
        out.push(folded);
        map.extend(std::iter::repeat_n(i..end, folded.len_utf8()));
    }
    (out, map)
}
