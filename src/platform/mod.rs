//! Platform services. Everything OS-specific sits behind these functions so
//! other platforms can be added by implementing the same module.
//!
//! v1 implements Windows only; other targets get stubs that report the
//! feature as unavailable.

use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as imp;

#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
use self::unsupported as imp;

/// Native window handle as an integer (HWND on Windows), 0 if unknown.
pub type WindowId = isize;

pub struct FileFilter {
    pub name: &'static str,
    /// Extensions without the dot.
    pub extensions: &'static [&'static str],
}

/// Shows an Open dialog. The selection is not added to the OS "recent files".
pub fn pick_open_file(owner: WindowId, filters: &[FileFilter]) -> Option<PathBuf> {
    imp::pick_open_file(owner, filters)
}

/// Reads text from the clipboard, if there is any.
pub fn clipboard_text(owner: WindowId) -> Result<Option<Zeroizing<String>>, String> {
    imp::clipboard_text(owner)
}

/// Reads an image from the clipboard as encoded file bytes (PNG or BMP),
/// ready for [`crate::raster::decode_image`].
pub fn clipboard_image(owner: WindowId) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
    imp::clipboard_image(owner)
}

/// Runs offline OCR using the user's profile languages. Blocking: call it
/// from a worker thread. Boxes are returned in `image` pixel coordinates.
pub fn ocr(image: &crate::raster::Rgba) -> Result<crate::ocr::OcrPage, crate::ocr::OcrError> {
    imp::ocr(image, crate::ocr::Passes::Full)
}

/// [`ocr`] with a chosen number of passes. Safe to call from several
/// threads at once: each call uses its own engine.
pub fn ocr_with(
    image: &crate::raster::Rgba,
    passes: crate::ocr::Passes,
) -> Result<crate::ocr::OcrPage, crate::ocr::OcrError> {
    imp::ocr(image, passes)
}

/// Encrypts `plain` so only the current Windows user can decrypt it
/// (DPAPI on Windows). Used for the My info file only.
pub fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    imp::protect(plain)
}

/// Reverses [`protect`].
pub fn unprotect(sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    imp::unprotect(sealed)
}

/// Whether Caps Lock is on, for the warning under password fields.
pub fn caps_lock_on() -> bool {
    imp::caps_lock_on()
}

/// Fills `buf` with cryptographically secure random bytes from the OS.
pub fn random(buf: &mut [u8]) -> Result<(), String> {
    imp::random(buf)
}

/// Shows a Save dialog starting in `folder` with `file_name` filled in.
/// Returns the chosen path and the index of the chosen filter. Not added to
/// the OS "recent files".
pub fn pick_save_file(
    owner: WindowId,
    filters: &[FileFilter],
    selected: usize,
    folder: Option<&Path>,
    file_name: &str,
) -> Option<(PathBuf, usize)> {
    imp::pick_save_file(owner, filters, selected, folder, file_name)
}

/// Copies text, kept out of clipboard history, cloud sync and monitors.
pub fn copy_text(owner: WindowId, text: &str) -> Result<(), String> {
    imp::copy_text(owner, text)
}

/// Copies an image (PNG bytes plus raw pixels for apps that want a bitmap),
/// kept out of clipboard history, cloud sync and monitors.
pub fn copy_image(owner: WindowId, png: &[u8], image: &crate::raster::Rgba) -> Result<(), String> {
    imp::copy_image(owner, png, image.width, image.height, &image.pixels)
}

/// What capture protection actually achieved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureProtection {
    /// The window is invisible to screenshots, recordings and screen sharing.
    Excluded,
    /// Older Windows (before 10 2004): the window shows as a black rectangle.
    Blackout,
    Off,
    /// The OS refused both modes.
    Unavailable,
}

/// Sets the window's title-bar and taskbar icons from the exe's icon
/// resource at the exact sizes for the current DPI.
pub fn set_window_icon(owner: WindowId) {
    imp::set_window_icon(owner)
}

/// Live mode: visible windows of other apps, with their titles.
pub fn list_windows() -> Vec<(WindowId, String)> {
    imp::list_windows()
}

/// Live mode: a window's current pixels, or None if it can't be captured.
pub fn capture_window(id: WindowId) -> Option<crate::raster::Rgba> {
    imp::capture_window(id)
}

/// What a window reports about its own text (Live mode), in client pixels.
#[derive(Default, Debug, Clone)]
pub struct TextLayout {
    /// Boxes over the values picked from the window's text.
    pub values: Vec<crate::raster::PixelRect>,
    /// Controls (buttons, tabs, menu items, labels) whose whole text the
    /// window reported: OCR need not guess at what they show.
    pub known: Vec<crate::raster::PixelRect>,
}

/// Live mode: reads a window's text through the OS accessibility interface.
/// Create it on the thread that uses it.
pub struct WindowText(imp::WindowText);

impl WindowText {
    pub fn new(id: WindowId) -> Option<Self> {
        imp::WindowText::new(id).map(Self)
    }

    /// Boxes over the parts of the window's visible text that `find` picks
    /// (byte ranges of the text it is given), and the areas whose text is known.
    pub fn read(&self, find: &dyn Fn(&str) -> Vec<std::ops::Range<usize>>) -> TextLayout {
        self.0.read(find)
    }
}

/// Turns capture protection on or off for the app window.
pub fn set_capture_protection(owner: WindowId, on: bool) -> CaptureProtection {
    imp::set_capture_protection(owner, on)
}

/// How Windows is set to look: app mode, high contrast and text size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Appearance {
    /// "Choose your app mode" is Dark.
    pub dark: bool,
    /// A high-contrast theme is on: its system colours.
    pub high_contrast: Option<crate::tokens::SystemColors>,
    /// Settings > Accessibility > Text size, 1.0 to 2.25.
    pub text_scale: f32,
}

/// Reads the current [`Appearance`]. Cheap enough to call every second or so.
pub fn appearance() -> Appearance {
    imp::appearance()
}
