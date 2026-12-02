//! Decoded images and pixel-space rectangles.

use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use std::io::Cursor;
use zeroize::Zeroizing;

/// Refuse anything bigger: 16k x 16k RGBA is already 1 GiB.
pub const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SIDE: u32 = 16_384;
const MAX_ALLOC: u64 = 1024 * 1024 * 1024;

/// Axis-aligned rectangle in image pixel coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl PixelRect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Rectangle spanning two corner points in any order.
    pub fn from_corners(a: (f32, f32), b: (f32, f32)) -> Self {
        let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
        let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
        Self::new(x0, y0, x1 - x0, y1 - y0)
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn union(&self, o: &Self) -> Self {
        Self::from_corners(
            (self.x.min(o.x), self.y.min(o.y)),
            (self.right().max(o.right()), self.bottom().max(o.bottom())),
        )
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }

    /// Grown by `pad` on every side and snapped outward to whole pixels,
    /// clamped to the image. Snapping outward means no partially covered
    /// pixel (anti-aliased letter edge) survives.
    pub fn padded_pixels(&self, pad: f32, width: u32, height: u32) -> (u32, u32, u32, u32) {
        let x0 = (self.x - pad).floor().max(0.0) as u32;
        let y0 = (self.y - pad).floor().max(0.0) as u32;
        let x1 = ((self.right() + pad).ceil().max(0.0) as u32).min(width);
        let y1 = ((self.bottom() + pad).ceil().max(0.0) as u32).min(height);
        (x0, y0, x1.max(x0), y1.max(y0))
    }
}

/// An 8-bit RGBA image whose pixel buffer is wiped on drop.
#[derive(Clone)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Zeroizing<Vec<u8>>,
}

/// Decodes PNG, JPEG, WebP or BMP. EXIF orientation is applied to the
/// pixels, since all metadata (including orientation) is dropped on export.
pub fn decode_image(bytes: &[u8]) -> Result<Rgba, String> {
    let err = |e: &dyn std::fmt::Display| format!("Cannot decode image: {e}");
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| err(&e))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| err(&e))?;
    let orientation = decoder.orientation().map_err(|e| err(&e))?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| err(&e))?;
    img.apply_orientation(orientation);
    let rgba = img.into_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(Rgba { width, height, pixels: Zeroizing::new(rgba.into_raw()) })
}

impl Rgba {
    /// Scaled copy (Catmull-Rom). Dimensions are at least 1 px.
    pub fn resized(&self, scale: f32) -> Rgba {
        let w = ((self.width as f32 * scale).round() as u32).max(1);
        let h = ((self.height as f32 * scale).round() as u32).max(1);
        let view = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(self.width, self.height, &self.pixels[..])
            .expect("buffer matches dimensions");
        let out = image::imageops::resize(&view, w, h, image::imageops::FilterType::CatmullRom);
        Rgba { width: w, height: h, pixels: Zeroizing::new(out.into_raw()) }
    }

    /// Unsharp mask: undoes some blur so OCR can separate the strokes.
    pub fn sharpen(&mut self, sigma: f32) {
        let view = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(self.width, self.height, &self.pixels[..])
            .expect("buffer matches dimensions");
        let out = image::imageops::unsharpen(&view, sigma, 2);
        // Overwrite in place so the old pixels do not linger in a freed buffer.
        self.pixels.copy_from_slice(&Zeroizing::new(out.into_raw()));
    }

    /// Makes text easier for OCR: grayscale on white, contrast stretched
    /// between the 2nd and 98th luminance percentiles, and inverted when the
    /// image is mostly dark (dark-mode screenshots) so text is dark on light.
    pub fn preprocess_for_ocr(&mut self) {
        let px = self.pixels.as_chunks_mut::<4>().0;
        let mut hist = [0u32; 256];
        for p in px.iter_mut() {
            let a = u32::from(p[3]);
            let on_white = |c: u8| (u32::from(c) * a + 255 * (255 - a)) / 255;
            let y = ((on_white(p[0]) * 299 + on_white(p[1]) * 587 + on_white(p[2]) * 114) / 1000) as u8;
            p[0] = y;
            hist[y as usize] += 1;
        }
        let total = px.len() as u32;
        let percentile = |q: u32| {
            let mut acc = 0;
            hist.iter()
                .position(|&n| {
                    acc += n;
                    acc * 100 >= total * q
                })
                .unwrap_or(255) as u32
        };
        let (lo, hi) = (percentile(2), percentile(98).max(percentile(2) + 1));
        let mean =
            hist.iter().enumerate().map(|(v, &n)| v as u64 * u64::from(n)).sum::<u64>() / u64::from(total.max(1));
        let invert = mean < 128;
        for p in px.iter_mut() {
            let v = ((u32::from(p[0]).clamp(lo, hi) - lo) * 255 / (hi - lo)) as u8;
            let v = if invert { 255 - v } else { v };
            *p = [v, v, v, 255];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preprocess_stretches_and_inverts_dark_images() {
        // Dark background (30) with light text (200): should become dark text on white.
        let mut px = Vec::new();
        for i in 0..100 {
            let v = if i < 80 { 30 } else { 200 };
            px.extend_from_slice(&[v, v, v, 255]);
        }
        let mut img = Rgba { width: 100, height: 1, pixels: Zeroizing::new(px) };
        img.preprocess_for_ocr();
        assert_eq!(&img.pixels[..4], &[255, 255, 255, 255], "background becomes white");
        assert_eq!(&img.pixels[99 * 4..], &[0, 0, 0, 255], "text becomes black");
        assert_eq!(img.resized(2.0).width, 200);
    }

    #[test]
    fn padded_pixels_snap_outward_and_clamp() {
        let r = PixelRect::new(10.4, 5.6, 20.2, 9.9);
        assert_eq!(r.padded_pixels(2.0, 100, 100), (8, 3, 33, 18));
        assert_eq!(r.padded_pixels(50.0, 40, 30), (0, 0, 40, 30));
    }

    #[test]
    fn decodes_png() {
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let img = decode_image(&png).unwrap();
        assert_eq!((img.width, img.height), (3, 2));
        assert_eq!(&img.pixels[..4], &[1, 2, 3, 255]);
    }
}
