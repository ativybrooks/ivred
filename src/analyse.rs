//! Page analysis for PDFs, shared by the app (on a worker thread) and the
//! harness batch mode: render each page, read its text layer, and OCR the
//! rendered image.

use crate::ocr::{OcrError, OcrPage};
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
            let ocr = crate::platform::ocr(&s.image);
            (s, ocr)
        });
        each(i, result)
    })
}
