mod appearance;
mod capture;
mod clipboard;
mod dialog;
mod dpapi;
mod icon;
mod keyboard;
mod ocr;
mod random;

pub use appearance::appearance;
pub use capture::set_capture_protection;
pub use clipboard::{clipboard_image, clipboard_text, copy_image, copy_text};
pub use dialog::{pick_open_file, pick_save_file};
pub use dpapi::{protect, unprotect};
pub use icon::set_window_icon;
pub use keyboard::caps_lock_on;
pub use ocr::ocr;
pub use random::random;
