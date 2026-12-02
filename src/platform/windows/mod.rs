mod capture;
mod clipboard;
mod dialog;
mod ocr;

pub use capture::set_capture_protection;
pub use clipboard::{clipboard_image, clipboard_text, copy_image, copy_text};
pub use dialog::{pick_open_file, pick_save_file};
pub use ocr::ocr;
