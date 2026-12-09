//! BIP39 recovery ("seed") phrases: 12 to 24 words from the English BIP39
//! list. A phrase whose checksum (the last bits of the last word, from
//! SHA-256 of the rest) is right is ticked; 8 or more list words in a row
//! after a seed / recovery phrase label are shown, unticked (a word may be
//! misspelled or misread, or the phrase cut short).

use super::lazy_regex;
use crate::detect::util::text_before;
use crate::detect::{Confidence, Finding, Rule, Source};
use sha2::{Digest, Sha256};
use std::ops::Range;
use std::sync::LazyLock;

/// The English BIP39 list (trezor/python-mnemonic, MIT; SHA-256
/// 2f5eed53a4727b4bf8880d8f3f199efc90e58503646d9ff8eff3a2ed3b24dbda).
static WORDS: LazyLock<Vec<&'static str>> = LazyLock::new(|| include_str!("bip39_english.txt").lines().collect());

lazy_regex!(WORD, r"[A-Za-z]+");
// What may sit between two words of a phrase: spaces, line breaks, commas,
// and numbering ("1. abandon 2) ability").
lazy_regex!(GAP, r"^[\s,;|]*(?:\d{1,2}[.):]?[\s,;|]*)?$");
lazy_regex!(
    LABEL,
    r"(?i)\b(?:seed|mnemonic|(?:recovery|secret|backup)\s+(?:phrase|words)|frase\s+(?:di\s+)?(?:recupero|ripristino)|parole\s+segrete)\b"
);
/// List words in a row that make a labelled phrase worth showing.
const LABELLED_MIN: usize = 8;

/// Index of `w` in the list, if it is a list word.
fn index(w: &str) -> Option<usize> {
    if w.len() < 3 || w.len() > 8 {
        return None;
    }
    WORDS.binary_search(&w.to_ascii_lowercase().as_str()).ok()
}

/// Whether the words' checksum is right (BIP39: 11 bits per word, the last
/// n/3 bits are the start of SHA-256 of the rest).
fn checksum_ok(idx: &[usize]) -> bool {
    let bits: Vec<bool> = idx.iter().flat_map(|&i| (0..11).rev().map(move |b| i >> b & 1 == 1)).collect();
    let cs = idx.len() / 3;
    let entropy: Vec<u8> =
        bits[..bits.len() - cs].chunks(8).map(|c| c.iter().fold(0u8, |acc, &b| acc << 1 | u8::from(b))).collect();
    let hash = Sha256::digest(&entropy);
    (0..cs).all(|i| bits[bits.len() - cs + i] == (hash[i / 8] >> (7 - i % 8) & 1 == 1))
}

pub struct SeedPhrases;

impl Rule for SeedPhrases {
    fn id(&self) -> &'static str {
        "seed_phrase"
    }
    fn label(&self) -> &'static str {
        "Seed phrases"
    }
    fn find(&self, text: &str, _source: Source) -> Vec<Finding> {
        // Runs of words with only gaps between them: (range, list index). A
        // token OCR glued together ("staffacid") counts as its list words.
        let mut runs: Vec<Vec<(Range<usize>, Option<usize>)>> = Vec::new();
        let mut prev_end = None;
        for m in WORD.find_iter(text) {
            if !prev_end.is_some_and(|e| GAP.is_match(&text[e..m.start()])) {
                runs.push(Vec::new());
            }
            let run = runs.last_mut().expect("pushed");
            match split(m.as_str()) {
                Some(parts) => run.extend(parts.into_iter().map(|i| (m.range(), Some(i)))),
                None => run.push((m.range(), None)),
            }
            prev_end = Some(m.end());
        }

        let mut out = Vec::new();
        for run in runs {
            let mut found = false;
            let mut i = 0;
            while i < run.len() {
                let len = run[i..].iter().take_while(|w| w.1.is_some()).count();
                if len >= 12 {
                    let words = &run[i..i + len];
                    let idx: Vec<usize> = words.iter().map(|w| w.1.expect("list word")).collect();
                    // From the end: a label before the phrase may be list words
                    // too ("seed phrase"), and pass the 4-bit checksum by chance.
                    let mut e = len;
                    while e >= 12 {
                        match [24, 21, 18, 15, 12].into_iter().find(|&n| n <= e && checksum_ok(&idx[e - n..e])) {
                            Some(n) => {
                                out.push(Finding::new(words[e - n].0.start..words[e - 1].0.end, Confidence::High));
                                found = true;
                                e -= n;
                            }
                            None => e -= 1,
                        }
                    }
                }
                i += len.max(1);
            }
            if !found {
                out.extend(labelled(text, &run));
            }
        }
        out
    }
}

/// Phrases that can't be verified (a misread word, cut short), shown after
/// a label: 8 or more list words, single other words in between allowed.
fn labelled(text: &str, run: &[(Range<usize>, Option<usize>)]) -> Option<Finding> {
    let first = run.iter().position(|w| w.1.is_some())?;
    if !LABEL.is_match(text_before(text, run[first].0.start, 2)) {
        return None;
    }
    let (mut last, mut count) = (first, 0);
    for (k, w) in run.iter().enumerate().skip(first) {
        if w.1.is_some() {
            (last, count) = (k, count + 1);
        } else if run.get(k + 1).is_none_or(|n| n.1.is_none()) {
            break;
        }
    }
    (count >= LABELLED_MIN).then(|| Finding::new(run[first].0.start..run[last].0.end, Confidence::Low))
}

/// `w` as one or more list words (OCR may drop the spaces between them).
fn split(w: &str) -> Option<Vec<usize>> {
    if let Some(i) = index(w) {
        return Some(vec![i]);
    }
    if w.len() < 6 || w.len() > 32 {
        return None;
    }
    (3..=w.len() - 3).find_map(|k| {
        let head = index(&w[..k])?;
        let mut rest = split(&w[k..])?;
        rest.insert(0, head);
        Some(rest)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::hits;

    // BIP39 test vectors (all-zero and 0x7f... entropy): well known, empty wallets.
    const ZERO12: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
    const LEGAL12: &str = "legal winner thank year wave sausage worth useful legal winner thank yellow";

    fn conf(t: &str) -> Vec<(String, Confidence)> {
        hits(&SeedPhrases, t, Source::Text)
    }

    #[test]
    fn word_list_is_complete_and_sorted() {
        assert_eq!(WORDS.len(), 2048);
        assert!(WORDS.windows(2).all(|w| w[0] < w[1]));
        assert_eq!((WORDS[0], WORDS[2047]), ("abandon", "zoo"));
    }

    #[test]
    fn valid_phrases_are_ticked() {
        let zero24 = format!("{} art", "abandon ".repeat(23).trim_end());
        for t in [ZERO12, LEGAL12, &zero24] {
            assert_eq!(conf(&format!("my words: {t}.")), [(t.to_string(), Confidence::High)], "{t}");
        }
        // Numbered, on several lines, in capitals (OCR).
        let numbered: String =
            LEGAL12.split(' ').enumerate().map(|(i, w)| format!("{}. {}\n", i + 1, w.to_uppercase())).collect();
        assert_eq!(conf(&numbered)[0].1, Confidence::High);
        // "seed" and "phrase" are list words too: the phrase is still found whole.
        for t in [ZERO12, LEGAL12] {
            assert_eq!(conf(&format!("Rossi;Seed phrase;{t}")), [(t.to_string(), Confidence::High)], "{t}");
        }
        // OCR dropped some spaces.
        let glued = "legal winnerthank year wave sausageworth useful legal winner thankyellow";
        assert_eq!(conf(glued), [(glued.to_string(), Confidence::High)]);
        assert_eq!(split("staffacid").map(|v| v.len()), Some(2));
        assert_eq!(split("staffxyz"), None);
    }

    #[test]
    fn wrong_checksum_needs_a_label() {
        let bad = "legal winner thank year wave sausage worth useful legal winner thank thank";
        assert!(conf(bad).is_empty());
        assert_eq!(conf(&format!("Recovery phrase:\n{bad}")), [(bad.to_string(), Confidence::Low)]);
        // One misread word, labelled.
        let typo = "legal winner thank year wave sausage worht useful legal winner thank yellow";
        assert_eq!(conf(&format!("seed: {typo}")), [(typo.to_string(), Confidence::Low)]);
    }

    #[test]
    fn ordinary_text_is_not_a_phrase() {
        for t in [
            "The quick brown fox jumps over the lazy dog near the river bank today.",
            "Please review the attached budget and confirm the final price before the deadline next month.",
            "abandon ability able about above absent absorb abstract absurd abuse access",
        ] {
            assert!(conf(t).is_empty(), "{t}");
        }
    }
}
