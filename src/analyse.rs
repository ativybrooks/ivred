//! Page analysis for PDFs, shared by the app (on a worker thread) and the
//! harness batch mode: render each page, read its text layer, and OCR the
//! rendered image when the text layer doesn't account for everything on it.

use crate::ocr::{self, OcrError, OcrPage};
use crate::pdf::{self, PageScan, PdfError};

/// Resolution pages are analysed and shown at. 200 dpi makes 10 pt text
/// about 28 px tall, comfortable for OCR, and an A4 page 1654 x 2339 px.
pub const ANALYSIS_DPI: f32 = 200.0;

/// One analysed page, or why it could not be read.
pub type PageResult = Result<(PageScan, Result<OcrPage, OcrError>), String>;

/// Analyses every page in order, calling `each` as soon as a page is done.
/// Stops early when `each` returns false (the document was closed).
pub fn pdf_pages(bytes: &[u8], mut each: impl FnMut(usize, PageResult) -> bool) -> Result<(), PdfError> {
    pdf::scan_pages(bytes, ANALYSIS_DPI, |i, scan| {
        let result = scan.map_err(|e| e.to_string()).map(|s| {
            let ocr = if needs_ocr(&s) { crate::platform::ocr(&s.image) } else { Ok(not_needed()) };
            (s, ocr)
        });
        each(i, result)
    })
}

/// OCR is needed unless the text layer accounts for everything visible: the
/// page has no images, every glyph has a Unicode mapping, and no text-like
/// ink lies outside the text layer's characters (text drawn as shapes,
/// stamps, signatures). Skipping it makes text pages several times faster.
pub fn needs_ocr(scan: &PageScan) -> bool {
    if scan.images > 0 || scan.unmapped > 0 {
        return true;
    }
    let known: Vec<_> = scan.chars.iter().map(|(_, r)| *r).collect();
    !ocr::unread_regions(&scan.image, &known).is_empty()
}

/// The OCR result for a page whose text layer covers everything.
fn not_needed() -> OcrPage {
    OcrPage { language: String::new(), lines: Vec::new(), passes: Vec::new(), unread: Vec::new() }
}
