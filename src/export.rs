//! Producing the redacted output: boxes burned into pixels, encoding with
//! no metadata, and the suggested output file name.
//!
//! Metadata never survives export because images are re-encoded from raw
//! pixels: the encoders below are given only width, height and pixels, so
//! there is nothing else for them to write (no EXIF, GPS, XMP, ICC, text
//! chunks or comments).

use crate::raster::{PixelRect, Rgba};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder};
use std::path::Path;
use zeroize::Zeroizing;

/// Solid black, the only redaction colour.
pub const BOX_COLOR: [u8; 4] = [0, 0, 0, 255];
const JPEG_QUALITY: u8 = 92;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpg,
    Webp,
    Txt,
    /// Flattened PDF (see `flatten`).
    Pdf,
}

impl Format {
    pub const IMAGE: [Format; 3] = [Format::Png, Format::Jpg, Format::Webp];

    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpg => "jpg",
            Format::Webp => "webp",
            Format::Txt => "txt",
            Format::Pdf => "pdf",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Png => "PNG (lossless)",
            Format::Jpg => "JPG",
            Format::Webp => "WebP (lossless)",
            Format::Txt => "TXT",
            Format::Pdf => "PDF (page images)",
        }
    }

    /// Format matching the original file's extension, if it is an image format.
    pub fn from_name(name: &str) -> Option<Format> {
        match Path::new(name).extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "png" | "bmp" => Some(Format::Png),
            "jpg" | "jpeg" => Some(Format::Jpg),
            "webp" => Some(Format::Webp),
            _ => None,
        }
    }
}

/// Copy of `img` with every box (grown by `pad`, snapped outward to whole
/// pixels) filled with solid black. The original is never modified.
pub fn burn_boxes(img: &Rgba, boxes: &[PixelRect], pad: f32) -> Rgba {
    let mut out = img.clone();
    let stride = img.width as usize * 4;
    for b in boxes {
        let (x0, y0, x1, y1) = b.padded_pixels(pad, img.width, img.height);
        for y in y0 as usize..y1 as usize {
            let row = &mut out.pixels[y * stride + x0 as usize * 4..y * stride + x1 as usize * 4];
            for px in row.as_chunks_mut::<4>().0 {
                *px = BOX_COLOR;
            }
        }
    }
    out
}

/// Encodes pixels only. Transparent areas are composited onto white for
/// JPEG, which has no alpha channel.
pub fn encode_image(img: &Rgba, format: Format) -> Result<Zeroizing<Vec<u8>>, String> {
    let mut out = Zeroizing::new(Vec::new());
    let err = |e: image::ImageError| format!("Cannot encode image: {e}");
    match format {
        Format::Png => PngEncoder::new(&mut *out)
            .write_image(&img.pixels, img.width, img.height, ExtendedColorType::Rgba8)
            .map_err(err)?,
        Format::Webp => WebPEncoder::new_lossless(&mut *out)
            .write_image(&img.pixels, img.width, img.height, ExtendedColorType::Rgba8)
            .map_err(err)?,
        Format::Jpg => {
            let mut rgb = Zeroizing::new(Vec::with_capacity(img.pixels.len() / 4 * 3));
            for p in img.pixels.as_chunks::<4>().0 {
                let a = u32::from(p[3]);
                for c in &p[..3] {
                    rgb.push(((u32::from(*c) * a + 255 * (255 - a)) / 255) as u8);
                }
            }
            JpegEncoder::new_with_quality(&mut *out, JPEG_QUALITY)
                .write_image(&rgb, img.width, img.height, ExtendedColorType::Rgb8)
                .map_err(err)?;
        }
        Format::Txt | Format::Pdf => return Err(format!("{} is not an image format", format.label())),
    }
    Ok(out)
}

/// "photo.jpg" + Png -> "photo_redacted.png".
pub fn suggested_name(original: &str, format: Format) -> String {
    let stem = Path::new(original).file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or("output");
    format!("{stem}_redacted.{}", format.extension())
}

/// `name`, or "stem (2).ext", "stem (3).ext"… if it already exists in
/// `folder`, so the suggestion never points at an existing file.
pub fn available_name(folder: Option<&Path>, name: &str) -> String {
    let Some(dir) = folder else { return name.to_string() };
    if !dir.join(name).exists() {
        return name.to_string();
    }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = p.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
    (2..10_000).map(|n| format!("{stem} ({n}){ext}")).find(|c| !dir.join(c).exists()).unwrap_or_else(|| name.into())
}

/// True if `target` is the same file as `original` (the original must
/// never be overwritten).
pub fn is_same_file(original: &Path, target: &Path) -> bool {
    match (original.canonicalize(), target.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        // Target does not exist yet: compare as given.
        _ => original == target,
    }
}

/// Writes the output. Fails rather than overwrite the original.
pub fn write_output(original: Option<&Path>, target: &Path, bytes: &[u8]) -> Result<(), String> {
    if original.is_some_and(|o| is_same_file(o, target)) {
        return Err("Refusing to overwrite the original file. Choose another name.".into());
    }
    std::fs::write(target, bytes).map_err(|e| format!("Cannot save {}: {e}", target.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: u32, h: u32) -> Rgba {
        let mut px = Vec::new();
        for y in 0..h {
            for x in 0..w {
                px.extend_from_slice(&[(x * 7) as u8, (y * 11) as u8, 200, 255]);
            }
        }
        Rgba { width: w, height: h, pixels: Zeroizing::new(px) }
    }

    fn pixel(img: &Rgba, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * img.width + x) * 4) as usize;
        img.pixels[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn burn_covers_padded_area_only() {
        let img = gradient(40, 30);
        let out = burn_boxes(&img, &[PixelRect::new(10.5, 10.5, 5.0, 4.0)], 2.0);
        // Padded and snapped outward: x 8..18, y 8..17.
        for (x, y) in [(8, 8), (17, 16), (12, 12)] {
            assert_eq!(pixel(&out, x, y), BOX_COLOR, "({x},{y})");
        }
        for (x, y) in [(7, 12), (18, 12), (12, 7), (12, 17)] {
            assert_eq!(pixel(&out, x, y), pixel(&img, x, y), "({x},{y}) must be untouched");
        }
        assert_ne!(pixel(&img, 12, 12), BOX_COLOR, "original is not modified");
    }

    #[test]
    fn lossless_formats_round_trip_exactly() {
        let img = burn_boxes(&gradient(20, 10), &[PixelRect::new(2.0, 2.0, 6.0, 4.0)], 0.0);
        for f in [Format::Png, Format::Webp] {
            let back = crate::raster::decode_image(&encode_image(&img, f).unwrap()).unwrap();
            assert_eq!(*back.pixels, *img.pixels, "{f:?}");
        }
    }

    #[test]
    fn jpeg_box_stays_black() {
        let img = burn_boxes(&gradient(64, 64), &[PixelRect::new(16.0, 16.0, 32.0, 32.0)], 0.0);
        let back = crate::raster::decode_image(&encode_image(&img, Format::Jpg).unwrap()).unwrap();
        // Lossy: allow a little ringing, but the inside must stay essentially black.
        let p = pixel(&back, 32, 32);
        assert!(p[..3].iter().all(|&c| c < 8), "{p:?}");
    }

    #[test]
    fn names() {
        assert_eq!(suggested_name("photo.JPG", Format::Png), "photo_redacted.png");
        assert_eq!(suggested_name("notes.md", Format::Txt), "notes_redacted.txt");
        assert_eq!(suggested_name("", Format::Png), "output_redacted.png");
        assert_eq!(Format::from_name("a.jpeg"), Some(Format::Jpg));
        assert_eq!(Format::from_name("a.bmp"), Some(Format::Png));
    }

    #[test]
    fn suggestion_skips_existing_files() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        // sample.txt exists in the fixtures folder; the suggestion moves on.
        assert_eq!(available_name(Some(&dir), "sample.txt"), "sample (2).txt");
        assert_eq!(available_name(Some(&dir), "nothing_here.png"), "nothing_here.png");
        assert_eq!(available_name(None, "a.png"), "a.png");
    }

    #[test]
    fn never_overwrites_original() {
        // Nothing is written: the check happens before any file access.
        let p = Path::new("C:/some/folder/photo.png");
        assert!(write_output(Some(p), p, b"x").is_err());
    }
}
