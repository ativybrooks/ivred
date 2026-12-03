//! Flatten export (docs/pdf-export.md, option (a)): every page is rendered
//! as displayed, the boxes are burned into its pixels, and a **new** PDF is
//! written that holds nothing but one image per page.
//!
//! Nothing is copied from the original file, so its text layer, fonts,
//! metadata, XMP, annotations, form fields, attachments, scripts, bookmarks
//! and earlier revisions cannot survive. The output has a catalog, a page
//! tree, and per page one image XObject and a one-line content stream: no
//! info dictionary, no file ID, one cross-reference table.

use crate::export::{self, Format};
use crate::pdf::{self, PdfError};
use crate::raster::{PixelRect, Rgba};
use pdf_writer::{Content, Filter, Name, Pdf, Rect, Ref};
use zeroize::Zeroizing;

/// Resolutions offered for export.
pub const DPIS: [u32; 3] = [150, 200, 300];
pub const DEFAULT_DPI: u32 = 200;

/// How each page image is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PageImages {
    /// Each page encoded both ways, the smaller kept: text pages (mostly
    /// white) come out lossless, photos and scans as JPEG.
    #[default]
    Auto,
    /// Lossy (the black boxes stay solid black); smallest for scans.
    Jpeg,
    /// Lossless (Flate, as in PNG); larger files.
    Lossless,
}

impl PageImages {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Smaller per page",
            Self::Jpeg => "JPEG",
            Self::Lossless => "Lossless",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub dpi: u32,
    pub images: PageImages,
}

impl Default for Options {
    fn default() -> Self {
        Self { dpi: DEFAULT_DPI, images: PageImages::default() }
    }
}

/// The boxes to burn into one page, in pixels of the page image they were
/// found on (`size`, the analysis render).
pub struct PageBoxes {
    pub boxes: Vec<PixelRect>,
    pub size: (u32, u32),
}

#[derive(Debug)]
pub enum FlattenError {
    Pdf(PdfError),
    /// `pages` doesn't match the document (it changed, or wasn't analysed).
    PageMismatch,
    Encode(String),
}

impl From<PdfError> for FlattenError {
    fn from(e: PdfError) -> Self {
        Self::Pdf(e)
    }
}

impl std::fmt::Display for FlattenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pdf(e) => write!(f, "Cannot export the PDF: {e}"),
            Self::PageMismatch => f.write_str("Cannot export the PDF: its pages don't match the analysis"),
            Self::Encode(e) => write!(f, "Cannot export the PDF: {e}"),
        }
    }
}

/// One encoded page, kept until the file is written.
struct EncodedPage {
    data: Zeroizing<Vec<u8>>,
    filter: Filter,
    width: u32,
    height: u32,
    /// Displayed size in points.
    points: (f32, f32),
}

/// Renders every page of `bytes` at `options.dpi`, burns `pages[i].boxes`
/// (grown by `pad` analysis pixels) into page `i`, and returns the new PDF.
/// `progress` is called after each page with the number of pages done.
pub fn flatten(
    bytes: &[u8],
    pages: &[PageBoxes],
    pad: f32,
    options: Options,
    mut progress: impl FnMut(usize),
) -> Result<Zeroizing<Vec<u8>>, FlattenError> {
    let mut encoded: Vec<EncodedPage> = Vec::with_capacity(pages.len());
    pdf::render_pages(bytes, options.dpi as f32, |i, image, size| {
        let page = pages.get(i).ok_or(FlattenError::PageMismatch)?;
        let burned = burn(&image, page, pad);
        drop(image);
        let (data, filter) = encode(&burned, options.images)?;
        // Encoders reserve far more than they use (a deflate buffer is
        // sized like the raw image): keep an exact-size copy, so 100 pages
        // don't hold 100 page-sized reservations. The original is wiped.
        let data = Zeroizing::new(data.to_vec());
        encoded.push(EncodedPage {
            data,
            filter,
            width: burned.width,
            height: burned.height,
            points: (size.width, size.height),
        });
        progress(i + 1);
        Ok::<(), FlattenError>(())
    })?;
    if encoded.len() != pages.len() {
        return Err(FlattenError::PageMismatch);
    }
    Ok(write(&encoded))
}

/// `image` with the page's boxes, scaled from the analysis render, burned in.
fn burn(image: &Rgba, page: &PageBoxes, pad: f32) -> Rgba {
    let sx = image.width as f32 / page.size.0.max(1) as f32;
    let sy = image.height as f32 / page.size.1.max(1) as f32;
    let boxes: Vec<PixelRect> =
        page.boxes.iter().map(|b| PixelRect::new(b.x * sx, b.y * sy, b.w * sx, b.h * sy)).collect();
    // Padding scales with the page, so it covers the same area as previewed.
    export::burn_boxes(image, &boxes, pad * sx.max(sy))
}

fn encode(img: &Rgba, images: PageImages) -> Result<(Zeroizing<Vec<u8>>, Filter), FlattenError> {
    match images {
        PageImages::Jpeg => {
            Ok((export::encode_image(img, Format::Jpg).map_err(FlattenError::Encode)?, Filter::DctDecode))
        }
        PageImages::Auto => {
            let jpeg = encode(img, PageImages::Jpeg)?;
            let flate = encode(img, PageImages::Lossless)?;
            Ok(if flate.0.len() <= jpeg.0.len() { flate } else { jpeg })
        }
        PageImages::Lossless => {
            // PDFium renders onto white, so the alpha channel is always opaque.
            let mut rgb = Zeroizing::new(Vec::with_capacity(img.pixels.len() / 4 * 3));
            for p in img.pixels.as_chunks::<4>().0 {
                rgb.extend_from_slice(&p[..3]);
            }
            Ok((Zeroizing::new(miniz_oxide::deflate::compress_to_vec_zlib(&rgb, 6)), Filter::FlateDecode))
        }
    }
}

/// Writes the new file. The buffer is sized up front so it is never
/// reallocated (which would leave unwiped copies of page images behind).
fn write(pages: &[EncodedPage]) -> Zeroizing<Vec<u8>> {
    let catalog = Ref::new(1);
    let tree = Ref::new(2);
    let ids = |i: usize| {
        let base = 3 + 3 * i as i32;
        (Ref::new(base), Ref::new(base + 1), Ref::new(base + 2))
    };
    let image = Name(b"Im");
    let capacity = pages.iter().map(|p| p.data.len() + 1024).sum::<usize>() + 64 * 1024;
    let mut pdf = Pdf::with_capacity(capacity);
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree).kids((0..pages.len()).map(|i| ids(i).0)).count(pages.len() as i32);
    for (i, p) in pages.iter().enumerate() {
        let (page_id, content_id, image_id) = ids(i);
        let (w, h) = p.points;
        let mut page = pdf.page(page_id);
        page.parent(tree).media_box(Rect::new(0.0, 0.0, w, h)).contents(content_id);
        page.resources().x_objects().pair(image, image_id);
        drop(page);

        let mut xobj = pdf.image_xobject(image_id, &p.data);
        xobj.filter(p.filter);
        xobj.width(p.width as i32).height(p.height as i32);
        xobj.color_space().device_rgb();
        xobj.bits_per_component(8);
        drop(xobj);

        let mut content = Content::new();
        content.save_state();
        content.transform([w, 0.0, 0.0, h, 0.0, 0.0]);
        content.x_object(image);
        content.restore_state();
        pdf.stream(content_id, &content.finish());
    }
    Zeroizing::new(pdf.finish())
}
