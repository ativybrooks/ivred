//! Keyboard state egui doesn't report.

use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL};

/// Caps Lock's toggle state (the low bit of `GetKeyState`).
pub fn caps_lock_on() -> bool {
    // SAFETY: GetKeyState only reads the calling thread's keyboard state.
    unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) & 1 == 1 }
}
