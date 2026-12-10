//! "My info": the user's own details (names, address, usernames, numbers),
//! always detected, in text, PDF text layers and OCR text.
//!
//! Matching ignores case, accents, spacing and punctuation, folds the
//! characters OCR confuses (see [`crate::fold`]), and allows a few typos on
//! longer values ([`typos_allowed`]). Digits are never edited: a phone
//! number with one digit changed is someone else's number. Two-word values
//! also match in reversed order ("Rossi, Mario"), and phone numbers written
//! with a country code also match without it.

use crate::detect::util::is_word;
use crate::detect::{Confidence, Finding, Rule, Source};
use crate::fold::normalize;
use std::ops::Range;
use zeroize::Zeroizing;

pub const RULE_ID: &str = "myinfo";
/// Values shorter than this (after folding) are not searched: they would
/// match all over ordinary text.
pub const MIN_LEN: usize = 3;
/// Limits that keep the stored file and the matching small.
pub const MAX_ENTRIES: usize = 200;
pub const MAX_LABEL_LEN: usize = 60;
pub const MAX_VALUE_LEN: usize = 200;

/// One saved detail. The label is the user's own name for it ("Phone").
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub label: Zeroizing<String>,
    pub value: Zeroizing<String>,
}

/// Never prints the contents, only their lengths.
impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Entry({} + {} chars)", self.label.chars().count(), self.value.chars().count())
    }
}

impl Entry {
    pub fn new(label: &str, value: &str) -> Self {
        Self { label: Zeroizing::new(label.into()), value: Zeroizing::new(value.into()) }
    }

    /// Why this entry can't be searched for, if it can't.
    pub fn problem(&self) -> Option<&'static str> {
        let len = normalize(&self.value).0.chars().count();
        if self.value.trim().is_empty() {
            Some("empty")
        } else if len < MIN_LEN {
            Some("too short to search for")
        } else {
            None
        }
    }
}

impl Entry {
    /// The entry as saved: label and value without surrounding spaces or
    /// line breaks.
    pub fn trimmed(&self) -> Self {
        Self::new(self.label.trim(), self.value.trim())
    }
}

/// Characters that separate several values typed or pasted into one row.
const SEPARATORS: [char; 5] = ['\n', '\r', '\t', ';', ','];

/// The separate values in `text` when it looks like several (one per line,
/// or separated by `;`, `,` or tabs), each trimmed; empty when it is one.
///
/// Each entry is matched as a whole, so "Mario Rossi, mario@example.com"
/// in one entry only matches where that whole string appears. The editor
/// offers to split such text into one entry per value.
pub fn split_values(text: &str) -> Vec<Zeroizing<String>> {
    let parts: Vec<Zeroizing<String>> = text
        .split(SEPARATORS)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| Zeroizing::new(p.to_string()))
        .collect();
    if parts.len() > 1 { parts } else { Vec::new() }
}

/// Replaces entry `row` with one entry per value in `parts` (the first keeps
/// the row's label, the others get none), in order, where the row was.
pub fn split_entry(entries: &mut Vec<Entry>, row: usize, parts: &[Zeroizing<String>]) {
    let Some(first) = entries.get(row) else { return };
    let label = first.label.clone();
    let new: Vec<Entry> =
        parts.iter().enumerate().map(|(i, p)| Entry::new(if i == 0 { &label } else { "" }, p)).collect();
    entries.splice(row..=row, new);
}

/// Text with several lines pasted into a value: the single-line field
/// joined the lines with spaces (`\r` and `\n` each became one), which
/// would make them one value. `pasted` is the clipboard text as it was.
/// Returns the value with the pasted part written as `a; b; c` instead, so
/// the editor offers to split it ([`split_values`]); text typed around it
/// is kept, separated the same way. `None` when the paste was one line or
/// can't be found in the value (cut short by the length limit).
pub fn mark_pasted_lines(value: &str, pasted: &str) -> Option<Zeroizing<String>> {
    let parts = split_values(pasted);
    if parts.is_empty() || !pasted.contains(['\n', '\r']) {
        return None;
    }
    let joined = pasted.replace(['\r', '\n'], " ");
    let at = value.find(&joined)?;
    let (before, after) = (value[..at].trim(), value[at + joined.len()..].trim());
    let mut out: Vec<&str> = Vec::new();
    if !before.is_empty() {
        out.push(before);
    }
    out.extend(parts.iter().map(|p| p.as_str()));
    if !after.is_empty() {
        out.push(after);
    }
    Some(Zeroizing::new(out.join("; ")))
}

/// Up to `max` examples of text the value matches, for the editor's hint:
/// the value itself, in capitals, reversed (two words) and the other phone
/// forms. Typo-tolerant matches are not listed (see [`typos_allowed`]).
pub fn match_examples(value: &str, max: usize) -> Vec<Zeroizing<String>> {
    let value = value.trim();
    if Pattern::new(value).is_none() {
        return Vec::new();
    }
    let mut out: Vec<Zeroizing<String>> = Vec::new();
    let mut push = |s: String| {
        if !out.iter().any(|o| **o == s) {
            out.push(Zeroizing::new(s));
        }
    };
    let forms = forms(value);
    push(forms[0].to_string());
    if value.chars().any(char::is_lowercase) {
        push(value.to_uppercase());
    }
    for f in &forms[1..] {
        push(f.to_string());
        if f.chars().any(char::is_lowercase) {
            push(f.to_uppercase());
        }
    }
    out.truncate(max);
    out
}

/// Edits allowed when matching a value of `len` folded characters: none
/// below 5, one up to 9, two from 10.
pub fn typos_allowed(len: usize) -> u32 {
    match len {
        0..5 => 0,
        5..10 => 1,
        _ => 2,
    }
}

/// A folded string, one element per character: the folded char, whether
/// the original was a digit, and the byte range of the original.
struct Folded {
    chars: Zeroizing<Vec<char>>,
    digit: Vec<bool>,
    spans: Vec<Range<usize>>,
}

fn fold(s: &str) -> Folded {
    let (text, map) = normalize(s);
    let mut chars = Zeroizing::new(Vec::with_capacity(text.len()));
    let mut digit = Vec::with_capacity(text.len());
    let mut spans = Vec::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        let span = map[i].clone();
        digit.push(s[span.clone()].chars().all(|c| c.is_ascii_digit()));
        chars.push(c);
        spans.push(span);
    }
    Folded { chars, digit, spans }
}

struct Pattern {
    folded: Folded,
    typos: u32,
    /// Only matches standing alone, not inside a longer word.
    whole_word: bool,
    /// Copies of a value without digits (a name): not joined to more
    /// letters, even when found inside longer text.
    letter_bounded: bool,
    /// Copies only: a match that starts or ends with a digit must not
    /// continue into more digits (a number inside a longer number is
    /// another number)...
    digit_bounded: bool,
    /// ...unless it is the whole value, matched exactly (the verifier
    /// finds that one anywhere).
    exact_anywhere: bool,
}

impl Pattern {
    fn new(value: &str) -> Option<Self> {
        let folded = fold(value);
        let len = folded.chars.len();
        (len >= MIN_LEN).then(|| Self {
            folded,
            typos: typos_allowed(len),
            whole_word: true,
            letter_bounded: false,
            digit_bounded: false,
            exact_anywhere: false,
        })
    }
}

/// Copies of values this long (folded) are also found inside longer words;
/// shorter ones only as whole words. Same limit as the verification re-scan.
pub const COPY_SUBSTRING_LEN: usize = crate::verify::MIN_SUBSTRING_LEN;

/// The patterns one value is searched as.
fn patterns(value: &str) -> Vec<Pattern> {
    forms(value.trim()).iter().filter_map(|f| Pattern::new(f)).collect()
}

/// The forms one value is searched in: itself, reversed (two words) and,
/// for a phone with a country code, without it and with the other prefix.
fn forms(value: &str) -> Vec<Zeroizing<String>> {
    let mut forms = vec![Zeroizing::new(value.to_string())];
    let words: Vec<&str> = value.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
    if let [a, b] = words[..]
        && a.chars().any(char::is_alphabetic)
        && b.chars().any(char::is_alphabetic)
    {
        forms.push(Zeroizing::new(format!("{b} {a}")));
    }
    // "+39 333 1234567" is also written "333 1234567".
    if let [first, rest @ ..] = &words[..]
        && !rest.is_empty()
        && (first.starts_with('+') || first.starts_with("00"))
        && first.trim_start_matches('+').bytes().all(|b| b.is_ascii_digit())
        && rest.iter().all(|w| w.bytes().all(|b| b.is_ascii_digit() || b == b'-' || b == b'.'))
    {
        forms.push(Zeroizing::new(rest.join(" ")));
        // And with the other international prefix: "+39" is "0039".
        let code = first.trim_start_matches('+').trim_start_matches("00");
        let other = if first.starts_with('+') { format!("00{code}") } else { format!("+{code}") };
        forms.push(Zeroizing::new(format!("{other} {}", rest.join(" "))));
    }
    forms
}

/// The saved details as a detection rule.
pub struct MyInfo {
    patterns: Vec<Pattern>,
}

impl MyInfo {
    pub fn new(entries: &[Entry]) -> Self {
        Self { patterns: entries.iter().flat_map(|e| patterns(&e.value)).collect() }
    }

    /// A matcher for other copies of `value` (a ticked detection) in the
    /// same document: matched like My info, but a value of
    /// [`COPY_SUBSTRING_LEN`] or more characters also counts inside a longer
    /// word (OCR joins neighbours, and a value can be part of a longer one),
    /// but a number only counts inside a longer one when it is the whole
    /// value, matched exactly.
    pub fn copies(value: &str) -> Self {
        let mut patterns = patterns(value);
        for (i, p) in patterns.iter_mut().enumerate() {
            p.whole_word = p.folded.chars.len() < COPY_SUBSTRING_LEN;
            p.letter_bounded = !value.chars().any(|c| c.is_ascii_digit());
            p.digit_bounded = true;
            // Other forms ("333 1234567" for "+39 333 1234567") don't.
            p.exact_anywhere = i == 0;
        }
        Self { patterns }
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }
}

impl Rule for MyInfo {
    fn id(&self) -> &'static str {
        RULE_ID
    }

    fn label(&self) -> &'static str {
        "My info"
    }

    fn find(&self, text: &str, source: Source) -> Vec<Finding> {
        if self.patterns.is_empty() {
            return Vec::new();
        }
        let hay = fold(text);
        let mut hits: Vec<(u32, Range<usize>)> = Vec::new();
        for p in &self.patterns {
            for (cost, r) in search(&hay, p) {
                // In bytes of `text`, standalone (not inside a longer word).
                let mut bytes = hay.spans[r.start].start..hay.spans[r.end - 1].end;
                // A "+" right before a number is part of it ("+39 ...").
                if hay.digit[r.start] && text[..bytes.start].ends_with('+') {
                    bytes.start -= 1;
                }
                if p.digit_bounded && !(p.exact_anywhere && cost == 0) && !digit_bounded(text, &bytes) {
                    continue;
                }
                let fits = if p.whole_word {
                    standalone(text, &bytes, source)
                } else {
                    !p.letter_bounded || letter_bounded(text, &bytes, source)
                };
                if fits {
                    hits.push((cost, bytes));
                }
            }
        }
        // Best first: fewest typos, then longest; overlaps dropped.
        hits.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.len().cmp(&a.1.len())).then(a.1.start.cmp(&b.1.start)));
        let mut out: Vec<Finding> = Vec::new();
        for (_, r) in hits {
            if !out.iter().any(|f| r.start < f.range.end && f.range.start < r.end) {
                out.push(Finding::new(r, Confidence::High));
            }
        }
        out.sort_by_key(|f| f.range.start);
        out
    }
}

/// `range` of `text` is not part of a longer word. OCR sometimes joins two
/// words whose boxes nearly touch ("diViale"), so in OCR text a change from
/// lower to upper case also counts as a word boundary.
fn standalone(text: &str, range: &Range<usize>, source: Source) -> bool {
    use crate::detect::util::{char_after, char_before};
    let camel = |a: Option<char>, b: Option<char>| {
        source == Source::Ocr && a.is_some_and(char::is_lowercase) && b.is_some_and(char::is_uppercase)
    };
    let (before, first) = (char_before(text, range.start), char_after(text, range.start));
    let (last, after) = (char_before(text, range.end), char_after(text, range.end));
    (!before.is_some_and(is_word) || camel(before, first)) && (!after.is_some_and(is_word) || camel(last, after))
}

/// `range` of `text` doesn't start or end in the middle of a run of letters
/// ("Giulia" in "Giuliana" is another name). A copy may still be joined to
/// digits or punctuation ("ZENANDCOFFEE2024"), or, in OCR text, to a word
/// starting with a capital. (Values with digits, secrets mostly, are found
/// inside any longer word: there they are still the same secret.)
fn letter_bounded(text: &str, range: &Range<usize>, source: Source) -> bool {
    use crate::detect::util::{char_after, char_before};
    let joined = |a: Option<char>, b: Option<char>| {
        a.is_some_and(char::is_alphabetic)
            && b.is_some_and(char::is_alphabetic)
            && !(source == Source::Ocr && a.is_some_and(char::is_lowercase) && b.is_some_and(char::is_uppercase))
    };
    let (before, first) = (char_before(text, range.start), char_after(text, range.start));
    let (last, after) = (char_before(text, range.end), char_after(text, range.end));
    !joined(before, first) && !joined(last, after)
}

/// `range` of `text` doesn't start or end in the middle of a run of digits.
fn digit_bounded(text: &str, range: &Range<usize>) -> bool {
    use crate::detect::util::{char_after, char_before};
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    !(digit(char_before(text, range.start)) && digit(char_after(text, range.start))
        || digit(char_before(text, range.end)) && digit(char_after(text, range.end)))
}

const NEVER: u32 = u32::MAX / 2;

/// Approximate matches of `p` in `hay` (Sellers' algorithm): ranges of
/// `hay` characters within `p.typos` edits, each with its cost. An edit may
/// not touch a digit, and a match starts with the pattern's first character
/// and ends with its last two (so typos can't be spent on a longer word's
/// ending: "Rossini" is not "Rossi").
fn search(hay: &Folded, p: &Pattern) -> Vec<(u32, Range<usize>)> {
    let pat = &p.folded;
    let m = pat.chars.len();
    let n = hay.chars.len();
    if m == 0 || n == 0 {
        return Vec::new();
    }
    // Per pattern prefix length j: (cost, start in hay) of the best
    // alignment ending at the current hay position.
    let mut prev: Vec<(u32, usize)> = vec![(NEVER, 0); m + 1];
    let mut cur = prev.clone();
    prev[0] = (0, 0);
    for j in 1..=m {
        let del = if pat.digit[j - 1] { NEVER } else { 1 };
        prev[j] = (prev[j - 1].0.saturating_add(del).min(NEVER), 0);
    }
    let mut found: Vec<(u32, Range<usize>)> = Vec::new();
    for i in 0..n {
        let (c, c_digit) = (hay.chars[i], hay.digit[i]);
        cur[0] = (0, i + 1);
        for j in 1..=m {
            let same = c == pat.chars[j - 1];
            let sub = if same {
                0
            } else if c_digit || pat.digit[j - 1] {
                NEVER
            } else {
                1
            };
            let ins = if c_digit { NEVER } else { 1 };
            let del = if pat.digit[j - 1] { NEVER } else { 1 };
            let diag = (prev[j - 1].0.saturating_add(sub), if j == 1 { i } else { prev[j - 1].1 });
            let up = (prev[j].0.saturating_add(ins), prev[j].1);
            let left = (cur[j - 1].0.saturating_add(del), cur[j - 1].1);
            cur[j] =
                [diag, up, left].into_iter().min_by_key(|x| x.0).map(|(c, s)| (c.min(NEVER), s)).unwrap_or((NEVER, 0));
        }
        let (cost, start) = cur[m];
        let ends_alike = c == pat.chars[m - 1] && (m < 2 || (i > start && hay.chars[i - 1] == pat.chars[m - 2]));
        if cost <= p.typos && start <= i && hay.chars[start] == pat.chars[0] && ends_alike {
            found.push((cost, start..i + 1));
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(values: &[&str]) -> MyInfo {
        MyInfo::new(&values.iter().map(|v| Entry::new("x", v)).collect::<Vec<_>>())
    }

    fn found<'a>(r: &MyInfo, text: &'a str) -> Vec<&'a str> {
        r.find(text, Source::Text).into_iter().map(|f| &text[f.range]).collect()
    }

    const DOC: &str = "Conduttrice: Giulia Ferraresi, Via dei Tigli 14\n\
                       Email: giulia.ferraresi@example.com  Tel: +39 347 555 0192\n";

    /// The cause of the missed values: several values in one entry are one
    /// value, found only where the whole string appears.
    #[test]
    fn several_values_in_one_entry_match_only_together() {
        let one = rule(&["Giulia Ferraresi Via dei Tigli 14 giulia.ferraresi@example.com +39 347 555 0192"]);
        assert!(found(&one, DOC).is_empty());
        let commas = rule(&["Giulia Ferraresi, Via dei Tigli 14, giulia.ferraresi@example.com, +39 347 555 0192"]);
        assert!(found(&commas, DOC).is_empty());
        let split = rule(&["Giulia Ferraresi", "Via dei Tigli 14", "giulia.ferraresi@example.com", "+39 347 555 0192"]);
        assert_eq!(
            found(&split, DOC),
            ["Giulia Ferraresi", "Via dei Tigli 14", "giulia.ferraresi@example.com", "+39 347 555 0192"]
        );
    }

    #[test]
    fn surrounding_spaces_and_line_breaks_are_ignored() {
        let r = rule(&["  Giulia Ferraresi \n", "\tgiulia.ferraresi@example.com\r\n", "+39 347 555 0192   "]);
        assert_eq!(found(&r, DOC), ["Giulia Ferraresi", "giulia.ferraresi@example.com", "+39 347 555 0192"]);
        let e = Entry::new(" Email \n", " giulia.ferraresi@example.com \r\n").trimmed();
        assert_eq!((e.label.as_str(), e.value.as_str()), ("Email", "giulia.ferraresi@example.com"));
    }

    fn values(entries: &[Entry]) -> Vec<(&str, &str)> {
        entries.iter().map(|e| (e.label.as_str(), e.value.as_str())).collect()
    }

    #[test]
    fn several_values_are_split_into_entries() {
        assert!(split_values("Giulia Ferraresi").is_empty());
        assert!(split_values("  Giulia Ferraresi \n").is_empty());
        let parts = split_values("Giulia Ferraresi\r\nVia dei Tigli 14\n\n giulia@example.com ; +39 347 555 0192,x1");
        let parts: Vec<&str> = parts.iter().map(|p| p.as_str()).collect();
        assert_eq!(parts, ["Giulia Ferraresi", "Via dei Tigli 14", "giulia@example.com", "+39 347 555 0192", "x1"]);

        let mut entries = vec![Entry::new("Before", "a1b2c3"), Entry::new("Me", "x, y z"), Entry::new("After", "zzz")];
        split_entry(&mut entries, 1, &split_values("Giulia Ferraresi, giulia@example.com"));
        assert_eq!(
            values(&entries),
            [("Before", "a1b2c3"), ("Me", "Giulia Ferraresi"), ("", "giulia@example.com"), ("After", "zzz")]
        );
    }

    /// A single-line field turns a pasted "a\r\nb" into "a  b"; the paste is
    /// written back as "a; b" so the editor offers to split it.
    #[test]
    fn pasted_lines_are_marked_for_splitting() {
        let pasted = "Giulia Ferraresi\r\nVia dei Tigli 14\r\ngiulia.ferraresi@example.com\n";
        let joined = pasted.replace(['\r', '\n'], " ");
        let v = mark_pasted_lines(&joined, pasted).unwrap();
        assert_eq!(v.as_str(), "Giulia Ferraresi; Via dei Tigli 14; giulia.ferraresi@example.com");
        let mut entries = vec![Entry::new("Me", &v), Entry::new("After", "zzz")];
        split_entry(&mut entries, 0, &split_values(&v));
        assert_eq!(
            values(&entries),
            [
                ("Me", "Giulia Ferraresi"),
                ("", "Via dei Tigli 14"),
                ("", "giulia.ferraresi@example.com"),
                ("After", "zzz")
            ]
        );
        // Pasted after text already typed in the row: that text stays.
        let v = mark_pasted_lines(&format!("+39 347 555 0192 {joined}"), pasted).unwrap();
        assert_eq!(v.as_str(), "+39 347 555 0192; Giulia Ferraresi; Via dei Tigli 14; giulia.ferraresi@example.com");
        // One line, or a paste the field cut short: left as it is.
        assert!(mark_pasted_lines("Giulia Ferraresi ", "Giulia Ferraresi\n").is_none());
        assert!(mark_pasted_lines("Giulia Ferraresi Via", pasted).is_none());
    }

    #[test]
    fn match_examples_show_the_forms_searched() {
        let ex = |v: &str| match_examples(v, 4).iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            ex("Giulia Ferraresi "),
            ["Giulia Ferraresi", "GIULIA FERRARESI", "Ferraresi Giulia", "FERRARESI GIULIA"]
        );
        assert_eq!(ex("+39 347 555 0192"), ["+39 347 555 0192", "347 555 0192", "0039 347 555 0192"]);
        assert!(ex("ab").is_empty() && ex("   ").is_empty());
        // Every example is found by the rule itself.
        let r = rule(&["Giulia Ferraresi", "+39 347 555 0192"]);
        for e in ex("Giulia Ferraresi").iter().chain(&ex("+39 347 555 0192")) {
            assert_eq!(found(&r, &format!("x {e} y")), [e.as_str()], "{e}");
        }
    }

    #[test]
    fn case_spacing_punctuation_and_accents_are_ignored() {
        let r = rule(&["Mario Rossi", "Via Garibaldi 12, 20121 Milano"]);
        assert_eq!(found(&r, "Signor MARIO ROSSI, nato"), ["MARIO ROSSI"]);
        assert_eq!(found(&r, "mario  rossi"), ["mario  rossi"]);
        assert_eq!(found(&r, "MarioRossi"), ["MarioRossi"]);
        assert_eq!(found(&r, "via garibaldi 12 - 20121 milano"), ["via garibaldi 12 - 20121 milano"]);
        let r = rule(&["Nicolò Bianchi"]);
        assert_eq!(found(&r, "NICOLO BIANCHI"), ["NICOLO BIANCHI"]);
    }

    #[test]
    fn two_word_values_match_reversed() {
        let r = rule(&["Mario Rossi"]);
        assert_eq!(found(&r, "Rossi Mario"), ["Rossi Mario"]);
        assert_eq!(found(&r, "Rossi, Mario"), ["Rossi, Mario"]);
    }

    #[test]
    fn ocr_confusions_and_typos_are_tolerated() {
        let r = rule(&["Mario Rossi", "mario.rossi12@example.org", "Via Garibaldi 12, 20121 Milano"]);
        // Folded: rn/m, 0/O, 1/l, 5/S.
        assert_eq!(found(&r, "Marlo Ro5si"), ["Marlo Ro5si"]);
        assert_eq!(found(&r, "rnario.rossil2@exarnple.org"), ["rnario.rossil2@exarnple.org"]);
        // Real typos: 2 allowed for 10+ characters.
        assert_eq!(found(&r, "Maro Rosi"), ["Maro Rosi"]);
        assert_eq!(found(&r, "V. Garibaldi 12 20121 Milano"), ["V. Garibaldi 12 20121 Milano"]);
        assert!(found(&r, "Mxx Rxxsi").is_empty());
        // Short values: one typo for 5 to 9 characters, none below.
        let r = rule(&["Lucia", "Ugo"]);
        assert_eq!(found(&r, "Lcia e Lucia"), ["Lcia", "Lucia"]);
        // Typos are never spent on the ending: another name ends differently.
        assert!(found(&r, "Luca").is_empty());
        assert!(found(&r, "Ugi").is_empty());
        assert_eq!(found(&r, "UGO"), ["UGO"]);
    }

    #[test]
    fn digits_are_never_edited() {
        let r = rule(&["+39 333 1234567", "AB1234567"]);
        assert_eq!(found(&r, "tel. +39 333 1234567"), ["+39 333 1234567"]);
        assert_eq!(found(&r, "cell 333-123-4567"), ["333-123-4567"]);
        assert_eq!(found(&r, "0039 3331234567"), ["0039 3331234567"]);
        assert_eq!(found(&r, "0039-333-1234567"), ["0039-333-1234567"]);
        assert!(found(&r, "+39 333 1239567").is_empty(), "one digit changed is another number");
        assert!(found(&r, "+39 333 123456").is_empty(), "a digit missing");
        assert!(found(&r, "AB1234568").is_empty());
        assert_eq!(found(&r, "A8 1234 567"), ["A8 1234 567"]);
    }

    #[test]
    fn only_whole_words_match() {
        let r = rule(&["Mario Rossi", "Ugo"]);
        assert!(found(&r, "Mario Rossini").is_empty());
        assert!(found(&r, "Hugo").is_empty());
        // OCR joins words whose boxes nearly touch; a case change still
        // separates them there, but not in real text.
        assert!(found(&r, "perMario Rossi").is_empty());
        let ocr: Vec<&str> =
            r.find("perMario Rossi", Source::Ocr).into_iter().map(|f| &"perMario Rossi"[f.range]).collect();
        assert_eq!(ocr, ["Mario Rossi"]);
        assert!(found(&r, "Mario Bianchi").is_empty());
        assert!(found(&r, "Luigi Rossi").is_empty());
    }

    #[test]
    fn too_short_and_empty_values_are_ignored() {
        assert!(rule(&["", "  ", "AB", "a-b"]).is_empty());
        assert_eq!(Entry::new("x", "AB").problem(), Some("too short to search for"));
        assert_eq!(Entry::new("x", " ").problem(), Some("empty"));
        assert_eq!(Entry::new("x", "Ugo").problem(), None);
    }

    #[test]
    fn copies_of_long_values_are_found_inside_words() {
        let find = |value: &str, text: &'static str| -> Vec<&'static str> {
            MyInfo::copies(value).find(text, Source::Ocr).into_iter().map(|f| &text[f.range]).collect()
        };
        assert_eq!(find("zenandcoffee", "WIFI: ZENANDCOFFEE2024"), ["ZENANDCOFFEE"]);
        assert_eq!(find("07-5208680", "TEL07-5208680 FAX:07 5208680"), ["07-5208680", "07 5208680"]);
        assert_eq!(find("me@hotmail.com", "mail me@hotmail,.com"), ["me@hotmail,.com"]);
        // Under 6 characters: whole words only.
        assert_eq!(find("Ugo12", "Ugo12 HUgo12x"), ["Ugo12"]);
        assert!(find("Ugo12", "xugo12").is_empty());
        // Digits are never edited.
        assert!(find("8850199320722", "8850199320723").is_empty());
        // Inside a longer number only an exact copy counts: an OCR-misread
        // one there is more likely another number.
        assert_eq!(find("019932072", "885019932072: 1"), ["019932072"]);
        assert!(find("ABX0023885", "Bill ABY00238851").is_empty());
        assert_eq!(find("ABX0023885", "Bill ABY0023885 x"), ["ABY0023885"]);
        // A shorter form of a phone number doesn't count there either.
        assert!(find("002 0023885", "Bill 20180209513200023885").is_empty());
        assert_eq!(find("+39 3331234567", "tel 3331234567"), ["3331234567"]);
    }

    #[test]
    fn a_name_is_not_found_inside_a_longer_name() {
        // 04_my_info.pdf's near-miss line, with a single-word entry.
        let line = "Giuliana Ferrari, Via dei Tigli 41, Bologna";
        assert!(rule(&["Giulia"]).find(line, Source::Text).is_empty());
        assert!(rule(&["Giulia"]).find(line, Source::Ocr).is_empty());
        // Nor as a copy of a ticked "Giulia" (copies of 6+ characters are
        // otherwise also found joined to other text).
        assert!(MyInfo::copies("Giulia").find(line, Source::Ocr).is_empty());
        assert!(MyInfo::copies("Giulia").find(line, Source::Text).is_empty());
        assert_eq!(MyInfo::copies("Giulia").find("Giulia Ferraresi", Source::Text).len(), 1);
    }

    #[test]
    fn overlapping_hits_keep_the_best() {
        let r = rule(&["mario.rossi12", "mario.rossi12@example.org"]);
        assert_eq!(found(&r, "write to mario.rossi12@example.org"), ["mario.rossi12@example.org"]);
    }
}
