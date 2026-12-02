//! Export pipeline: boxes are burned into the pixels and no metadata
//! survives, whatever the input carried.

use ivred::export::{Format, burn_boxes, encode_image};
use ivred::metadata;
use ivred::raster::{PixelRect, decode_image};

/// CRC-32 (PNG chunk checksum).
fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// A PNG with a tEXt chunk holding fake personal data, inserted after IHDR.
fn png_with_text() -> Vec<u8> {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(40, 20, image::Rgba([255, 255, 255, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let mut body = b"tEXt".to_vec();
    body.extend_from_slice(b"Author\0Mario Rossi, mario.rossi@example.com");
    let mut chunk = ((body.len() - 4) as u32).to_be_bytes().to_vec();
    chunk.extend_from_slice(&body);
    chunk.extend_from_slice(&crc32(&body).to_be_bytes());
    let ihdr_end = 8 + 4 + 4 + 13 + 4;
    png.splice(ihdr_end..ihdr_end, chunk);
    png
}

#[test]
fn metadata_is_stripped_in_every_format() {
    let input = png_with_text();
    assert!(!metadata::list(&input).is_empty(), "fixture must carry metadata");
    let img = decode_image(&input).unwrap();
    for f in Format::IMAGE {
        let out = encode_image(&img, f).unwrap();
        assert!(metadata::list(&out).is_empty(), "{f:?} kept metadata: {:?}", metadata::list(&out));
        let needle = b"mario.rossi";
        assert!(!out.windows(needle.len()).any(|w| w == needle), "{f:?} output contains the text");
    }
}

#[test]
fn boxes_are_burned_into_exported_pixels() {
    let input = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/ocr_sample.png")).unwrap();
    let img = decode_image(&input).unwrap();
    let r = PixelRect::new(100.0, 150.0, 260.0, 30.0);
    let out = decode_image(&encode_image(&burn_boxes(&img, &[r], 3.0), Format::Png).unwrap()).unwrap();
    let (x0, y0, x1, y1) = r.padded_pixels(3.0, img.width, img.height);
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * out.width + x) * 4) as usize;
            assert_eq!(&out.pixels[i..i + 4], &[0, 0, 0, 255], "pixel ({x},{y}) not black");
        }
    }
}
