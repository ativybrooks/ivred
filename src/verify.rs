//! Verification re-scan (docs/pdf-export.md, decision 5): before an export
//! is saved or a copy reaches the clipboard, the output itself is searched
//! for every ticked value. Anything still readable blocks it.
//!
//! - Text: the output text.
//! - Images: OCR of the output image (decoded from the encoded file, so the
//!   check sees exactly what is written).
//! - PDFs: the output's text layer, its streams (decompressed; page images
//!   are left to OCR) and the rest of the file, and OCR of every page
//!   rendered from the output.
//!
//! Values are compared after folding case, accents, spacing and separators,
//! and the characters OCR confuses (0/O, 1/l/I, 5/S, 8/B, 2/Z, rn/m), so a
//! reading that is slightly off still counts as readable.

use crate::document::{Document, UNREAD_RULE};
use crate::ocr::{OcrError, OcrPage, OcrText};
use crate::pdf::{self, PdfError};
use crate::raster::{PixelRect, Rgba};
use zeroize::Zeroizing;

/// Normalised values shorter than this are only matched as whole words
/// (a 4-digit PIN would otherwise be "found" inside every longer number).
pub const MIN_SUBSTRING_LEN: usize = 6;

/// A ticked value to look for.
pub struct Needle {
    /// Index of the item in `Document::items`.
    pub item: usize,
    value: Zeroizing<String>,
}

impl Needle {
    /// A value to look for, reported as `item`.
    pub fn new(item: usize, value: &str) -> Self {
        Self { item, value: normalize(value).0 }
    }
}

/// Where a value was found in the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoundIn {
    Text,
    TextLayer,
    FileData,
    Ocr,
}

impl FoundIn {
    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "in the text",
            Self::TextLayer => "in the PDF's text",
            Self::FileData => "in the file's data",
            Self::Ocr => "readable on the image",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// The ticked item whose value is still readable.
    pub item: usize,
    /// Page of the output it was found on (0 for images and text).
    pub page: usize,
    pub found_in: FoundIn,
    /// Where on the page (pixels of the analysis render) when known.
    pub rect: Option<PixelRect>,
}

/// The result of a check.
#[derive(Debug, Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    /// False when the output's images couldn't be read because no OCR
    /// language is installed: only text and file data were checked.
    pub ocr_checked: bool,
}

#[derive(Debug)]
pub enum VerifyError {
    Pdf(PdfError),
    Ocr(OcrError),
}

impl std::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pdf(e) => write!(f, "The export couldn't be checked: {e}"),
            Self::Ocr(e) => write!(f, "The export couldn't be checked: {e}"),
        }
    }
}

impl From<PdfError> for VerifyError {
    fn from(e: PdfError) -> Self {
        Self::Pdf(e)
    }
}

/// The values of every ticked detection (unread areas and hand-drawn boxes
/// have no known text and are covered by their boxes alone).
pub fn needles(doc: &Document) -> Vec<Needle> {
    let mut out: Vec<Needle> = Vec::new();
    for (i, item) in doc.items.iter().enumerate() {
        if !item.checked || item.m.rule_id == UNREAD_RULE {
            continue;
        }
        let mut text = doc.matched_str(item);
        if item.m.rule_id == "url" {
            text = url_specific_part(text);
        }
        let value = normalize(text).0;
        if value.is_empty() || out.iter().any(|n| n.value == value) {
            continue;
        }
        out.push(Needle { item: i, value });
    }
    out
}

/// A URL without its scheme and "www", which every other link shares
/// (a URL cut short by OCR to "http://www" must not match all of them).
fn url_specific_part(url: &str) -> &str {
    let lower = url.to_ascii_lowercase();
    let mut from = ["https://", "http://", "ftp://"].iter().find(|p| lower.starts_with(*p)).map_or(0, |p| p.len());
    if lower[from..].starts_with("www") {
        from += 3;
    }
    &url[from..]
}

/// `s` folded for comparison, plus, per byte of the result, the byte range
/// of `s` it came from.
fn normalize(s: &str) -> (Zeroizing<String>, Vec<std::ops::Range<usize>>) {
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

/// Byte ranges of `text` where `needle` is found.
fn find(text: &str, needle: &Needle) -> Vec<std::ops::Range<usize>> {
    let (hay, map) = normalize(text);
    let n = &needle.value;
    let mut out = Vec::new();
    if n.len() >= MIN_SUBSTRING_LEN {
        let mut from = 0;
        while let Some(i) = hay[from..].find(n.as_str()) {
            let (a, b) = (from + i, from + i + n.len());
            out.push(map[a].start..map[b - 1].end);
            from = a + hay[a..].chars().next().map_or(1, char::len_utf8);
        }
    } else {
        // Short values: whole words only.
        let mut start = 0;
        for word in text.split(char::is_whitespace) {
            if *normalize(word).0 == **n {
                out.push(start..start + word.len());
            }
            start += word.len() + text[start + word.len()..].chars().next().map_or(0, char::len_utf8);
        }
    }
    out
}

/// Findings of `needles` in plain `text` (no position known).
fn search(text: &str, needles: &[Needle], page: usize, found_in: FoundIn, out: &mut Vec<Finding>) {
    for n in needles {
        if !find(text, n).is_empty() {
            push(out, Finding { item: n.item, page, found_in, rect: None });
        }
    }
}

/// Findings in an OCR reading, each with its box.
fn search_ocr(page_ocr: &OcrPage, needles: &[Needle], page: usize, out: &mut Vec<Finding>) {
    let texts = std::iter::once(&page_ocr.lines).chain(&page_ocr.passes).map(|l| OcrText::new(l));
    for t in texts {
        for n in needles {
            for r in find(&t.text, n) {
                let rect = t.boxes_for(&r).into_iter().reduce(|a, b| a.union(&b));
                push(out, Finding { item: n.item, page, found_in: FoundIn::Ocr, rect });
            }
        }
    }
}

/// One finding per item, page and place.
fn push(out: &mut Vec<Finding>, f: Finding) {
    if !out.iter().any(|o| o.item == f.item && o.page == f.page && o.found_in == f.found_in) {
        out.push(f);
    }
}

pub fn check_text(output: &str, needles: &[Needle]) -> Vec<Finding> {
    let mut out = Vec::new();
    search(output, needles, 0, FoundIn::Text, &mut out);
    out
}

/// `ocr` reads the image (the platform OCR in the app). Without an OCR
/// language nothing can be checked, and the report says so.
pub fn check_image(
    output: &Rgba,
    needles: &[Needle],
    ocr: impl Fn(&Rgba) -> Result<OcrPage, OcrError>,
) -> Result<Report, VerifyError> {
    let mut report = Report { findings: Vec::new(), ocr_checked: true };
    if needles.is_empty() {
        return Ok(report);
    }
    match ocr(output) {
        Ok(page) => search_ocr(&page, needles, 0, &mut report.findings),
        Err(OcrError::NoLanguage) => report.ocr_checked = false,
        Err(e) => return Err(VerifyError::Ocr(e)),
    }
    Ok(report)
}

/// Checks a PDF written by [`crate::flatten`]. `progress` gets the number of
/// pages checked.
pub fn check_pdf(
    output: &[u8],
    needles: &[Needle],
    ocr: impl Fn(&Rgba) -> Result<OcrPage, OcrError>,
    mut progress: impl FnMut(usize),
) -> Result<Report, VerifyError> {
    let mut report = Report { findings: Vec::new(), ocr_checked: true };
    if needles.is_empty() {
        return Ok(report);
    }
    // The file's own bytes and decompressed streams, page images excepted.
    for data in file_data(output) {
        search(&data, needles, 0, FoundIn::FileData, &mut report.findings);
    }
    let pages = pdf::page_count(output)?;
    for i in 0..pages {
        let layer = pdf::page_text(output, i)?;
        search(&layer.text, needles, i, FoundIn::TextLayer, &mut report.findings);
        if report.ocr_checked {
            let image = pdf::render_page(output, i, crate::analyse::ANALYSIS_DPI)?;
            match ocr(&image) {
                Ok(reading) => search_ocr(&reading, needles, i, &mut report.findings),
                Err(OcrError::NoLanguage) => report.ocr_checked = false,
                Err(e) => return Err(VerifyError::Ocr(e)),
            }
        }
        progress(i + 1);
    }
    Ok(report)
}

/// The file as text (Latin-1, so every byte is kept), with each stream
/// replaced by its decompressed contents; image streams are left out (their
/// pixels are checked by OCR).
fn file_data(bytes: &[u8]) -> Vec<Zeroizing<String>> {
    let latin1 = |b: &[u8]| Zeroizing::new(b.iter().map(|&c| c as char).collect::<String>());
    let mut out = Vec::new();
    let mut rest = bytes;
    let mut outside = Vec::new();
    while let Some(start) = find_bytes(rest, b"stream") {
        // The stream's dictionary: from the object's start to "stream".
        let dict = &rest[rfind_bytes(&rest[..start], b" obj").unwrap_or(0)..start];
        let mut body = start + b"stream".len();
        body += rest[body..].iter().take_while(|c| matches!(c, b'\r' | b'\n')).count();
        let Some(len) = find_bytes(&rest[body..], b"endstream") else { break };
        outside.extend_from_slice(&rest[..start]);
        let data = &rest[body..body + len];
        let image = find_bytes(dict, b"/Image").is_some();
        if !image {
            match miniz_oxide::inflate::decompress_to_vec_zlib(data) {
                Ok(plain) => out.push(latin1(&Zeroizing::new(plain))),
                Err(_) => out.push(latin1(data)),
            }
        }
        rest = &rest[body + len + b"endstream".len()..];
    }
    outside.extend_from_slice(rest);
    out.push(latin1(&Zeroizing::new(outside)));
    out
}

fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn rfind_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).rposition(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn needle(s: &str) -> Needle {
        Needle::new(0, s)
    }

    #[test]
    fn values_are_found_despite_spacing_case_and_ocr_confusions() {
        let n = needle("IT60 X054 2811 1010 0000 0123 456");
        assert!(!find("iban: it60x0542811101000000123456", &n).is_empty());
        assert!(!find("IT6O XO54 28ll 1O1O OOOO O123 456", &n).is_empty(), "O for 0, l for 1");
        let mail = needle("mario.rossi@example.com");
        assert!(!find("write to MARI0 ROSSI@EXAMPLE.C0M today", &mail).is_empty());
        assert!(!find("rnario.rossi@exarnple.com", &mail).is_empty(), "rn read for m");
        assert!(find("mario.bianchi@example.com", &mail).is_empty());
        // Accents and UTF-16 NULs fold away.
        assert!(!find("Città", &needle("citta")).is_empty());
        let utf16: String = "hunter2".chars().flat_map(|c| [c, char::from(0)]).collect();
        assert!(!find(&utf16, &needle("hunter2")).is_empty());
    }

    #[test]
    fn urls_are_searched_without_scheme_and_www() {
        assert_eq!(url_specific_part("HTTP://www.casalodi.com/"), ".casalodi.com/");
        assert_eq!(url_specific_part("http://www"), "");
        assert_eq!(url_specific_part("casalodi.com/x"), "casalodi.com/x");
        // A truncated "http://www" from one link must not match another.
        let n = Needle::new(0, url_specific_part("http://www"));
        assert!(n.value.is_empty());
    }

    #[test]
    fn found_ranges_point_at_the_original_text() {
        let text = "pin 4821, code 48 21 99, iban IT60X0542811101000000123456 ok";
        let r = find(text, &needle("IT60 X054 2811 1010 0000 0123 456"));
        assert_eq!(r.len(), 1);
        assert_eq!(&text[r[0].clone()], "IT60X0542811101000000123456");
    }

    #[test]
    fn short_values_match_whole_words_only() {
        let pin = needle("4821");
        assert_eq!(find("pin 4821, total 148213", &pin).len(), 1, "inside a longer number doesn't count");
        assert!(find("total 148213", &pin).is_empty());
        assert_eq!(find("4821\n4821", &pin).len(), 2);
    }

    #[test]
    fn redacted_text_passes_and_leftovers_are_reported() {
        let ns = [needle("hunter2secret"), needle("lia.ferri@example.org")];
        assert!(check_text("password: █████████████\nmail: █████████████████████", &ns).is_empty());
        let f = check_text("password: █████████████\nmail: lia.ferri@example.org", &ns);
        assert_eq!(f, [Finding { item: 0, page: 0, found_in: FoundIn::Text, rect: None }]);
    }

    #[test]
    fn file_data_skips_image_streams_and_inflates_the_rest() {
        let flate = miniz_oxide::deflate::compress_to_vec_zlib(b"BT (hunter2secret) Tj ET", 6);
        let mut pdf = b"%PDF-1.7\n1 0 obj << /Length 9 >>\nstream\n".to_vec();
        pdf.extend_from_slice(&flate);
        pdf.extend_from_slice(
            b"\nendstream\n2 0 obj << /Type /XObject /Subtype /Image >>\nstream\nhunter2image\nendstream\n",
        );
        pdf.extend_from_slice(b"3 0 obj << /Title (lia.ferri@example.org) >>\n%%EOF");
        let data: Vec<String> = file_data(&pdf).iter().map(|s| s.to_string()).collect();
        let all = data.join("\n");
        assert!(all.contains("hunter2secret"), "inflated content stream");
        assert!(all.contains("lia.ferri@example.org"), "bytes outside streams");
        assert!(!all.contains("hunter2image"), "image data is left to OCR");
    }
}
