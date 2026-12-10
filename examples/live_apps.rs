//! Live mode on real apps: Notepad, a browser text box, a terminal.
//!
//! Open a file with the made-up values below (`tools/live_apps.ps1` writes
//! and opens it), then:
//!
//!   cargo run --release --example live_apps -- <title part> [ocr|both] [rounds]
//!
//! For each value it puts the caret right before, inside and right after it,
//! and selects all of it, part of it, and across it into the next line
//! (through UI Automation, as a user would with the mouse). After each step
//! it takes three frames a caret blink apart and runs them through Live
//! mode (`ocr`: OCR alone; `both`: OCR and the window's own text, as the app
//! does). The window's own report of where each value is, read right before
//! and after the capture, is the truth: a value with more than a speck of
//! its ink shown in the mirror is a leak.

#[cfg(windows)]
fn main() {
    apps::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

#[cfg(windows)]
mod apps {
    use ivred::detect::Registry;
    use ivred::platform::{TextLayout, WindowText};
    use ivred::raster::{PixelRect, Rgba};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Ole::{
        SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetUBound, SafeArrayUnaccessData,
    };
    use windows::Win32::UI::Accessibility::*;
    use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    use windows::core::BSTR;

    /// The made-up values in the test file (tools/live_apps.ps1).
    pub const VALUES: [&str; 8] = [
        "IT60 X054 2811 1010 0000 0123 456",
        "mario.rossi.fake@example.com",
        "+39 333 123 4567",
        "4111 1111 1111 1111",
        "ghp_a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2",
        "RSSMRA85T10A562S",
        "192.168.10.20",
        "giulia.ferraresi@example.org",
    ];

    struct Doc {
        hwnd: HWND,
        text: IUIAutomationTextPattern,
    }

    fn doc(hwnd: HWND) -> Doc {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).expect("UIA");
            let root = uia.ElementFromHandle(hwnd).expect("element");
            // Browsers build their tree once asked: ask a few times.
            for _ in 0..10 {
                let all = root.FindAll(TreeScope_Subtree, &uia.CreateTrueCondition().unwrap()).expect("tree");
                // The text control holding the values.
                for i in 0..all.Length().unwrap() {
                    let e = all.GetElement(i).unwrap();
                    if let Ok(text) = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                        && let Ok(r) = text.DocumentRange()
                        && r.GetText(-1).map(|t| String::from_utf16_lossy(&t).contains(VALUES[0])).unwrap_or(false)
                    {
                        return Doc { hwnd, text };
                    }
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            panic!("no text control with the test values");
        }
    }

    impl Doc {
        fn find(&self, v: &str) -> Option<IUIAutomationTextRange> {
            unsafe { self.text.DocumentRange().ok()?.FindText(&BSTR::from(v), false, false).ok() }
        }

        /// Where each value is on screen, in client pixels.
        fn truth(&self) -> Vec<(&'static str, PixelRect)> {
            let mut o = POINT::default();
            unsafe {
                let _ = ClientToScreen(self.hwnd, &mut o);
            }
            let mut out = Vec::new();
            for v in VALUES {
                let Some(r) = self.find(v) else { continue };
                let sa = unsafe { r.GetBoundingRectangles() }.unwrap_or(std::ptr::null_mut());
                if sa.is_null() {
                    continue;
                }
                unsafe {
                    let n = SafeArrayGetUBound(sa, 1).unwrap_or(-1) + 1;
                    let mut p = std::ptr::null_mut();
                    if n > 0 && SafeArrayAccessData(sa, &mut p).is_ok() {
                        let d = std::slice::from_raw_parts(p as *const f64, n as usize);
                        for q in d.as_chunks::<4>().0 {
                            let r = PixelRect::new(
                                q[0] as f32 - o.x as f32,
                                q[1] as f32 - o.y as f32,
                                q[2] as f32,
                                q[3] as f32,
                            );
                            // Some apps add a 1-px rectangle for the line end.
                            if r.w >= 3.0 {
                                out.push((v, r));
                            }
                        }
                        let _ = SafeArrayUnaccessData(sa);
                    }
                    let _ = SafeArrayDestroy(sa);
                }
            }
            out
        }

        /// Puts the caret or selection for step `k` on value `v`.
        fn step(&self, v: &str, k: usize) -> Option<&'static str> {
            let r = self.find(v)?;
            let chars = v.chars().count() as i32;
            unsafe {
                let s = r.Clone().ok()?;
                let start = TextPatternRangeEndpoint_Start;
                let end = TextPatternRangeEndpoint_End;
                let ch = TextUnit_Character;
                let name = match k {
                    0 => {
                        s.MoveEndpointByRange(end, &r, start).ok()?;
                        "caret before"
                    }
                    1 => {
                        s.MoveEndpointByUnit(start, ch, chars / 2).ok()?;
                        s.MoveEndpointByRange(end, &s, start).ok()?;
                        "caret inside"
                    }
                    2 => {
                        s.MoveEndpointByRange(start, &r, end).ok()?;
                        "caret after"
                    }
                    3 => "whole selected",
                    4 => {
                        s.MoveEndpointByUnit(end, ch, -(chars / 2)).ok()?;
                        "first half selected"
                    }
                    5 => {
                        s.MoveEndpointByUnit(start, ch, chars / 3).ok()?;
                        s.MoveEndpointByUnit(end, TextUnit_Line, 1).ok()?;
                        "middle into next line"
                    }
                    _ => {
                        s.MoveEndpointByUnit(start, TextUnit_Line, -1).ok()?;
                        s.MoveEndpointByUnit(end, ch, -(chars / 3)).ok()?;
                        "line above into middle"
                    }
                };
                s.Select().ok()?;
                Some(name)
            }
        }
    }

    /// Share of the value's ink (pixels unlike the commonest colour in its
    /// box) still shown in the mirror.
    fn visible_ink(src: &Rgba, mirror: &Rgba, r: &PixelRect) -> f32 {
        let w = src.width as usize;
        let xs = (r.x.max(0.0) as usize).min(w)..(r.right().max(0.0) as usize).min(w);
        let ys =
            (r.y.max(0.0) as usize).min(src.height as usize)..(r.bottom().max(0.0) as usize).min(src.height as usize);
        let px = src.pixels.as_chunks::<4>().0;
        let mp = mirror.pixels.as_chunks::<4>().0;
        let mut counts = std::collections::HashMap::new();
        for y in ys.clone() {
            for x in xs.clone() {
                *counts.entry(px[y * w + x]).or_insert(0) += 1;
            }
        }
        let Some(bg) = counts.into_iter().max_by_key(|(_, n)| *n).map(|(c, _)| c) else { return 0.0 };
        let (mut ink, mut shown) = (0, 0);
        for y in ys {
            for x in xs.clone() {
                let p = px[y * w + x];
                if (0..3).map(|i| (i32::from(p[i]) - i32::from(bg[i])).abs()).sum::<i32>() > 150 {
                    ink += 1;
                    shown += i32::from(mp[y * w + x][..3] != [0, 0, 0]);
                }
            }
        }
        shown as f32 / ink.max(1) as f32
    }

    pub fn run() {
        let title = std::env::args().nth(1).expect("usage: live_apps <title part> [ocr|both] [rounds]");
        let use_text = std::env::args().nth(2).as_deref() != Some("ocr");
        let rounds: usize = std::env::args().nth(3).and_then(|s| s.parse().ok()).unwrap_or(1);
        let (id, name) =
            ivred::platform::list_windows().into_iter().find(|(_, t)| t.contains(&title)).expect("no such window");
        let hwnd = HWND(id as *mut _);
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
        let d = doc(hwnd);
        let registry = Registry::with_default_rules();
        let reader = WindowText::new(id).expect("UI Automation");
        let find =
            |t: &str| registry.scan(t, ivred::detect::Source::Ocr, |_| true).into_iter().map(|m| m.range).collect();
        let mut mirror = ivred::live::Mirror::new();
        let (mut frames, mut seen, mut leaked, mut torn) = (0, 0, 0, 0);
        let mut times = Vec::new();
        let mut bad: Vec<String> = Vec::new();
        for _ in 0..rounds {
            for v in VALUES {
                for k in 0..7 {
                    let Some(step) = d.step(v, k) else { continue };
                    for _ in 0..3 {
                        std::thread::sleep(Duration::from_millis(270));
                        let t0 = Instant::now();
                        let before = d.truth();
                        let layout = if use_text { reader.read(&find) } else { TextLayout::default() };
                        let Some(img) = ivred::platform::capture_window(id) else { continue };
                        let after = d.truth();
                        if before != after {
                            torn += 1;
                            continue;
                        }
                        let page = ivred::live::ocr_frame(&img).expect("OCR language installed");
                        let f = mirror.redact(&img, &page, &registry, &|_| true, &layout);
                        times.push(t0.elapsed().as_millis());
                        frames += 1;
                        for (value, r) in &before {
                            seen += 1;
                            let share = visible_ink(&img, &f.image, r);
                            if share > 0.02 {
                                leaked += 1;
                                bad.push(format!("{value} ({step}, {:.0}% visible)", share * 100.0));
                                if std::env::var("LIVE_APPS_WORDS").is_ok() {
                                    for (i, pass) in page.passes.iter().enumerate() {
                                        for l in pass.iter().filter(|l| {
                                            l.iter().any(|w| {
                                                w.text.contains("IBAN")
                                                    || w.text.contains("Mail")
                                                    || w.text.contains("token")
                                            })
                                        }) {
                                            let t: Vec<String> = l
                                                .iter()
                                                .map(|w| {
                                                    format!(
                                                        "{}[{:.0},{:.0},{:.0}x{:.0}]",
                                                        w.text.as_str(),
                                                        w.rect.x,
                                                        w.rect.y,
                                                        w.rect.w,
                                                        w.rect.h
                                                    )
                                                })
                                                .collect();
                                            println!("    {step} pass {i}: {}", t.join(" "));
                                        }
                                    }
                                    println!(
                                        "    truth {r:?}; unread {:?}",
                                        page.unread
                                            .iter()
                                            .filter(|u| u.y < r.bottom() + 20.0 && u.bottom() > r.y - 20.0)
                                            .collect::<Vec<_>>()
                                    );
                                }
                                if let Ok(dir) = std::env::var("LIVE_APPS_DUMP") {
                                    let save = |n: &str, px: &[u8]| {
                                        image::RgbaImage::from_raw(img.width, img.height, px.to_vec())
                                            .expect("size")
                                            .save(format!("{dir}/{n}{frames}.png"))
                                            .expect("saved")
                                    };
                                    save("source", &img.pixels);
                                    save("frame", &f.image.pixels);
                                }
                            }
                        }
                    }
                }
            }
        }
        times.sort();
        let p50 = times.get(times.len() / 2).copied().unwrap_or(0);
        println!(
            "| {name} | {} | {frames} | {seen} | {leaked} | {p50} ms |",
            if use_text { "OCR + window text" } else { "OCR only" }
        );
        if torn > 0 {
            println!("(changed during capture, skipped: {torn})");
        }
        bad.sort();
        bad.dedup();
        for b in bad.iter().take(20) {
            println!("  leaked: {b}");
        }
    }
}
