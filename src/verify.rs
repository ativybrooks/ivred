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
use crate::fold::normalize;
use crate::ocr::{OcrError, OcrPage, OcrText, Passes};
use crate::pdf::{self, PdfError};
use crate::raster::{PixelRect, Rgba};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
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
    /// Where in the output a value was found, for people: `output` is
    /// "exported" or "copied", `pdf` whether the output is a PDF.
    pub fn describe(self, output: &str, pdf: bool, page: usize) -> String {
        let page = page + 1;
        match self {
            Self::Text => format!("still found in the {output} text"),
            Self::TextLayer => format!("still found in the text of page {page} of the {output} PDF"),
            Self::FileData => format!("still found in the {output} PDF's data"),
            Self::Ocr if pdf => format!("still found on page {page} of the {output} PDF"),
            Self::Ocr => format!("still found in the {output} image"),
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

/// Most OCR engines a PDF check runs at once. Measured on a 20-page scan
/// (12 logical CPUs): 91 s on 1 thread, 35 s on 4, 28 s on 6, 25 s on 8.
/// Past 6 the gain is small while memory keeps growing (every engine holds
/// upscaled copies of its page).
const MAX_OCR_THREADS: usize = 6;

/// How many pages are OCR'd at once: half the logical CPUs (the rest keep
/// the window and other programs responsive), at most [`MAX_OCR_THREADS`].
pub fn ocr_threads() -> usize {
    (std::thread::available_parallelism().map_or(2, |n| n.get()) / 2).clamp(1, MAX_OCR_THREADS)
}

/// Checks a PDF written by [`crate::flatten`]. `passes[i]` is how page `i`
/// is OCR'd (see [`Document::check_passes`]); `ocr` must be callable from
/// several threads, since up to `threads` pages are OCR'd at once. Pages are
/// rendered one at a time on the calling thread, so at most `threads + 1`
/// page images exist at once. `progress` gets the number of pages checked.
pub fn check_pdf(
    output: &[u8],
    needles: &[Needle],
    passes: &[Passes],
    threads: usize,
    ocr: impl Fn(&Rgba, Passes) -> Result<OcrPage, OcrError> + Sync,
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
    let stop = AtomicBool::new(false);
    let mut failure = None;
    let mut done = 0;
    // Rendezvous: a page is rendered only when a worker is free for it.
    let (jobs, queue) = mpsc::sync_channel::<(usize, Rgba, Passes)>(0);
    let queue = Mutex::new(queue);
    let (results, readings) = mpsc::channel();
    std::thread::scope(|s| -> Result<(), VerifyError> {
        for _ in 0..threads.max(1) {
            let (queue, results, stop, ocr) = (&queue, results.clone(), &stop, &ocr);
            s.spawn(move || {
                loop {
                    let job = queue.lock().map_or(None, |q| q.recv().ok());
                    let Some((i, image, p)) = job else { break };
                    if stop.load(Ordering::Relaxed) {
                        continue; // drain without reading
                    }
                    let reading = ocr(&image, p);
                    drop(image);
                    if results.send((i, reading)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(results);
        let mut handle = |(i, reading): (usize, Result<OcrPage, OcrError>), report: &mut Report| {
            match reading {
                Ok(r) => search_ocr(&r, needles, i, &mut report.findings),
                Err(OcrError::NoLanguage) => report.ocr_checked = false,
                Err(e) => {
                    failure.get_or_insert(VerifyError::Ocr(e));
                    stop.store(true, Ordering::Relaxed);
                }
            }
            done += 1;
            progress(done);
        };
        let mut sent = 0;
        for i in 0..pages {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let layer = pdf::page_text(output, i)?;
            search(&layer.text, needles, i, FoundIn::TextLayer, &mut report.findings);
            drop(layer);
            while let Ok(r) = readings.try_recv() {
                handle(r, &mut report);
            }
            if !report.ocr_checked {
                handle((i, Err(OcrError::NoLanguage)), &mut report);
                continue;
            }
            let image = pdf::render_page(output, i, crate::analyse::ANALYSIS_DPI)?;
            let p = passes.get(i).copied().unwrap_or(Passes::Full);
            if jobs.send((i, image, p)).is_err() {
                break;
            }
            sent += 1;
        }
        drop(jobs);
        for r in readings.iter().take(sent) {
            handle(r, &mut report);
        }
        Ok(())
    })?;
    if let Some(e) = failure {
        return Err(e);
    }
    report.findings.sort_by_key(|f| f.page);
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
        // Image data is left to OCR. Embedded font programs hold glyph
        // shapes, not text: folded, their binary data can "contain" a short
        // value by chance.
        let image = find_bytes(dict, b"/Image").is_some();
        let font = [b"/Length1".as_slice(), b"Type1C", b"CIDFontType0C", b"/OpenType"]
            .iter()
            .any(|k| find_bytes(dict, k).is_some());
        if !image && !font {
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
        assert_eq!(f[0].found_in.describe("exported", false, 0), "still found in the exported text");
        assert_eq!(FoundIn::Ocr.describe("exported", true, 2), "still found on page 3 of the exported PDF");
        assert_eq!(FoundIn::Ocr.describe("copied", false, 0), "still found in the copied image");
    }

    #[test]
    fn file_data_skips_image_and_font_streams_and_inflates_the_rest() {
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
        assert!(!all.contains("hunter2glyph"), "font programs are skipped");
    }
}
