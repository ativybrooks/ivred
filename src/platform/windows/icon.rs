//! Window icons from the exe's own icon resource.
//!
//! Setting the icon from one RGBA image makes Windows shrink it for the title
//! bar; loading the resource at the exact sizes picks the hand-tuned 16-32 px
//! frames from assets/icon.ico instead.

use super::super::WindowId;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, SM_CXICON, SM_CXSMICON, SendMessageW, WM_SETICON,
};
use windows::core::PCWSTR;

/// Resource id of the icon group written by build.rs.
const ICON_ID: usize = 1;

pub fn set_window_icon(owner: WindowId) {
    if owner == 0 {
        return;
    }
    let hwnd = HWND(owner as *mut _);
    // SAFETY: plain Win32 calls on our own top-level window and module; the
    // resource name is an integer id (MAKEINTRESOURCE). The icon handles live
    // as long as the window, so they are intentionally not destroyed.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return };
        let dpi = GetDpiForWindow(hwnd);
        for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            let size = GetSystemMetricsForDpi(metric, dpi);
            let name = PCWSTR(ICON_ID as *const u16);
            if let Ok(icon) = LoadImageW(Some(module.into()), name, IMAGE_ICON, size, size, LR_DEFAULTCOLOR) {
                SendMessageW(hwnd, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(icon.0 as isize)));
            }
        }
    }
}
