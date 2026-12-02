//! Lists the metadata an image file carries, for the Detected panel.
//! Nothing here is needed for stripping: export re-encodes from raw pixels,
//! which drops every metadata block. Values are not shown (GPS coordinates
//! and serial numbers are sensitive), only what kind of data is present.

use std::collections::BTreeSet;
use std::io::Cursor;

pub fn list(bytes: &[u8]) -> Vec<String> {
    let mut out = BTreeSet::new();

    if let Ok(exif) = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)) {
        for f in exif.fields() {
            let group = match f.tag.context() {
                exif::Context::Gps => "GPS",
                _ => "EXIF",
            };
            out.insert(format!("{group}: {}", f.tag));
        }
    }

    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png_blocks(bytes, &mut out);
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg_blocks(bytes, &mut out);
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        webp_blocks(bytes, &mut out);
    }
    out.into_iter().collect()
}

fn png_blocks(bytes: &[u8], out: &mut BTreeSet<String>) {
    let mut pos = 8;
    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().expect("4 bytes")) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let data = bytes.get(pos + 8..pos + 8 + len).unwrap_or(&[]);
        match kind {
            b"tEXt" | b"zTXt" | b"iTXt" => {
                let key = data.split(|&b| b == 0).next().unwrap_or(&[]);
                out.insert(format!("PNG text: {}", String::from_utf8_lossy(key)));
            }
            b"iCCP" => _ = out.insert("ICC color profile".into()),
            b"tIME" => _ = out.insert("PNG modification time".into()),
            b"eXIf" if !out.iter().any(|s| s.starts_with("EXIF") || s.starts_with("GPS")) => {
                _ = out.insert("EXIF block".into());
            }
            _ => {}
        }
        pos += 12 + len; // length + type + data + CRC
    }
}

fn jpeg_blocks(bytes: &[u8], out: &mut BTreeSet<String>) {
    let mut pos = 2;
    while pos + 4 <= bytes.len() && bytes[pos] == 0xFF {
        let marker = bytes[pos + 1];
        if marker == 0xDA || marker == 0xD9 {
            break; // start of scan: no more metadata segments
        }
        let len = u16::from_be_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
        let data = bytes.get(pos + 4..pos + 2 + len).unwrap_or(&[]);
        match marker {
            0xE1 if data.starts_with(b"http://ns.adobe.com/xap/1.0/") => _ = out.insert("XMP".into()),
            0xE1 if data.starts_with(b"Exif") && !out.iter().any(|s| s.starts_with("EXIF")) => {
                _ = out.insert("EXIF block".into());
            }
            0xE2 if data.starts_with(b"ICC_PROFILE") => _ = out.insert("ICC color profile".into()),
            0xED => _ = out.insert("IPTC / Photoshop data".into()),
            0xFE => _ = out.insert("JPEG comment".into()),
            _ => {}
        }
        pos += 2 + len;
    }
}

fn webp_blocks(bytes: &[u8], out: &mut BTreeSet<String>) {
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let kind = &bytes[pos..pos + 4];
        let len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().expect("4 bytes")) as usize;
        match kind {
            b"XMP " => _ = out.insert("XMP".into()),
            b"ICCP" => _ = out.insert("ICC color profile".into()),
            b"EXIF" if !out.iter().any(|s| s.starts_with("EXIF")) => _ = out.insert("EXIF block".into()),
            _ => {}
        }
        pos += 8 + len + (len & 1); // chunks are padded to even size
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_with_text() -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbaImage::new(1, 1).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        // Insert a tEXt chunk right after IHDR (8 signature + 25 IHDR bytes).
        let data = b"Author\0Mario Rossi";
        let mut chunk = (data.len() as u32).to_be_bytes().to_vec();
        chunk.extend_from_slice(b"tEXt");
        chunk.extend_from_slice(data);
        chunk.extend_from_slice(&[0; 4]); // CRC is not checked by the lister
        png.splice(33..33, chunk);
        png
    }

    #[test]
    fn lists_png_text_without_value() {
        let list = list(&png_with_text());
        assert_eq!(list, ["PNG text: Author"]);
    }

    #[test]
    fn clean_image_has_nothing() {
        let mut png = Vec::new();
        image::RgbaImage::new(1, 1).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        assert!(list(&png).is_empty());
    }
}
