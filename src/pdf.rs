//! PDF reading through PDFium (`pdfium.dll`, loaded at runtime).
//!
//! The DLL ships next to `ivred.exe`. It is loaded only by full path and only
//! after its SHA-256 matches the pinned build fetched by
//! `tools/fetch_pdfium.ps1`, so Windows never searches other folders for it
//! and a different or modified `pdfium.dll` is refused.
//!
//! Documents are opened from memory: PDFium never touches the file system.
//! Each function opens the document again. PDFium parses lazily, so that is
//! cheap, and no PDFium state is kept between calls.
//!
//! PDFium's own internal buffers cannot be wiped; every copy ivred makes
//! (text, rendered pixels) is held in zeroizing buffers.

use crate::raster::{PixelRect, Rgba};
use pdfium_render::prelude::*;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use zeroize::Zeroizing;

/// The PDFium build ivred is tested with (bblanchon/pdfium-binaries).
pub const PDFIUM_VERSION: &str = "chromium/8125";
/// SHA-256 of that build's `bin/pdfium.dll`.
pub const PDFIUM_SHA256: &str = "4b0dec92555d69437bef0df37be630181ab3e83a6823ca264ede355a4f2ef994";
pub const PDFIUM_DLL: &str = "pdfium.dll";
/// Largest PDF ivred opens.
pub const MAX_PDF_BYTES: u64 = 200 * 1024 * 1024;
/// Largest rendered page side, in pixels (memory guard for huge pages).
const MAX_RENDER_SIDE: f32 = 12_000.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfError {
    /// pdfium.dll is missing, the wrong build, or failed to load.
    Unavailable(String),
    /// Password-protected PDFs are not supported.
    Encrypted,
    Invalid(String),
}

impl std::fmt::Display for PdfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(why) => write!(f, "PDF support is unavailable: {why}"),
            Self::Encrypted => f.write_str("This PDF is password-protected. Remove the password first, then open it."),
            Self::Invalid(why) => write!(f, "Cannot read this PDF: {why}"),
        }
    }
}

impl std::error::Error for PdfError {}

static PDFIUM: OnceLock<Result<Pdfium, PdfError>> = OnceLock::new();

/// Where `pdfium.dll` is looked for: next to the exe; in development and
/// harness builds also the copy fetched into `vendor/`.
fn default_locations() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        paths.push(dir.join(PDFIUM_DLL));
    }
    #[cfg(any(debug_assertions, feature = "harness"))]
    paths.push(vendored_dll());
    paths
}

/// `vendor/pdfium/bin/pdfium.dll` in the source tree (see `tools/fetch_pdfium.ps1`).
pub fn vendored_dll() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor").join("pdfium").join("bin").join(PDFIUM_DLL)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// What the user is told when PDF support is off; the rest of ivred keeps working.
const STILL_WORKS: &str = "Images and text files still work.";

fn missing() -> PdfError {
    PdfError::Unavailable(format!("{PDFIUM_DLL} was not found next to ivred.exe. {STILL_WORKS}"))
}

/// Checks that `path` is the pinned PDFium build.
pub fn check_dll(path: &Path) -> Result<(), PdfError> {
    let bytes = std::fs::read(path).map_err(|_| missing())?;
    if sha256_hex(&bytes) != PDFIUM_SHA256 {
        return Err(PdfError::Unavailable(format!(
            "{PDFIUM_DLL} is not the PDFium build this ivred was tested with ({PDFIUM_VERSION}), so it was not loaded. Reinstall ivred from its release zip. {STILL_WORKS}"
        )));
    }
    Ok(())
}

/// Finds the DLL, checks its SHA-256, then binds to it by full path.
fn load(path: Option<&Path>) -> Result<Pdfium, PdfError> {
    let path = match path {
        Some(p) => p.to_path_buf(),
        None => default_locations().into_iter().find(|p| p.is_file()).ok_or_else(missing)?,
    };
    if !path.is_file() {
        return Err(missing());
    }
    check_dll(&path)?;
    let bindings = Pdfium::bind_to_library(&path)
        .map_err(|e| PdfError::Unavailable(format!("{PDFIUM_DLL} could not be loaded ({e}). {STILL_WORKS}")))?;
    Ok(Pdfium::new(bindings))
}

/// Loads PDFium once, lazily: the PDF functions call this on first use, so
/// ivred starts (and handles images and text) even when PDFium is missing or
/// refused. The outcome is kept for the session. `path` overrides the
/// default locations (tests); it only has an effect on the first call.
pub fn init(path: Option<&Path>) -> Result<(), PdfError> {
    PDFIUM.get_or_init(|| load(path)).as_ref().map(|_| ()).map_err(Clone::clone)
}

/// Whether PDFium has been loaded: `None` before the first PDF is opened.
pub fn loaded() -> Option<Result<(), PdfError>> {
    PDFIUM.get().map(|r| r.as_ref().map(|_| ()).map_err(Clone::clone))
}

fn pdfium() -> Result<&'static Pdfium, PdfError> {
    init(None)?;
    PDFIUM.get().expect("initialised above").as_ref().map_err(Clone::clone)
}

fn open<'a>(pdfium: &'a Pdfium, bytes: &'a [u8]) -> Result<PdfDocument<'a>, PdfError> {
    pdfium.load_pdf_from_byte_slice(bytes, None).map_err(|e| match e {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => PdfError::Encrypted,
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::SecurityError) => PdfError::Encrypted,
        other => PdfError::Invalid(other.to_string()),
    })
}

fn page<'a>(doc: &PdfDocument<'a>, index: usize) -> Result<PdfPage<'a>, PdfError> {
    let i = PdfPageIndex::try_from(index).map_err(|_| PdfError::Invalid("page index out of range".into()))?;
    doc.pages().get(i).map_err(|e| PdfError::Invalid(e.to_string()))
}

/// Page size in points (1/72 inch) as displayed, i.e. after the page's rotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

pub fn page_sizes(bytes: &[u8]) -> Result<Vec<PageSize>, PdfError> {
    let pdfium = pdfium()?;
    let doc = open(pdfium, bytes)?;
    Ok(doc.pages().iter().map(|p| PageSize { width: p.width().value, height: p.height().value }).collect())
}

/// Renders a page as displayed (page rotation applied, form fields drawn) at
/// `dpi` dots per inch, on white.
pub fn render_page(bytes: &[u8], index: usize, dpi: f32) -> Result<Rgba, PdfError> {
    let pdfium = pdfium()?;
    let doc = open(pdfium, bytes)?;
    let page = page(&doc, index)?;
    let bitmap = page.render_with_config(&render_config(&page, dpi)).map_err(|e| PdfError::Invalid(e.to_string()))?;
    let (w, h) = (bitmap.width() as u32, bitmap.height() as u32);
    Ok(Rgba { width: w, height: h, pixels: Zeroizing::new(bitmap.as_rgba_bytes()) })
}

/// The text layer of one page.
pub struct PageText {
    pub text: Zeroizing<String>,
    /// Byte offset in `text` and box of each character drawn on the page, in
    /// points from the page's top-left corner (unrotated page space). Spaces
    /// and line breaks PDFium generates have no box.
    pub chars: Vec<(usize, PixelRect)>,
    /// Glyphs without a Unicode mapping (their text is unknown; OCR is
    /// needed for them).
    pub unmapped: usize,
}

pub fn page_text(bytes: &[u8], index: usize) -> Result<PageText, PdfError> {
    let pdfium = pdfium()?;
    let doc = open(pdfium, bytes)?;
    let page = page(&doc, index)?;
    let height = page.page_size().height().value;
    let text = page.text().map_err(|e| PdfError::Invalid(e.to_string()))?;
    let mut out = PageText { text: Zeroizing::new(String::new()), chars: Vec::new(), unmapped: 0 };
    for c in text.chars().iter() {
        let ch = match c.unicode_char() {
            Some(ch) => ch,
            None => {
                out.unmapped += 1;
                char::REPLACEMENT_CHARACTER
            }
        };
        let offset = out.text.len();
        out.text.push(ch);
        if c.is_generated().unwrap_or(false) || ch.is_whitespace() {
            continue;
        }
        if let Ok(r) = c.loose_bounds() {
            let (left, top) = (r.left().value, height - r.top().value);
            out.chars.push((offset, PixelRect::new(left, top, r.width().value, r.height().value)));
        }
    }
    Ok(out)
}

/// One page as ivred analyses and shows it: rendered at a fixed resolution,
/// with the text layer positioned on that image.
pub struct PageScan {
    pub image: Rgba,
    pub text: Zeroizing<String>,
    /// Byte offset in `text` and box of each character drawn on the page, in
    /// pixels of `image` (page rotation applied). Whitespace and characters
    /// PDFium generates (line breaks) have no box. Form field values follow
    /// the page text, one line per field, boxed with the whole field.
    pub chars: Vec<(usize, PixelRect)>,
    /// Glyphs without a Unicode mapping; OCR of the image covers them.
    pub unmapped: usize,
    /// Image objects drawn on the page (including inside Form XObjects).
    pub images: usize,
    /// Each sizeable image on the page, cropped from `image`, so OCR can
    /// read it on its own like a standalone image.
    pub crops: Vec<ImageCrop>,
}

pub struct ImageCrop {
    /// Where the image is, in pixels of [`PageScan::image`].
    pub region: PixelRect,
    pub image: Rgba,
}

pub fn page_count(bytes: &[u8]) -> Result<usize, PdfError> {
    let pdfium = pdfium()?;
    Ok(open(pdfium, bytes)?.pages().len() as usize)
}

fn render_config(page: &PdfPage, dpi: f32) -> PdfRenderConfig {
    let scale = (dpi / 72.0).min(MAX_RENDER_SIDE / page.width().value.max(page.height().value).max(1.0));
    let width = ((page.width().value * scale).round() as i32).max(1);
    PdfRenderConfig::new().set_target_width(width).render_form_data(true)
}

fn scan_one(page: &PdfPage, dpi: f32) -> Result<PageScan, PdfError> {
    let config = render_config(page, dpi);
    let bitmap = page.render_with_config(&config).map_err(|e| PdfError::Invalid(e.to_string()))?;
    let (w, h) = (bitmap.width() as u32, bitmap.height() as u32);
    let image = Rgba { width: w, height: h, pixels: Zeroizing::new(bitmap.as_rgba_bytes()) };
    drop(bitmap);
    let images = page.objects().iter().map(|o| count_images(&o, 0)).sum();
    let crops = image_crops(page, &config, &image);
    let mut scan =
        PageScan { image, text: Zeroizing::new(String::new()), chars: Vec::new(), unmapped: 0, images, crops };
    let text = page.text().map_err(|e| PdfError::Invalid(e.to_string()))?;
    for c in text.chars().iter() {
        let ch = c.unicode_char().unwrap_or_else(|| {
            scan.unmapped += 1;
            char::REPLACEMENT_CHARACTER
        });
        let offset = scan.text.len();
        scan.text.push(ch);
        if c.is_generated().unwrap_or(false) || ch.is_whitespace() {
            continue;
        }
        let Ok(r) = c.loose_bounds() else { continue };
        // PDFium's own page-to-device transform: the same one used to render,
        // so rotation, crop box and scale match the image exactly.
        let (Ok(a), Ok(b)) =
            (page.points_to_pixels(r.left(), r.bottom(), &config), page.points_to_pixels(r.right(), r.top(), &config))
        else {
            continue;
        };
        let rect = PixelRect::from_corners((a.0 as f32, a.1 as f32), (b.0 as f32, b.1 as f32));
        scan.chars.push((offset, rect));
    }
    let quarter_turns = match page.rotation() {
        Ok(PdfPageRenderRotation::Degrees90) => 1,
        Ok(PdfPageRenderRotation::Degrees180) => 2,
        Ok(PdfPageRenderRotation::Degrees270) => 3,
        _ => 0,
    };
    if quarter_turns != 0 {
        reading_order(&mut scan, quarter_turns);
    }
    // Form field values are not in the text layer. Each filled text, combo
    // or list field is added as its own line, every character boxed with the
    // whole field, so a match covers the field.
    for annot in page.annotations().iter() {
        let Some(field) = annot.as_widget_annotation().and_then(|w| w.form_field()) else { continue };
        let value = field
            .as_text_field()
            .and_then(|f| f.value())
            .or_else(|| field.as_combo_box_field().and_then(|f| f.value()))
            .or_else(|| field.as_list_box_field().and_then(|f| f.value()));
        let Some(value) = value.map(Zeroizing::new).filter(|v| !v.trim().is_empty()) else { continue };
        let Ok(r) = annot.bounds() else { continue };
        let (Ok(a), Ok(b)) =
            (page.points_to_pixels(r.left(), r.bottom(), &config), page.points_to_pixels(r.right(), r.top(), &config))
        else {
            continue;
        };
        let rect = PixelRect::from_corners((a.0 as f32, a.1 as f32), (b.0 as f32, b.1 as f32));
        // The visible label before the field ("Password:") goes in front of
        // the value, so label-based rules work; it gets no boxes here.
        let label = field_label(&scan.text, &scan.chars, &rect, quarter_turns);
        scan.text.push('\n');
        if !label.is_empty() {
            scan.text.push_str(&label);
            scan.text.push(' ');
        }
        for ch in value.chars() {
            if !ch.is_whitespace() {
                scan.chars.push((scan.text.len(), rect));
            }
            scan.text.push(ch);
        }
    }
    Ok(scan)
}

/// Opens the document once and scans its pages in order, calling `each`
/// with the page index and result. Stops early when `each` returns false.
/// Renders every page in order at `dpi` (as [`render_page`] does) and calls
/// `each` with the image and the page's displayed size in points (rotation
/// applied). Stops at the first error `each` returns.
pub fn render_pages<E: From<PdfError>>(
    bytes: &[u8],
    dpi: f32,
    mut each: impl FnMut(usize, Rgba, PageSize) -> Result<(), E>,
) -> Result<(), E> {
    let pdfium = pdfium()?;
    let doc = open(pdfium, bytes)?;
    for (i, page) in doc.pages().iter().enumerate() {
        let bitmap =
            page.render_with_config(&render_config(&page, dpi)).map_err(|e| PdfError::Invalid(e.to_string()))?;
        let (w, h) = (bitmap.width() as u32, bitmap.height() as u32);
        let image = Rgba { width: w, height: h, pixels: Zeroizing::new(bitmap.as_rgba_bytes()) };
        drop(bitmap);
        each(i, image, PageSize { width: page.width().value, height: page.height().value })?;
    }
    Ok(())
}

pub fn scan_pages(
    bytes: &[u8],
    dpi: f32,
    mut each: impl FnMut(usize, Result<PageScan, PdfError>) -> bool,
) -> Result<(), PdfError> {
    let pdfium = pdfium()?;
    let doc = open(pdfium, bytes)?;
    for (i, page) in doc.pages().iter().enumerate() {
        if !each(i, scan_one(&page, dpi)) {
            break;
        }
    }
    Ok(())
}

/// Page text on the same row as `field` and before it in reading order
/// (the page turned clockwise by `quarter_turns`), at most the last 40
/// characters: the field's visible label, such as "Password:".
fn field_label(text: &str, chars: &[(usize, PixelRect)], field: &PixelRect, quarter_turns: u8) -> Zeroizing<String> {
    let before = |r: &PixelRect| {
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let in_row_y = cy >= field.y && cy <= field.bottom();
        let in_row_x = cx >= field.x && cx <= field.right();
        match quarter_turns {
            1 => in_row_x && r.bottom() <= field.y + 1.0,
            2 => in_row_y && r.x >= field.right() - 1.0,
            3 => in_row_x && r.y >= field.bottom() - 1.0,
            _ => in_row_y && r.right() <= field.x + 1.0,
        }
    };
    let mut label = Zeroizing::new(String::new());
    let mut last_end = None;
    for (offset, _) in chars.iter().filter(|(_, r)| before(r)) {
        let Some(ch) = text[*offset..].chars().next() else { continue };
        if last_end.is_some_and(|e| e != *offset) {
            label.push(' ');
        }
        label.push(ch);
        last_end = Some(offset + ch.len_utf8());
    }
    let skip = label.chars().count().saturating_sub(40);
    Zeroizing::new(label.chars().skip(skip).collect::<String>().trim().to_string())
}

/// On a rotated page PDFium orders the text objects of a line by where they
/// appear on screen, so on a page turned upside down "Password: x" comes out
/// as "x Password:". Within each line, words are put back in the order they
/// run on the unrotated page (the page turned clockwise by `quarter_turns`
/// has that direction pointing down, left or up on screen). Character
/// boxes move with their words.
fn reading_order(scan: &mut PageScan, quarter_turns: u8) {
    let boxes: std::collections::HashMap<usize, PixelRect> = scan.chars.iter().copied().collect();
    let along = |r: &PixelRect| match quarter_turns {
        1 => r.y,
        2 => -r.right(),
        3 => -r.bottom(),
        _ => r.x,
    };
    let old = std::mem::take(&mut scan.text);
    let mut text = Zeroizing::new(String::with_capacity(old.len()));
    let mut chars = Vec::with_capacity(scan.chars.len());
    for (i, line) in old.split('\n').enumerate() {
        if i > 0 {
            text.push('\n');
        }
        let start = line.as_ptr() as usize - old.as_ptr() as usize;
        let (body, cr) = line.strip_suffix('\r').map_or((line, ""), |b| (b, "\r"));
        // Words with their byte range in `old` and position along the line;
        // a word without boxes stays after the one before it.
        let mut words: Vec<(f32, usize, &str)> = Vec::new();
        let mut key = f32::MIN;
        for word in body.split(char::is_whitespace).filter(|w| !w.is_empty()) {
            let at = start + (word.as_ptr() as usize - line.as_ptr() as usize);
            if let Some(r) = word.char_indices().find_map(|(o, _)| boxes.get(&(at + o))) {
                key = along(r);
            }
            words.push((key, at, word));
        }
        words.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (n, (_, at, word)) in words.iter().enumerate() {
            if n > 0 {
                text.push(' ');
            }
            for (o, _) in word.char_indices() {
                if let Some(r) = boxes.get(&(at + o)) {
                    chars.push((text.len() + o, *r));
                }
            }
            text.push_str(word);
        }
        text.push_str(cr);
    }
    scan.text = text;
    scan.chars = chars;
}

/// Image objects in `obj`, looking inside Form XObjects (a few levels deep).
fn count_images(obj: &PdfPageObject, depth: u8) -> usize {
    match obj.object_type() {
        PdfPageObjectType::Image => 1,
        PdfPageObjectType::XObjectForm if depth < 8 => {
            obj.as_x_object_form_object().map_or(0, |f| f.iter().map(|o| count_images(&o, depth + 1)).sum())
        }
        _ => 0,
    }
}

/// Rectangle `r` (page points) in the pixels of a render made with `config`.
fn to_pixels(page: &PdfPage, r: &PdfRect, config: &PdfRenderConfig) -> Option<PixelRect> {
    let a = page.points_to_pixels(r.left(), r.bottom(), config).ok()?;
    let b = page.points_to_pixels(r.right(), r.top(), config).ok()?;
    Some(PixelRect::from_corners((a.0 as f32, a.1 as f32), (b.0 as f32, b.1 as f32)))
}

/// Copies `r` out of `img` (clipped to it).
fn crop(img: &Rgba, r: &PixelRect) -> Option<Rgba> {
    let x0 = (r.x.max(0.0) as u32).min(img.width);
    let y0 = (r.y.max(0.0) as u32).min(img.height);
    let x1 = (r.right().ceil().max(0.0) as u32).min(img.width);
    let y1 = (r.bottom().ceil().max(0.0) as u32).min(img.height);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut pixels = Zeroizing::new(Vec::with_capacity(((x1 - x0) * (y1 - y0) * 4) as usize));
    for y in y0..y1 {
        let row = ((y * img.width + x0) * 4) as usize;
        pixels.extend_from_slice(&img.pixels[row..row + ((x1 - x0) * 4) as usize]);
    }
    Some(Rgba { width: x1 - x0, height: y1 - y0, pixels })
}

/// Top-level images of at least half an inch by a quarter inch, cropped
/// out of the page image. (Cropping from a sharper render at the image's own
/// resolution was tried and measured: no better recall, up to 3x slower.)
fn image_crops(page: &PdfPage, config: &PdfRenderConfig, image: &Rgba) -> Vec<ImageCrop> {
    let mut out = Vec::new();
    for obj in page.objects().iter() {
        if obj.as_image_object().is_none() {
            continue;
        }
        let Ok(bounds) = obj.bounds() else { continue };
        let r = bounds.to_rect();
        if r.width().value < 36.0 || r.height().value < 18.0 {
            continue;
        }
        let Some(region) = to_pixels(page, &r, config) else { continue };
        if let Some(image) = crop(image, &region) {
            out.push(ImageCrop { region, image });
        }
    }
    out
}
