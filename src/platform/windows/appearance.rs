//! Light or dark, high contrast and text size, as set in Windows Settings.

use super::super::Appearance;
use crate::tokens::SystemColors;
use eframe::egui::Color32;
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, GetSysColor, SYS_COLOR_INDEX,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::w;

pub fn appearance() -> Appearance {
    // "Choose your app mode": AppsUseLightTheme is 0 for dark, 1 (or
    // missing, on old Windows) for light.
    let light = dword(w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"), w!("AppsUseLightTheme"));
    // Settings > Accessibility > Text size: 100 to 225 (percent).
    let scale = dword(w!(r"Software\Microsoft\Accessibility"), w!("TextScaleFactor"));
    Appearance {
        dark: light == Some(0),
        high_contrast: high_contrast_on().then(system_colors),
        text_scale: scale.map_or(1.0, |s| (s.clamp(100, 225) as f32) / 100.0),
    }
}

fn dword(key: windows::core::PCWSTR, value: windows::core::PCWSTR) -> Option<u32> {
    let mut data = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the buffer is a u32 and `size` says so.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    r.is_ok().then_some(data)
}

fn high_contrast_on() -> bool {
    let mut hc = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    // SAFETY: `hc` is a HIGHCONTRASTW with cbSize set, as the call requires.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some(&mut hc as *mut HIGHCONTRASTW as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && hc.dwFlags.contains(HCF_HIGHCONTRASTON)
}

fn system_colors() -> SystemColors {
    let c = |i: SYS_COLOR_INDEX| {
        // SAFETY: plain query of a system colour index.
        let v = unsafe { GetSysColor(i) };
        // COLORREF is 0x00BBGGRR.
        Color32::from_rgb(v as u8, (v >> 8) as u8, (v >> 16) as u8)
    };
    SystemColors {
        window: c(COLOR_WINDOW),
        window_text: c(COLOR_WINDOWTEXT),
        highlight: c(COLOR_HIGHLIGHT),
        highlight_text: c(COLOR_HIGHLIGHTTEXT),
        hotlight: c(COLOR_HOTLIGHT),
        gray_text: c(COLOR_GRAYTEXT),
        button_face: c(COLOR_BTNFACE),
        button_text: c(COLOR_BTNTEXT),
    }
}
