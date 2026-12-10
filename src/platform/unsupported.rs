use super::{FileFilter, WindowId};
use crate::ocr::{OcrError, OcrPage};
use crate::raster::Rgba;
use std::path::PathBuf;
use zeroize::Zeroizing;

pub fn pick_open_file(_owner: WindowId, _filters: &[FileFilter]) -> Option<PathBuf> {
    None
}

pub fn clipboard_text(_owner: WindowId) -> Result<Option<Zeroizing<String>>, String> {
    Err("Clipboard is not supported on this platform yet.".into())
}

pub fn clipboard_image(_owner: WindowId) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    Err("Clipboard is not supported on this platform yet.".into())
}

pub fn ocr(_image: &Rgba, _passes: crate::ocr::Passes) -> Result<OcrPage, OcrError> {
    Err(OcrError::Failed("OCR is not supported on this platform yet".into()))
}

pub fn pick_save_file(
    _owner: WindowId,
    _filters: &[FileFilter],
    _selected: usize,
    _folder: Option<&std::path::Path>,
    _file_name: &str,
) -> Option<(PathBuf, usize)> {
    None
}

pub fn copy_text(_owner: WindowId, _text: &str) -> Result<(), String> {
    Err("Clipboard is not supported on this platform yet.".into())
}

pub fn copy_image(_owner: WindowId, _png: &[u8], _w: u32, _h: u32, _rgba: &[u8]) -> Result<(), String> {
    Err("Clipboard is not supported on this platform yet.".into())
}

pub fn set_window_icon(_owner: WindowId) {}

pub fn list_windows() -> Vec<(WindowId, String)> {
    Vec::new()
}

pub fn capture_window(_id: WindowId) -> Option<crate::raster::Rgba> {
    None
}

pub struct WindowText;

impl WindowText {
    pub fn new(_id: WindowId) -> Option<Self> {
        None
    }

    pub fn read(&self, _find: &dyn Fn(&str) -> Vec<std::ops::Range<usize>>) -> super::TextLayout {
        super::TextLayout::default()
    }
}

pub fn set_capture_protection(_owner: WindowId, _on: bool) -> super::CaptureProtection {
    super::CaptureProtection::Unavailable
}

pub fn protect(_plain: &[u8]) -> Result<Vec<u8>, String> {
    Err("Saving My info is not supported on this platform yet.".into())
}

pub fn unprotect(_sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    Err("Reading My info is not supported on this platform yet.".into())
}

pub fn caps_lock_on() -> bool {
    false
}

pub fn random(_buf: &mut [u8]) -> Result<(), String> {
    Err("Random numbers are not supported on this platform yet.".into())
}

pub fn appearance() -> super::Appearance {
    super::Appearance { dark: false, high_contrast: None, text_scale: 1.0 }
}
