//! Windows.Media.Ocr: built into Windows 10/11, fully offline.
//!
//! The engine is created from the user's profile languages. This module
//! only performs single recognitions; the multi-pass logic is in
//! `crate::ocr::recognize_robust`. Pixel copies handed to WinRT are
//! overwritten with zeros once recognition is done.

use crate::ocr::{OcrError, OcrPage, OcrWord, Passes, Recognizer};
use crate::raster::{PixelRect, Rgba};
use windows::Graphics::Imaging::{BitmapBufferAccessMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::Buffer;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::WinRT::{IBufferByteAccess, IMemoryBufferByteAccess};
use windows::core::Interface;
use zeroize::{Zeroize, Zeroizing};

fn failed(e: windows::core::Error) -> OcrError {
    OcrError::Failed(e.message())
}

struct WinOcr {
    engine: OcrEngine,
    language: String,
    max: u32,
}

/// Each call creates its own engine, so calls on different threads never
/// share one.
pub fn ocr(img: &Rgba, passes: Passes) -> Result<OcrPage, OcrError> {
    // SAFETY: initialises COM for this worker thread; harmless if already done.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };

    // Fails (or returns null) when no profile language has an OCR pack.
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| OcrError::NoLanguage)?;
    let language = engine.RecognizerLanguage().and_then(|l| l.LanguageTag()).map_err(failed)?.to_string_lossy();
    let max = OcrEngine::MaxImageDimension().map_err(failed)?;
    crate::ocr::recognize(&WinOcr { engine, language, max }, img, passes)
}

impl Recognizer for WinOcr {
    fn language(&self) -> String {
        self.language.clone()
    }

    fn max_dimension(&self) -> u32 {
        self.max
    }

    fn recognize(&self, img: &Rgba) -> Result<Vec<Vec<OcrWord>>, OcrError> {
        let bgra = to_bgra_on_white(img);

        // SAFETY: the WinRT buffer is created with `bgra.len()` bytes of capacity
        // and we write exactly that many; it is wiped before being released.
        let bitmap = unsafe {
            let buffer = Buffer::Create(bgra.len() as u32).map_err(failed)?;
            let ptr = buffer.cast::<IBufferByteAccess>().and_then(|a| a.Buffer()).map_err(failed)?;
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), ptr, bgra.len());
            buffer.SetLength(bgra.len() as u32).map_err(failed)?;
            let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
                &buffer,
                BitmapPixelFormat::Bgra8,
                img.width as i32,
                img.height as i32,
            );
            std::ptr::write_bytes(ptr, 0, bgra.len());
            bitmap.map_err(failed)?
        };

        let result = self.engine.RecognizeAsync(&bitmap).and_then(|op| op.join());
        wipe_bitmap(&bitmap);
        let result = result.map_err(failed)?;

        // On skewed text the engine deskews internally and reports word
        // boxes in the deskewed frame; map them back onto the real pixels.
        let angle = result.TextAngle().and_then(|a| a.Value()).unwrap_or(0.0) as f32;
        let mut lines = Vec::new();
        for line in result.Lines().map_err(failed)? {
            let mut words = Vec::new();
            for word in line.Words().map_err(failed)? {
                let r = word.BoundingRect().map_err(failed)?;
                let mut text = word.Text().map_err(failed)?.to_string_lossy();
                let rect = PixelRect::new(r.X, r.Y, r.Width, r.Height);
                words.push(OcrWord {
                    text: Zeroizing::new(text.clone()),
                    rect: crate::ocr::unskew(rect, angle, img.width as f32, img.height as f32),
                });
                text.zeroize();
            }
            if !words.is_empty() {
                lines.push(words);
            }
        }
        Ok(lines)
    }
}

/// Converts RGBA to opaque BGRA, compositing transparent pixels onto white
/// (OCR expects dark text on a light page).
fn to_bgra_on_white(img: &Rgba) -> Zeroizing<Vec<u8>> {
    let mut px = img.pixels.clone();
    for p in px.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        let blend = |c: u8| ((u32::from(c) * a + 255 * (255 - a)) / 255) as u8;
        let (r, g, b) = (blend(p[0]), blend(p[1]), blend(p[2]));
        p.copy_from_slice(&[b, g, r, 255]);
    }
    px
}

/// Overwrites the SoftwareBitmap's pixel memory with zeros.
fn wipe_bitmap(bitmap: &SoftwareBitmap) {
    let Ok(locked) = bitmap.LockBuffer(BitmapBufferAccessMode::Write) else { return };
    let Ok(reference) = locked.CreateReference() else { return };
    if let Ok(access) = reference.cast::<IMemoryBufferByteAccess>() {
        let mut ptr = std::ptr::null_mut();
        let mut cap = 0u32;
        // SAFETY: GetBuffer yields a pointer valid for `cap` bytes while the
        // reference is alive.
        unsafe {
            if access.GetBuffer(&mut ptr, &mut cap).is_ok() && !ptr.is_null() {
                std::ptr::write_bytes(ptr, 0, cap as usize);
            }
        }
    }
    let _ = reference.Close();
    let _ = locked.Close();
}
