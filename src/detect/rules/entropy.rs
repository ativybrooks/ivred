//! Random-looking strings that may be secrets (tokens, keys, passwords)
//! without a known prefix. Always low confidence: shown for review,
//! unchecked by default. Anything a specific rule finds wins (overlap
//! resolution drops a low-confidence match inside a high-confidence one).
//!
//! A candidate is a run of `A-Z a-z 0-9 + / _ -` (plus base64 `=`
//! padding) that is:
//! - at least [`MIN_LEN`] characters, or [`MIN_LEN_LABELLED`] right after a
//!   key, secret, token, password, auth... label;
//! - made of at least three character classes (lower, upper, digit,
//!   symbol), or two for long ones (hex keys);
//! - random: high Shannon entropy for its length, and not mostly made of
//!   pronounceable word pieces (`parseHttpRequestHeader`, `user_account_id`).
//!
//! In OCR text only labelled values are flagged: on dense or small print
//! OCR returns whole lines as one word with misread letters
//! (`Totalnumberofpagesincludingthispage`, `CBfATIVfWPC7DOCCMfNr`), which
//! read as random. Without that, 1 in 9 real scanned forms got a flag.
//!
//! Not flagged: file paths, URLs (except the value of a `token=`/`key=`
//! style query parameter), UUIDs, hex hashes next to sha/md5/commit/
//! checksum/digest/hash, `data:` URIs and base64 blobs over
//! [`MAX_LEN`] characters (embedded images and fonts).

use crate::detect::{Confidence, Finding, Rule, Source};

pub const MIN_LEN: usize = 20;
pub const MIN_LEN_LABELLED: usize = 16;
pub const MAX_LEN: usize = 100;

/// Words before a value that make it likely a secret.
const LABELS: [&str; 14] = [
    "key",
    "secret",
    "token",
    "password",
    "passwd",
    "pwd",
    "pass",
    "auth",
    "bearer",
    "credential",
    "apikey",
    "signature",
    "sig",
    "private",
];
/// Words that mark a hex string as a non-secret digest.
const HASH_WORDS: [&str; 7] = ["sha", "md5", "commit", "checksum", "digest", "hash", "crc"];

pub struct HighEntropy;

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '_' | '-')
}

impl Rule for HighEntropy {
    fn id(&self) -> &'static str {
        "entropy"
    }

    fn label(&self) -> &'static str {
        "Random-looking strings"
    }

    fn find(&self, text: &str, source: Source) -> Vec<Finding> {
        let mut out = Vec::new();
        let mut i = 0;
        let bytes = text.as_bytes();
        while i < bytes.len() {
            if !token_char(bytes[i] as char) {
                i += 1;
                continue;
            }
            let start = i;
            while i < bytes.len() && token_char(bytes[i] as char) {
                i += 1;
            }
            // Base64 padding: up to two "=" ending the token (not "key=value").
            let pad = bytes[i..].iter().take(2).take_while(|&&b| b == b'=').count();
            if !bytes.get(i + pad).is_some_and(|&b| token_char(b as char)) {
                i += pad;
            }
            // Trailing "-" or "_" and "=" padding inside sentences are kept;
            // leading separators are not part of a value.
            let s = start + text[start..i].len() - text[start..i].trim_start_matches(['-', '_', '/']).len();
            let e = s + text[s..i].trim_end_matches(['-', '_', '/', '.']).len();
            if e > s && is_secret_like(text, s, e, source) {
                out.push(Finding::new(s..e, Confidence::Low).kind("Random-looking string"));
            }
        }
        out
    }
}

fn is_secret_like(text: &str, s: usize, e: usize, source: Source) -> bool {
    let tok = &text[s..e];
    let n = tok.len();
    let labelled = after_label(&text[..s]);
    if source == Source::Ocr && !labelled {
        return false;
    }
    if n < if labelled { MIN_LEN_LABELLED } else { MIN_LEN } || n > MAX_LEN {
        return false;
    }
    let word = enclosing_word(text, s, e);
    if in_url(word) && !labelled {
        return false;
    }
    if word.starts_with("data:") || text[..s].ends_with("base64,") {
        return false;
    }
    if is_uuid(tok) || is_path(tok) {
        return false;
    }
    let classes = classes(tok);
    let hex = tok.bytes().all(|b| b.is_ascii_hexdigit());
    if hex && near_hash_word(&text[..s]) {
        return false;
    }
    // "sha512-<base64>" (package-lock integrity) and the like.
    let lower = tok.to_ascii_lowercase();
    if HASH_WORDS.iter().any(|w| lower.starts_with(w)) {
        return false;
    }
    let needed = if hex || labelled || n >= 32 { 2 } else { 3 };
    if classes < needed {
        return false;
    }
    entropy(tok) >= min_entropy(n, hex) && !wordy(tok)
}

/// Bits per character a random string of this length typically exceeds.
fn min_entropy(n: usize, hex: bool) -> f64 {
    if hex {
        // 16 symbols at most: 4 bits; short hex strings have fewer distinct.
        (0.75 * (n as f64).log2()).min(3.0)
    } else {
        (0.8 * (n as f64).log2()).min(4.0)
    }
}

fn entropy(s: &str) -> f64 {
    let mut counts = [0u32; 128];
    for b in s.bytes() {
        counts[(b & 0x7f) as usize] += 1;
    }
    let n = s.len() as f64;
    counts.iter().filter(|&&c| c > 0).map(|&c| c as f64 / n).map(|p| -p * p.log2()).sum()
}

fn classes(s: &str) -> usize {
    let has = |f: fn(&u8) -> bool| s.bytes().any(|b| f(&b)) as usize;
    has(u8::is_ascii_lowercase)
        + has(u8::is_ascii_uppercase)
        + has(u8::is_ascii_digit)
        + has(|b| !b.is_ascii_alphanumeric())
}

/// Mostly made of word-like pieces: split at lower-to-upper case changes,
/// digits and symbols, the pieces that look like words cover at least 70%
/// of the letters. Identifiers and concatenated words pass this, random
/// strings don't.
fn wordy(s: &str) -> bool {
    let mut pieces: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev: Option<char> = None;
    for c in s.chars() {
        let split = prev.is_some_and(|p| {
            !c.is_ascii_alphabetic() || !p.is_ascii_alphabetic() || (p.is_ascii_lowercase() && c.is_ascii_uppercase())
        });
        if split && !cur.is_empty() {
            pieces.push(std::mem::take(&mut cur));
        }
        if c.is_ascii_alphabetic() {
            cur.push(c);
        }
        prev = Some(c);
    }
    pieces.push(cur);
    let letters: usize = s.bytes().filter(u8::is_ascii_alphabetic).count();
    if letters == 0 {
        return false;
    }
    let word_letters: usize = pieces.iter().filter(|p| looks_like_word(p)).map(String::len).sum();
    word_letters * 10 >= letters * 7
}

/// A piece of at least three letters, written as a word is (lower case,
/// Capitalised or ALL CAPS), with a word's share of vowels and no more than
/// three consonants in a row.
fn looks_like_word(p: &str) -> bool {
    if p.len() < 3 {
        return false;
    }
    let rest_lower = p[1..].bytes().all(|b| b.is_ascii_lowercase());
    let all_upper = p.bytes().all(|b| b.is_ascii_uppercase());
    if !rest_lower && !all_upper {
        return false;
    }
    let vowel = |c: u8| b"aeiou".contains(&c.to_ascii_lowercase());
    let vowels = p.bytes().filter(|&c| vowel(c)).count();
    let (mut run, mut longest) = (0, 0);
    for c in p.bytes() {
        run = if vowel(c) { 0 } else { run + 1 };
        longest = longest.max(run);
    }
    vowels * 4 >= p.len() && vowels * 10 <= p.len() * 7 && longest <= 3
}

/// The value follows a label such as `api_key = "`, `Authorization: Bearer `
/// or `client-secret:`, or one of the last four words before it is one
/// ("the new key for Acme is ...").
fn after_label(before: &str) -> bool {
    let tail: String = before.chars().rev().take(60).collect::<Vec<_>>().into_iter().rev().collect();
    if !tail.ends_with(|c: char| c.is_whitespace() || matches!(c, ':' | '=' | '"' | '\'' | '`')) {
        return false; // the value isn't separated from what precedes it
    }
    let words: Vec<String> = tail
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    words
        .iter()
        .rev()
        .take(4)
        .any(|w| LABELS.iter().any(|l| w.ends_with(l) || w.split(['_', '-', '.']).any(|p| p == *l)))
}

/// The whitespace-delimited word around `s..e`.
fn enclosing_word(text: &str, s: usize, e: usize) -> &str {
    let a = text[..s].rfind(char::is_whitespace).map_or(0, |i| i + 1);
    let b = text[e..].find(char::is_whitespace).map_or(text.len(), |i| e + i);
    &text[a..b]
}

fn in_url(word: &str) -> bool {
    let w = word.trim_start_matches(['"', '\'', '(', '<', '[']).to_ascii_lowercase();
    w.contains("://") || w.starts_with("www.")
}

fn is_uuid(t: &str) -> bool {
    let parts: Vec<&str> = t.split('-').collect();
    parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12]) && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// `a/b/c` whose segments read as names (short, or word-like).
fn is_path(t: &str) -> bool {
    let segs: Vec<&str> = t.split('/').filter(|s| !s.is_empty()).collect();
    !t.contains('+') && segs.len() >= 2 && segs.iter().all(|s| s.len() <= 8 || wordy(s))
}

fn near_hash_word(before: &str) -> bool {
    let tail: String = before.chars().rev().take(30).collect::<Vec<_>>().into_iter().rev().collect();
    let tail = tail.to_ascii_lowercase();
    HASH_WORDS.iter().any(|w| tail.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::rules::test_util::strs;

    fn found(t: &str) -> Vec<String> {
        strs(&HighEntropy, t)
    }

    #[test]
    fn random_tokens_are_flagged_low_confidence() {
        let t = "client_secret: Xq7vL2pT9mRk4sWzA1bN8cYd\nfoo 9fKq2LmZp7Rt4XwV8sNb3Gh6 bar";
        assert_eq!(found(t), ["Xq7vL2pT9mRk4sWzA1bN8cYd", "9fKq2LmZp7Rt4XwV8sNb3Gh6"]);
        let f = HighEntropy.find(t, Source::Text);
        assert!(f.iter().all(|f| f.confidence == Confidence::Low));
        // Base64 with symbols, and a long hex key.
        assert_eq!(found("value Zm9vYmFyLzEyMzQ1Njc4OTA+Pz8/YWJj end"), ["Zm9vYmFyLzEyMzQ1Njc4OTA+Pz8/YWJj"]);
        assert_eq!(found("AES key 8f3a9c1e7b2d4f6a0c5e9b1d3f7a2c4e"), ["8f3a9c1e7b2d4f6a0c5e9b1d3f7a2c4e"]);
    }

    #[test]
    fn ocr_text_needs_a_label() {
        let hit = |t: &str| HighEntropy.find(t, Source::Ocr).len();
        assert_eq!(hit("CBfATIVfWPC7DOCCMfNr Totalnumberofpagesincludingthispage"), 0);
        assert_eq!(hit("foo 9fKq2LmZp7Rt4XwV8sNb3Gh6 bar"), 0);
        assert_eq!(hit("API_KEY=9fKq2LmZp7Rt4XwV8sNb3Gh6"), 1);
        assert_eq!(hit("client secret: 9fKq2LmZp7Rt4XwV8sNb3Gh6"), 1);
    }

    #[test]
    fn labels_lower_the_length_needed() {
        assert_eq!(found("api_key=Kp9xL2vQ7mZt4RwB"), ["Kp9xL2vQ7mZt4RwB"]);
        assert_eq!(found("Authorization: Bearer Kp9xL2vQ7mZt4RwB"), ["Kp9xL2vQ7mZt4RwB"]);
        assert!(found("reference Kp9xL2vQ7mZt4RwB").is_empty(), "16 chars without a label");
    }

    #[test]
    fn identifiers_words_and_paths_are_not_flagged() {
        for t in [
            "call parseHttpRequestHeaderValue2 now",
            "the user_account_settings_page_v2 table",
            "see C:/Users/someone/Documents/Projects/report_final.pdf",
            "src/detect/rules/entropy_detector_v2.rs",
            "International-Business-Machines-2024",
            "Supercalifragilisticexpialidocious",
            "ORDER-2024-11-0000123-ITALY-MILANO",
        ] {
            assert!(found(t).is_empty(), "{t}: {:?}", found(t));
        }
    }

    #[test]
    fn urls_uuids_hashes_and_blobs_are_not_flagged() {
        for t in [
            "https://example.com/assets/Xq7vL2pT9mRk4sWzA1bN8cYd/logo.png",
            "www.example.org/a/9fKq2LmZp7Rt4XwV8sNb3Gh6",
            "id 123e4567-e89b-12d3-a456-426614174000",
            "commit 9fceb02d0ae598e95dc970b74767f19372d61af8",
            "sha256: e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "img src=\"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==\"",
        ] {
            assert!(found(t).is_empty(), "{t}: {:?}", found(t));
        }
        // ...but a token in a URL's query is.
        assert_eq!(found("https://api.example.com/v1?access_token=Xq7vL2pT9mRk4sWzA1bN"), ["Xq7vL2pT9mRk4sWzA1bN"]);
    }
}
