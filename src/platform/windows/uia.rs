//! Live mode: the text a window shows, as the window itself reports it
//! through UI Automation (Notepad, browsers, terminals, most Windows apps).
//! Exact where OCR guesses; Live mode uses it on top of OCR, never instead.

use super::super::{TextLayout, WindowId};
use crate::raster::PixelRect;
use std::ops::Range;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, SAFEARRAY,
};
use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetUBound, SafeArrayUnaccessData};
use windows::Win32::UI::Accessibility::*;
use windows::core::{BSTR, Interface};

/// Longest wait for one answer from the window's app (ms): a hung app must
/// not hold up the mirror for long (it then shows the last redacted frame).
const TIMEOUT_MS: u32 = 400;

/// Controls whose name is the text they show, on one or two lines.
const LABELLED: [UIA_CONTROLTYPE_ID; 12] = [
    UIA_ButtonControlTypeId,
    UIA_TabItemControlTypeId,
    UIA_MenuItemControlTypeId,
    UIA_SplitButtonControlTypeId,
    UIA_TextControlTypeId,
    UIA_HyperlinkControlTypeId,
    UIA_ListItemControlTypeId,
    UIA_TreeItemControlTypeId,
    UIA_DataItemControlTypeId,
    UIA_HeaderItemControlTypeId,
    UIA_CheckBoxControlTypeId,
    UIA_RadioButtonControlTypeId,
];

pub struct WindowText {
    uia: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    all: IUIAutomationCondition,
    hwnd: HWND,
}

impl WindowText {
    /// None if UI Automation is not available. Call on the thread that uses it.
    pub fn new(id: WindowId) -> Option<Self> {
        // SAFETY: plain COM calls; the objects are released on drop.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            if let Ok(u2) = uia.cast::<IUIAutomation2>() {
                let _ = u2.SetConnectionTimeout(TIMEOUT_MS);
                let _ = u2.SetTransactionTimeout(TIMEOUT_MS);
            }
            let cache = uia.CreateCacheRequest().ok()?;
            for p in [UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_BoundingRectanglePropertyId] {
                cache.AddProperty(p).ok()?;
            }
            cache.AddPattern(UIA_TextPatternId).ok()?;
            let all = uia.CreateTrueCondition().ok()?;
            Some(Self { uia, cache, all, hwnd: HWND(id as *mut _) })
        }
    }

    /// Where the parts of the window's text that `find` picks are, and the
    /// areas whose text the window reported, in client pixels. Whatever
    /// fails is left out: OCR still reads the frame.
    pub fn read(&self, find: &dyn Fn(&str) -> Vec<Range<usize>>) -> TextLayout {
        let mut out = TextLayout::default();
        // SAFETY: COM calls on live objects; SAFEARRAYs are destroyed after use.
        unsafe {
            let mut origin = POINT::default();
            if !ClientToScreen(self.hwnd, &mut origin).as_bool() {
                return out;
            }
            let to_client = |l: f64, t: f64, w: f64, h: f64| {
                PixelRect::new((l - f64::from(origin.x)) as f32, (t - f64::from(origin.y)) as f32, w as f32, h as f32)
            };
            let Ok(root) = self.uia.ElementFromHandle(self.hwnd) else { return out };
            let Ok(found) = root.FindAllBuildCache(TreeScope_Subtree, &self.all, &self.cache) else { return out };
            for i in 0..found.Length().unwrap_or(0) {
                let Ok(e) = found.GetElement(i) else { continue };
                let Ok(r) = e.CachedBoundingRectangle() else { continue };
                if r.right <= r.left || r.bottom <= r.top {
                    continue; // off screen or hidden
                }
                let rect = |r: RECT| {
                    to_client(r.left.into(), r.top.into(), (r.right - r.left).into(), (r.bottom - r.top).into())
                };
                if let Ok(kind) = e.CachedControlType()
                    && LABELLED.contains(&kind)
                {
                    let name = e.CachedName().map(|n| String::from_utf16_lossy(&n)).unwrap_or_default();
                    // The whole control: its name is short and its text is all there is.
                    if !find(&name).is_empty() {
                        out.values.push(rect(r));
                    }
                    if !name.trim().is_empty() {
                        out.known.push(rect(r));
                    }
                }
                if let Ok(text) = e.GetCachedPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
                    self.read_text(&text, find, &to_client, &mut out);
                }
            }
        }
        out
    }

    /// Boxes of what `find` picks in a text control's visible text.
    unsafe fn read_text(
        &self,
        text: &IUIAutomationTextPattern,
        find: &dyn Fn(&str) -> Vec<Range<usize>>,
        to_client: &dyn Fn(f64, f64, f64, f64) -> PixelRect,
        out: &mut TextLayout,
    ) {
        // SAFETY: see `read`.
        unsafe {
            let Ok(ranges) = text.GetVisibleRanges() else { return };
            for i in 0..ranges.Length().unwrap_or(0) {
                let Ok(range) = ranges.GetElement(i) else { continue };
                let Ok(all) = range.GetText(-1) else { continue };
                let all = zeroize::Zeroizing::new(String::from_utf16_lossy(&all));
                for m in find(&all) {
                    let value = &all[m.clone()];
                    // The n-th copy of the value is the one found (FindText finds the first).
                    let nth = all[..m.start].matches(value).count();
                    let Ok(mut from) = range.Clone() else { continue };
                    let needle = BSTR::from(value);
                    let mut hit = None;
                    for _ in 0..=nth {
                        hit = from.FindText(&needle, false, false).ok();
                        let Some(h) = &hit else { break };
                        let Ok(next) = range.Clone() else { break };
                        if next
                            .MoveEndpointByRange(TextPatternRangeEndpoint_Start, h, TextPatternRangeEndpoint_End)
                            .is_err()
                        {
                            break;
                        }
                        from = next;
                    }
                    if let Some(h) = hit {
                        out.values.extend(
                            rects(h.GetBoundingRectangles().ok()).into_iter().map(|[l, t, w, h]| to_client(l, t, w, h)),
                        );
                    }
                }
            }
        }
    }
}

/// The (left, top, width, height) quadruples in a SAFEARRAY of doubles, which
/// it destroys.
unsafe fn rects(sa: Option<*mut SAFEARRAY>) -> Vec<[f64; 4]> {
    let Some(sa) = sa.filter(|p| !p.is_null()) else { return Vec::new() };
    // SAFETY: `sa` is a one-dimensional SAFEARRAY of f64 from UI Automation.
    unsafe {
        let mut out = Vec::new();
        if let Ok(ub) = SafeArrayGetUBound(sa, 1) {
            let mut data = std::ptr::null_mut();
            if SafeArrayAccessData(sa, &mut data).is_ok() {
                let v = std::slice::from_raw_parts(data as *const f64, (ub + 1).max(0) as usize);
                out = v.as_chunks::<4>().0.to_vec();
                let _ = SafeArrayUnaccessData(sa);
            }
        }
        let _ = SafeArrayDestroy(sa);
        out
    }
}
