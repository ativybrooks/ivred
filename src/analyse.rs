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
            let ocr = if !needs_ocr(&s) {
                Ok(not_needed())
            } else if crops_cover_page(&s) {
                // A scanned page: the OCR of the scan itself is the page's
                // OCR, so a failure there fails the page.
                with_crops(not_needed(), &s, true)
            } else {
                crate::platform::ocr(&s.image).and_then(|p| with_crops(p, &s, false))
            };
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

/// Whether `page` is the result for a page that wasn't OCR'd because its
/// text layer accounts for everything drawn on it. (A real OCR result always
/// names its language.)
pub fn ocr_was_not_needed(page: &OcrPage) -> bool {
    page.language.is_empty() && page.lines.is_empty() && page.passes.is_empty()
}

/// Adds the OCR of each embedded image, run on its own crop (its own
/// background and text size, as for a standalone image), to the page's OCR
/// as extra readings; unread areas inside images come from the crops. With
/// `required`, a crop OCR failure fails the page; otherwise the page's own
/// OCR already covered that image.
fn with_crops(mut page: OcrPage, scan: &PageScan, required: bool) -> Result<OcrPage, OcrError> {
    use crate::ocr::{OcrWord, covers};
    use crate::raster::PixelRect;
    for c in &scan.crops {
        let found = match crate::platform::ocr(&c.image) {
            Ok(f) => f,
            Err(e) if required => return Err(e),
            Err(_) => continue,
        };
        if page.language.is_empty() {
            page.language = found.language.clone();
        }
        let map = |r: &PixelRect| PixelRect::new(c.region.x + r.x, c.region.y + r.y, r.w, r.h);
        let lines = |ls: Vec<Vec<OcrWord>>| -> Vec<Vec<OcrWord>> {
            ls.into_iter()
                .map(|l| l.into_iter().map(|w| OcrWord { rect: map(&w.rect), text: w.text }).collect())
                .collect()
        };
        page.unread.retain(|u| !covers(&c.region, u));
        page.unread.extend(found.unread.iter().map(map));
        page.passes.push(lines(found.lines));
        page.passes.extend(found.passes.into_iter().map(lines));
    }
    Ok(page)
}

/// The page's images cover at least 90% of it (a scanned page).
fn crops_cover_page(scan: &PageScan) -> bool {
    let page = scan.image.width as f32 * scan.image.height as f32;
    let covered: f32 = scan.crops.iter().map(|c| c.region.w * c.region.h).sum();
    !scan.crops.is_empty() && covered >= 0.9 * page
}
