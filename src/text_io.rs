//! Loading text files fully in memory. Buffers that held file contents are
//! zeroized when dropped.

use std::path::Path;
use zeroize::Zeroizing;

pub const TEXT_EXTENSIONS: &[&str] = &["txt", "md", "csv", "json", "log"];
/// Large enough for any realistic log, small enough to keep the UI responsive.
pub const MAX_TEXT_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Text,
    Image,
    Pdf,
}

pub fn kind_of(path: &Path) -> Option<FileKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if TEXT_EXTENSIONS.contains(&ext.as_str()) {
        Some(FileKind::Text)
    } else if ["png", "jpg", "jpeg", "webp", "bmp"].contains(&ext.as_str()) {
        Some(FileKind::Image)
    } else if ext == "pdf" {
        Some(FileKind::Pdf)
    } else {
        None
    }
}

/// Decodes UTF-8 (with or without BOM) or UTF-16 with a BOM.
pub fn decode_text(bytes: &[u8]) -> Result<Zeroizing<String>, String> {
    let unsupported = || "Unsupported text encoding: only UTF-8 and UTF-16 (with BOM) can be opened.".to_string();
    let decode16 = |body: &[u8], from: fn([u8; 2]) -> u16| -> Result<Zeroizing<String>, String> {
        if !body.len().is_multiple_of(2) {
            return Err(unsupported());
        }
        // Reserve up front so the String never reallocates (a reallocation
        // would leave an un-zeroized copy behind).
        let mut s = Zeroizing::new(String::with_capacity(body.len() / 2 * 3));
        let units = body.as_chunks::<2>().0.iter().map(|&c| from(c));
        for c in char::decode_utf16(units) {
            s.push(c.map_err(|_| unsupported())?);
        }
        Ok(s)
    };

    if let Some(body) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        std::str::from_utf8(body).map(|s| Zeroizing::new(s.to_owned())).map_err(|_| unsupported())
    } else if let Some(body) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        decode16(body, u16::from_le_bytes)
    } else if let Some(body) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        decode16(body, u16::from_be_bytes)
    } else {
        std::str::from_utf8(bytes).map(|s| Zeroizing::new(s.to_owned())).map_err(|_| unsupported())
    }
}

/// Reads a whole file into a buffer that is wiped on drop.
pub fn read_file(path: &Path, max_bytes: u64) -> Result<Zeroizing<Vec<u8>>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Cannot open file: {e}"))?;
    if meta.len() > max_bytes {
        return Err(format!("File is too large (max {} MB).", max_bytes / 1024 / 1024));
    }
    std::fs::read(path).map(Zeroizing::new).map_err(|e| format!("Cannot read file: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_encodings() {
        assert_eq!(decode_text(b"\xEF\xBB\xBFciao").unwrap().as_str(), "ciao");
        assert_eq!(decode_text(b"\xFF\xFEc\0i\0").unwrap().as_str(), "ci");
        assert_eq!(decode_text(b"\xFE\xFF\0c\0i").unwrap().as_str(), "ci");
        assert!(decode_text(b"\xFF\xFF\xFF").is_err());
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_of(Path::new("a.JSON")), Some(FileKind::Text));
        assert_eq!(kind_of(Path::new("a.jpeg")), Some(FileKind::Image));
        assert_eq!(kind_of(Path::new("a.exe")), None);
    }
}
