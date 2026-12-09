//! Live mode: the windows the user can mirror, and capturing one.

use super::super::WindowId;
use crate::raster::Rgba;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PW_CLIENTONLY, PrintWindow};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClientRect, GetWindow, GetWindowLongW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, PW_RENDERFULLCONTENT, WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;
use zeroize::Zeroizing;

/// Larger windows are not captured (and the mirror pauses): OCR would be
/// too slow to keep up.
const MAX_SIDE: i32 = 4096;

/// Visible top-level windows of other apps, with their titles.
pub fn list_windows() -> Vec<(WindowId, String)> {
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the Vec passed below, alive for the whole call.
        let out = unsafe { &mut *(out.0 as *mut Vec<(WindowId, String)>) };
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let tool = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
            if IsWindowVisible(hwnd).as_bool() && !tool && !owned && pid != GetCurrentProcessId() {
                let mut buf = [0u16; 256];
                let n = GetWindowTextW(hwnd, &mut buf) as usize;
                let title = String::from_utf16_lossy(&buf[..n]);
                if !title.trim().is_empty() {
                    out.push((hwnd.0 as WindowId, title));
                }
            }
        }
        true.into()
    }
    let mut out: Vec<(WindowId, String)> = Vec::new();
    // SAFETY: the callback only runs during EnumWindows.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// The window's client area as it draws itself (also when covered by other
/// windows), or None if it is gone, minimised, empty or too large.
pub fn capture_window(id: WindowId) -> Option<Rgba> {
    let hwnd = HWND(id as *mut _);
    // SAFETY: every handle created here is released before returning; a
    // stale HWND makes the calls fail, not crash.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r).ok()?;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 || w > MAX_SIDE || h > MAX_SIDE {
            return None;
        }
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        let printed = PrintWindow(hwnd, mem, PRINT_WINDOW_FLAGS(PW_CLIENTONLY.0 | PW_RENDERFULLCONTENT)).as_bool();
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = Zeroizing::new(vec![0u8; (w * h * 4) as usize]);
        let rows = GetDIBits(mem, bmp, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if !printed || rows != h {
            return None;
        }
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        Some(Rgba { width: w as u32, height: h as u32, pixels: px })
    }
}
