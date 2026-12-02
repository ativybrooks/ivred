//! Keeping the window out of screenshots, screen recordings and screen
//! sharing (SetWindowDisplayAffinity).

use super::super::{CaptureProtection, WindowId};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR, WDA_NONE,
};

pub fn set_capture_protection(owner: WindowId, on: bool) -> CaptureProtection {
    if owner == 0 {
        return CaptureProtection::Unavailable;
    }
    let hwnd = HWND(owner as *mut _);
    // SAFETY: the HWND is our own top-level window.
    unsafe {
        if !on {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE);
            return CaptureProtection::Off;
        }
        // WDA_EXCLUDEFROMCAPTURE needs Windows 10 2004+; older versions
        // reject it, and WDA_MONITOR (window shows as black) is the fallback.
        if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_ok() {
            CaptureProtection::Excluded
        } else if SetWindowDisplayAffinity(hwnd, WDA_MONITOR).is_ok() {
            CaptureProtection::Blackout
        } else {
            CaptureProtection::Unavailable
        }
    }
}
