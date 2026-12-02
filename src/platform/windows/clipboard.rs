//! Win32 clipboard access (text and images).
//!
//! Everything ivred copies is marked so Windows keeps it out of clipboard
//! history (Win+V), cloud clipboard sync, and clipboard monitoring apps:
//! - "ExcludeClipboardContentFromMonitorProcessing" (presence is enough)
//! - "CanIncludeInClipboardHistory" = 0
//! - "CanUploadToCloudClipboard" = 0

use super::super::WindowId;
use windows::Win32::Foundation::GlobalFree;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
use windows::core::w;
use zeroize::Zeroizing;

/// Closes the clipboard when dropped.
struct Opened;

impl Opened {
    fn open(owner: WindowId) -> Result<Self, String> {
        let hwnd = (owner != 0).then_some(HWND(owner as *mut _));
        // SAFETY: OpenClipboard has no pointer arguments besides the HWND.
        unsafe { OpenClipboard(hwnd) }.map_err(|e| format!("Clipboard is busy: {e}"))?;
        Ok(Self)
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: we opened the clipboard in `open`.
        let _ = unsafe { CloseClipboard() };
    }
}

pub fn clipboard_text(owner: WindowId) -> Result<Option<Zeroizing<String>>, String> {
    let format = u32::from(CF_UNICODETEXT.0);
    // SAFETY: format query only.
    if unsafe { IsClipboardFormatAvailable(format) }.is_err() {
        return Ok(None);
    }
    let _guard = Opened::open(owner)?;
    // SAFETY: the clipboard is open; the handle stays valid until CloseClipboard.
    // The locked memory is read only within its GlobalSize.
    unsafe {
        let handle: HANDLE = GetClipboardData(format).map_err(|e| format!("Cannot read clipboard: {e}"))?;
        let hglobal = HGLOBAL(handle.0);
        let ptr = GlobalLock(hglobal) as *const u16;
        if ptr.is_null() {
            return Ok(None);
        }
        let max_units = GlobalSize(hglobal) / 2;
        let units = std::slice::from_raw_parts(ptr, max_units);
        let len = units.iter().position(|&u| u == 0).unwrap_or(max_units);
        let mut text = Zeroizing::new(String::with_capacity(len * 3));
        for c in char::decode_utf16(units[..len].iter().copied()) {
            text.push(c.unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        let _ = GlobalUnlock(hglobal);
        Ok(Some(text))
    }
}

/// Copies the raw bytes of a clipboard format (clipboard must be open).
///
/// # Safety
/// The clipboard must be open on this thread.
unsafe fn read_global(format: u32) -> Option<Zeroizing<Vec<u8>>> {
    // SAFETY: caller holds the clipboard open; memory is read within GlobalSize.
    unsafe {
        let handle = GetClipboardData(format).ok()?;
        let hglobal = HGLOBAL(handle.0);
        let ptr = GlobalLock(hglobal) as *const u8;
        if ptr.is_null() {
            return None;
        }
        let bytes = Zeroizing::new(std::slice::from_raw_parts(ptr, GlobalSize(hglobal)).to_vec());
        let _ = GlobalUnlock(hglobal);
        Some(bytes)
    }
}

/// Prefers the registered "PNG" format (browsers, Office, Snipping Tool),
/// falling back to CF_DIB wrapped in a BMP file header.
pub fn clipboard_image(owner: WindowId) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    // SAFETY: plain format queries/registration.
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    let dib = u32::from(CF_DIB.0);
    // SAFETY: format queries only.
    let (has_png, has_dib) =
        unsafe { (png != 0 && IsClipboardFormatAvailable(png).is_ok(), IsClipboardFormatAvailable(dib).is_ok()) };
    if !has_png && !has_dib {
        return Ok(None);
    }
    let _guard = Opened::open(owner)?;
    // SAFETY: clipboard is open (guard).
    if has_png && let Some(bytes) = unsafe { read_global(png) } {
        return Ok(Some(bytes));
    }
    // SAFETY: clipboard is open (guard).
    let Some(dib_bytes) = (unsafe { read_global(dib) }) else { return Ok(None) };
    Ok(dib_to_bmp(&dib_bytes))
}

/// Prepends a BITMAPFILEHEADER so the BMP decoder can read a packed DIB.
fn dib_to_bmp(dib: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let u32_at = |o: usize| dib.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")));
    let header_size = u32_at(0)?;
    let bit_count = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let compression = u32_at(16)?;
    let colors_used = u32_at(32)?;
    // BI_BITFIELDS with a plain BITMAPINFOHEADER stores 3 masks after it.
    let masks = if compression == 3 && header_size == 40 { 12 } else { 0 };
    let entries = if colors_used > 0 {
        colors_used
    } else if bit_count <= 8 {
        1u32 << bit_count
    } else {
        0
    };
    let palette = entries * 4;
    let offset = 14 + header_size + masks + palette;

    let mut out = Zeroizing::new(Vec::with_capacity(14 + dib.len()));
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((14 + dib.len()) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

/// Puts `bytes` on the clipboard.
///
/// # Safety
/// The clipboard must be open on this thread and emptied by us.
unsafe fn set_global(format: u32, bytes: &[u8]) -> Result<(), String> {
    let err = |e: windows::core::Error| format!("Cannot write to the clipboard: {e}");
    // SAFETY: we allocate, fill within the allocation, and hand ownership to
    // the clipboard; on failure we free it ourselves.
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)).map_err(err)?;
        let ptr = GlobalLock(mem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(Some(mem));
            return Err("Cannot write to the clipboard: out of memory".into());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        let _ = GlobalUnlock(mem);
        if let Err(e) = SetClipboardData(format, Some(HANDLE(mem.0))) {
            let _ = GlobalFree(Some(mem));
            return Err(err(e));
        }
    }
    Ok(())
}

/// Opens and empties the clipboard, then adds the privacy formats.
fn open_for_writing(owner: WindowId) -> Result<Opened, String> {
    let guard = Opened::open(owner)?;
    // SAFETY: clipboard is open (guard); format names are static strings.
    unsafe {
        EmptyClipboard().map_err(|e| format!("Cannot write to the clipboard: {e}"))?;
        let zero = 0u32.to_le_bytes();
        for name in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("CanIncludeInClipboardHistory"),
            w!("CanUploadToCloudClipboard"),
        ] {
            let format = RegisterClipboardFormatW(name);
            if format != 0 {
                set_global(format, &zero)?;
            }
        }
    }
    Ok(guard)
}

pub fn copy_text(owner: WindowId, text: &str) -> Result<(), String> {
    let mut units: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(text.len() * 2 + 2));
    for u in text.encode_utf16().chain(std::iter::once(0)) {
        units.extend_from_slice(&u.to_le_bytes());
    }
    let _guard = open_for_writing(owner)?;
    // SAFETY: clipboard is open (guard).
    unsafe { set_global(u32::from(CF_UNICODETEXT.0), &units) }
}

/// Copies an image as both "PNG" (keeps transparency, preferred by most
/// apps) and CF_DIB (understood by everything).
pub fn copy_image(owner: WindowId, png: &[u8], width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    // Packed DIB: BITMAPINFOHEADER + bottom-up 32-bit BGRA rows.
    let mut dib: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(40 + rgba.len()));
    for v in [40u32, width, height] {
        dib.extend_from_slice(&v.to_le_bytes());
    }
    dib.extend_from_slice(&1u16.to_le_bytes()); // planes
    dib.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&(rgba.len() as u32).to_le_bytes());
    dib.extend_from_slice(&[0; 16]); // resolution, palette
    let stride = width as usize * 4;
    for row in rgba.chunks_exact(stride).rev() {
        for p in row.as_chunks::<4>().0 {
            dib.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }

    let _guard = open_for_writing(owner)?;
    // SAFETY: clipboard is open (guard); format name is a static string.
    unsafe {
        let png_format = RegisterClipboardFormatW(w!("PNG"));
        if png_format != 0 {
            set_global(png_format, png)?;
        }
        set_global(u32::from(CF_DIB.0), &dib)
    }
}
