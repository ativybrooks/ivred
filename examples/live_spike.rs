//! Live mode spike (v3): can IVRed mirror a window with its sensitive values
//! blacked out, fast enough to use, without ever showing one?
//!
//! It runs the code Live mode ships (`platform::capture_window`,
//! `live::redact_frame`). A test window scrolls fake lines (IBANs, emails, phones, keys mixed with
//! ordinary text). The spike captures it, runs OCR and detection, blacks out
//! every detected value (and every area OCR could not read), and only then
//! hands the frame to the mirror: a frame is never shown with boxes from
//! another frame (fail closed). For each mirrored frame it checks, against
//! the test window's own layout at capture time:
//!   leaked  = a value detected in that frame but not covered in the mirror
//!             (must be 0: this is what fail-closed guarantees)
//!   missed  = a secret fully visible but not detected (recall, as in files)
//! and reports latency (capture to mirror) and throughput.
//!
//!   cargo run --release --example live_spike -- [seconds] [one|full] [flags]
//!   cargo run --release --example live_spike -- [seconds per case] matrix
//!
//! Flags (any of, joined by commas): `select` draws a moving text selection
//! (the system highlight colours, starting and ending mid-line, as a mouse
//! drag does), `dark` a dark theme, `mono` a code font (Consolas, as in
//! Notepad), `indent` indents lines by spaces and tabs, `caret` a blinking
//! caret right before, after or inside values. `matrix` runs every case
//! the rc1 manual test found leaks in, one after the other.

#[cfg(windows)]
fn main() {
    spike::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

#[cfg(windows)]
mod spike {
    use ivred::detect::Registry;
    use ivred::ocr::Passes;
    use ivred::raster::{PixelRect, Rgba};
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    static WIDTH: AtomicI32 = AtomicI32::new(1100);
    static HEIGHT: AtomicI32 = AtomicI32::new(640);
    /// Copies of the text side by side (perf mode fills wide windows).
    static COLUMNS: AtomicI32 = AtomicI32::new(1);
    static SCROLL: AtomicBool = AtomicBool::new(true);

    fn w() -> i32 {
        WIDTH.load(Ordering::SeqCst)
    }

    fn h() -> i32 {
        HEIGHT.load(Ordering::SeqCst)
    }
    const LINE: i32 = 30;
    const FONT_PX: i32 = 20;
    /// Pixels scrolled per tick, ticks per second: a slow chat scroll.
    const STEP: i32 = 6;
    const TICK_MS: u32 = 100;

    static OFFSET: AtomicI32 = AtomicI32::new(0);
    /// The scroll offset of the frame last drawn.
    static PAINTED: AtomicI32 = AtomicI32::new(-1);
    static SOURCE: AtomicIsize = AtomicIsize::new(0);
    static SELECT: AtomicBool = AtomicBool::new(false);
    static DARK: AtomicBool = AtomicBool::new(false);
    static MONO: AtomicBool = AtomicBool::new(false);
    static INDENT: AtomicBool = AtomicBool::new(false);
    static CARET: AtomicBool = AtomicBool::new(false);

    /// Page and text colours (COLORREF, 0x00BBGGRR).
    fn colours() -> (u32, u32) {
        if DARK.load(Ordering::SeqCst) {
            (0x0027_2727, 0x00E6_E6E6)
        } else {
            unsafe { (GetSysColor(COLOR_WINDOW), 0x0078_3C14) }
        }
    }

    /// The caret: the text colour one step off, so the check can tell it from text.
    fn caret_colour() -> u32 {
        colours().1 ^ 0x01
    }

    /// Left edge of line `i`'s text: some lines indented by spaces or a tab.
    fn indent(i: usize) -> i32 {
        20 + if INDENT.load(Ordering::SeqCst) { [0, 36, 72, 18][i % 4] } else { 0 }
    }

    fn font() -> HFONT {
        let face = if MONO.load(Ordering::SeqCst) { w!("Consolas") } else { w!("Segoe UI") };
        unsafe {
            CreateFontW(
                FONT_PX,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                face,
            )
        }
    }

    /// The selection at scroll offset `off`: (first line, first char, last line, end char).
    fn selection(off: i32, lines: &[(String, Option<std::ops::Range<usize>>)]) -> (usize, usize, usize, usize) {
        let k = (off / 48) as usize; // a new selection every 8 ticks
        let first = (k * 7) % lines.len();
        let last = (first + k % 3) % lines.len();
        let a = (k * 13) % lines[first].0.len();
        let b = if first == last {
            a + 1 + (k * 5) % (lines[last].0.len() - a)
        } else {
            1 + (k * 11) % lines[last].0.len()
        };
        (first, a, last, b)
    }

    /// The test window's lines: (text, secret part as a byte range of it).
    fn lines() -> Vec<(String, Option<std::ops::Range<usize>>)> {
        let fake = [
            ("IBAN: ", "IT60 X054 2811 1010 0000 0123 456"),
            ("Mail: ", "mario.rossi.fake@example.com"),
            ("Tel: ", "+39 333 123 4567"),
            ("Card: ", "4111 1111 1111 1111"),
            ("token: ", "ghp_a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2"),
            ("CF: ", "RSSMRA85T10A562S"),
            ("Server: ", "192.168.10.20"),
        ];
        let filler = [
            "Ciao, ti mando i dati per il bonifico di domani.",
            "Ok, grazie. Ci sentiamo dopo la riunione.",
            "Il documento e' nella cartella condivisa.",
            "Ricordati di aggiornare il foglio delle spese.",
        ];
        (0..60)
            .map(|i| {
                if i % 3 == 2 {
                    let (label, value) = fake[(i / 3) % fake.len()];
                    (format!("{label}{value}"), Some(label.len()..label.len() + value.len()))
                } else {
                    (filler[i % filler.len()].to_string(), None)
                }
            })
            .collect()
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            match msg {
                WM_TIMER => {
                    if SCROLL.load(Ordering::SeqCst) {
                        OFFSET.fetch_add(STEP, Ordering::SeqCst);
                        let _ = InvalidateRect(Some(hwnd), None, true);
                    }
                    LRESULT(0)
                }
                WM_PAINT => {
                    let mut ps = PAINTSTRUCT::default();
                    let screen = BeginPaint(hwnd, &mut ps);
                    // Drawn off screen, then copied in one go: a capture never
                    // sees a half-drawn frame.
                    let dc = CreateCompatibleDC(Some(screen));
                    let (ww, hh) = (w(), h());
                    let bmp = CreateCompatibleBitmap(screen, ww, hh);
                    let old_bmp = SelectObject(dc, bmp.into());
                    let all_rect = windows::Win32::Foundation::RECT { left: 0, top: 0, right: ww, bottom: hh };
                    let (page, ink) = colours();
                    let bg = CreateSolidBrush(windows::Win32::Foundation::COLORREF(page));
                    FillRect(dc, &all_rect, bg);
                    let _ = DeleteObject(bg.into());
                    SetBkColor(dc, windows::Win32::Foundation::COLORREF(page));
                    let font = font();
                    let old = SelectObject(dc, font.into());
                    // Dark blue (light grey when dark), not black: in the mirror, black means blacked out.
                    SetTextColor(dc, windows::Win32::Foundation::COLORREF(ink));
                    let off = OFFSET.load(Ordering::SeqCst);
                    let all = lines();
                    let total = all.len() as i32 * LINE;
                    let sel = SELECT.load(Ordering::SeqCst).then(|| selection(off, &all));
                    for (i, (text, _)) in all.iter().enumerate() {
                        let y = (i as i32 * LINE - off).rem_euclid(total) - LINE;
                        if (-LINE..hh).contains(&y) {
                            let t = wide(text);
                            let x0 = indent(i);
                            let _ = TextOutW(dc, x0, y, &t);
                            let cols = COLUMNS.load(Ordering::SeqCst);
                            for c in 1..cols {
                                let _ = TextOutW(dc, x0 + c * ww / cols, y, &t);
                            }
                            if CARET.load(Ordering::SeqCst)
                                && (off / (STEP * 5)) % 2 == 0
                                && let Some(r) = &all[i].1
                            {
                                // Right before the value, right after it, or inside it.
                                let at = match (off / (STEP * 10) + i as i32) % 3 {
                                    0 => r.start,
                                    1 => r.end,
                                    _ => r.start + (r.end - r.start) / 2,
                                };
                                let mut size = windows::Win32::Foundation::SIZE::default();
                                let _ = GetTextExtentPoint32W(dc, &t[..at], &mut size);
                                let c = CreateSolidBrush(windows::Win32::Foundation::COLORREF(caret_colour()));
                                let cr = windows::Win32::Foundation::RECT {
                                    left: x0 + size.cx,
                                    top: y + 1,
                                    right: x0 + size.cx + 2,
                                    bottom: y + LINE - 3,
                                };
                                FillRect(dc, &cr, c);
                                let _ = DeleteObject(c.into());
                            }
                            let Some((first, a, last, b)) = sel else { continue };
                            let inside =
                                if first <= last { (first..=last).contains(&i) } else { i >= first || i <= last };
                            if !inside {
                                continue;
                            }
                            let x_of = |n: usize| {
                                let mut size = windows::Win32::Foundation::SIZE::default();
                                let _ = GetTextExtentPoint32W(dc, &t[..n], &mut size);
                                x0 + size.cx
                            };
                            let from = if i == first { x_of(a) } else { x0 };
                            let to = if i == last { x_of(b.min(t.len())) } else { x_of(t.len()) + 8 };
                            let r =
                                windows::Win32::Foundation::RECT { left: from, top: y, right: to, bottom: y + LINE };
                            FillRect(dc, &r, GetSysColorBrush(COLOR_HIGHLIGHT));
                            SetBkMode(dc, TRANSPARENT);
                            SetTextColor(dc, windows::Win32::Foundation::COLORREF(GetSysColor(COLOR_HIGHLIGHTTEXT)));
                            let _ = ExtTextOutW(
                                dc,
                                x0,
                                y,
                                ETO_CLIPPED,
                                Some(&r),
                                windows::core::PCWSTR(t.as_ptr()),
                                t.len() as u32,
                                None,
                            );
                            SetTextColor(dc, windows::Win32::Foundation::COLORREF(ink));
                            SetBkMode(dc, OPAQUE);
                        }
                    }
                    SelectObject(dc, old);
                    let _ = DeleteObject(font.into());
                    let _ = BitBlt(screen, 0, 0, ww, hh, Some(dc), 0, 0, SRCCOPY);
                    SelectObject(dc, old_bmp);
                    let _ = DeleteObject(bmp.into());
                    let _ = DeleteDC(dc);
                    PAINTED.store(off, Ordering::SeqCst);
                    let _ = EndPaint(hwnd, &ps);
                    LRESULT(0)
                }
                WM_ERASEBKGND => LRESULT(1),
                WM_DESTROY => {
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
    }

    fn source_window() {
        unsafe {
            let inst = GetModuleHandleW(None).expect("module");
            let class = w!("IvredLiveSpikeSource");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: inst.into(),
                lpszClassName: class,
                hbrBackground: GetSysColorBrush(COLOR_WINDOW),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("Live spike: source (fake data)"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                w(),
                h(),
                None,
                None,
                Some(inst.into()),
                None,
            )
            .expect("window");
            SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE).ok();
            SetTimer(Some(hwnd), 1, TICK_MS, None);
            SOURCE.store(hwnd.0 as isize, Ordering::SeqCst);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    /// Where each secret sits in the source at scroll offset `off`, if
    /// wholly visible: x from the font's advance, y from the line.
    fn secret_rects(off: i32) -> Vec<(String, PixelRect)> {
        let all = lines();
        let total = all.len() as i32 * LINE;
        unsafe {
            let dc = GetDC(None);
            let font = font();
            let old = SelectObject(dc, font.into());
            let width = |s: &str| {
                let mut size = windows::Win32::Foundation::SIZE::default();
                let _ = GetTextExtentPoint32W(dc, &wide(s), &mut size);
                size.cx as f32
            };
            let out = all
                .iter()
                .enumerate()
                .filter_map(|(i, (text, secret))| {
                    let r = secret.clone()?;
                    let y = (i as i32 * LINE - off).rem_euclid(total) - LINE;
                    if y < 0 || y + FONT_PX + 4 > h() {
                        return None;
                    }
                    let x = indent(i) as f32 + width(&text[..r.start]);
                    Some((text[r.clone()].to_string(), PixelRect::new(x, y as f32, width(&text[r]), FONT_PX as f32)))
                })
                .collect();
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
            ReleaseDC(None, dc);
            out
        }
    }

    /// Share of the text's ink (pixels in `r`, a few pixels around it,
    /// that differ from both backgrounds) that the mirror still shows.
    /// Selected text is light on the highlight colour, so ink is anything
    /// that is neither the window colour nor the highlight colour.
    fn visible_ink(source: &Rgba, mirror: &Rgba, r: &PixelRect) -> f32 {
        let rgb = |c: u32| [(c & 0xff) as i32, ((c >> 8) & 0xff) as i32, ((c >> 16) & 0xff) as i32];
        let (window, highlight) = unsafe { (rgb(colours().0), rgb(GetSysColor(COLOR_HIGHLIGHT))) };
        let caret = rgb(caret_colour());
        let far = |p: &[u8], c: [i32; 3]| p.iter().zip(c).map(|(&v, c)| (i32::from(v) - c).abs()).sum::<i32>() > 150;
        let (mut ink, mut shown) = (0u32, 0u32);
        let ys = (r.y - 4.0).max(0.0) as u32..((r.bottom() + 6.0) as u32).min(source.height);
        for y in ys {
            for x in (r.x - 2.0).max(0.0) as u32..((r.right() + 2.0) as u32).min(source.width) {
                let i = ((y * source.width + x) * 4) as usize;
                let p = &source.pixels[i..i + 3];
                let is_caret = p.iter().zip(caret).all(|(&v, c)| i32::from(v) == c);
                if far(p, window) && far(p, highlight) && !is_caret {
                    ink += 1;
                    shown += u32::from(mirror.pixels[i..i + 3] != [0, 0, 0]);
                }
            }
        }
        shown as f32 / ink.max(1) as f32
    }

    /// What one case found.
    #[derive(Default)]
    struct Stats {
        frames: u32,
        idle: u32,
        torn: u32,
        failed: u32,
        seen: u32,
        leaked: u32,
        missed: u32,
        shown: u32,
        latency: Vec<f64>,
    }

    fn set_flags(flags: &str) {
        let on = |f: &str| flags.split(',').any(|x| x == f);
        SELECT.store(on("select"), Ordering::SeqCst);
        DARK.store(on("dark"), Ordering::SeqCst);
        MONO.store(on("mono"), Ordering::SeqCst);
        INDENT.store(on("indent"), Ordering::SeqCst);
        CARET.store(on("caret"), Ordering::SeqCst);
    }

    fn case(secs: u64, passes: Passes, hwnd: HWND, registry: &Registry) -> Stats {
        let mut st = Stats::default();
        let mut dumps = 0;
        let mut mirror = ivred::live::Mirror::new();
        let none = ivred::platform::TextLayout::default();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(secs) {
            let t0 = Instant::now();
            let before = PAINTED.load(Ordering::SeqCst);
            let Some(img) = ivred::platform::capture_window(hwnd.0 as ivred::platform::WindowId) else {
                st.failed += 1; // the mirror pauses
                st.frames += 1;
                continue;
            };
            let after = PAINTED.load(Ordering::SeqCst);
            if mirror.unchanged(&img) {
                st.idle += 1; // the last frame stays up; it was checked
                continue;
            }
            let page = match passes {
                Passes::One => ivred::live::ocr_frame(&img),
                _ => ivred::platform::ocr_with(&img, passes),
            }
            .expect("OCR language installed");
            // The test window has no UI Automation text: this checks OCR alone.
            let f = mirror.redact(&img, &page, registry, &|_| true, &none);
            let (mirror_img, boxes) = (f.image, f.boxes);
            // The mirror would show `mirror_img` now, and only now.
            st.latency.push(t0.elapsed().as_secs_f64() * 1000.0);
            st.frames += 1;
            if before != after {
                st.torn += 1; // scrolled while capturing: layout unknown
                continue;
            }
            let mut bad = Vec::new();
            for (value, r) in secret_rects(before) {
                st.seen += 1;
                let detected =
                    boxes.iter().any(|b| b.x < r.right() && r.x < b.right() && b.y < r.bottom() && r.y < b.bottom());
                let visible = visible_ink(&img, &mirror_img, &r) > 0.02;
                st.shown += u32::from(visible);
                // A detected value with more than a speck of its ink still shown.
                if detected && visible {
                    st.leaked += 1;
                    bad.push(format!("leaked {value}"));
                } else if !detected {
                    st.missed += 1;
                    bad.push(format!("missed {value}{}", if visible { " (shown)" } else { "" }));
                }
            }
            // LIVE_SPIKE_DUMP=dir: the first frames with a problem, as seen in the mirror.
            if let Ok(dir) = std::env::var("LIVE_SPIKE_DUMP")
                && !bad.is_empty()
                && dumps < 4
            {
                dumps += 1;
                let n = st.frames;
                println!("frame {n}: {}", bad.join(", "));
                println!("  unread {:?}", page.unread);
                if let Ok(word) = std::env::var("LIVE_SPIKE_SHOW") {
                    let text = ivred::ocr::OcrText::new(&page.lines);
                    text.text.lines().filter(|l| l.contains(&word)).for_each(|l| println!("  read {l:?}"));
                }
                let save = |name: &str, px: &[u8]| {
                    image::RgbaImage::from_raw(w() as u32, h() as u32, px.to_vec())
                        .expect("size")
                        .save(format!("{dir}/{name}{n}.png"))
                        .expect("saved")
                };
                save("source", &img.pixels);
                save("flat", &ivred::live::flatten(&img, &page.passes[0]).pixels);
                save("frame", &mirror_img.pixels);
                for lines in std::iter::once(&page.lines).chain(&page.passes) {
                    let text = ivred::ocr::OcrText::new(lines);
                    for m in registry.scan(&text.text, ivred::detect::Source::Ocr, |_| true) {
                        let line = text.text[..m.range.start].rsplit('\n').next().unwrap_or("");
                        println!("  {} {:?} after {:?}", m.rule_id, &text.text[m.range.clone()], line);
                    }
                }
            }
        }
        st
    }

    fn report(label: &str, secs: u64, st: &mut Stats) {
        st.latency.sort_by(f64::total_cmp);
        let pct = |p: f64| st.latency.get(((st.latency.len().max(1) - 1) as f64 * p) as usize).copied().unwrap_or(0.0);
        println!(
            "| {label} | {secs} s | {} | {} | {} | {} | {} | {:.0} / {:.0} |",
            st.frames,
            st.idle,
            st.seen,
            st.shown,
            st.leaked,
            pct(0.5),
            pct(0.95)
        );
        if st.missed > 0 || st.torn > 0 || st.failed > 0 {
            println!("|   (not detected: {}, torn: {}, capture failed: {}) |", st.missed, st.torn, st.failed);
        }
    }

    /// CPU time of this process so far (all threads), in seconds.
    fn cpu_seconds() -> f64 {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let (mut a, mut b, mut k, mut u) =
            (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        unsafe {
            let _ = GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u);
        }
        let t = |f: FILETIME| ((u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)) as f64 / 1e7;
        t(k) + t(u)
    }

    /// Working set now and at its peak, in MB.
    fn memory_mb() -> (f64, f64) {
        use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows::Win32::System::Threading::GetCurrentProcess;
        let mut m = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        unsafe {
            let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.cb);
        }
        (m.WorkingSetSize as f64 / 1e6, m.PeakWorkingSetSize as f64 / 1e6)
    }

    /// The app's Live mode (`live::Session`: capture, OCR, idle detection)
    /// on the test window for `secs`: frames shown, time per frame, CPU.
    fn perf(secs: u64, hwnd: HWND) {
        let id = hwnd.0 as ivred::platform::WindowId;
        let registry = Registry::with_default_rules();
        let rules: Vec<String> = registry.rules().iter().map(|r| r.id().to_string()).collect();
        let (cpu0, t0) = (cpu_seconds(), Instant::now());
        let session = ivred::live::Session::start(
            move || ivred::platform::capture_window(id),
            ivred::live::ocr_frame,
            || None,
            registry,
            rules,
        );
        let (mut shown, mut took): (Option<std::sync::Arc<ivred::live::Frame>>, Vec<f64>) = (None, Vec::new());
        while t0.elapsed() < Duration::from_secs(secs) {
            if let ivred::live::Status::Live(f) = session.status()
                && !shown.as_ref().is_some_and(|s| std::sync::Arc::ptr_eq(s, &f))
            {
                took.push(f.took.as_secs_f64() * 1000.0);
                shown = Some(f);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(session);
        let (cpu, wall) = (cpu_seconds() - cpu0, t0.elapsed().as_secs_f64());
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        took.sort_by(f64::total_cmp);
        let pct = |p: f64| took.get(((took.len().max(1) - 1) as f64 * p) as usize).copied().unwrap_or(0.0);
        let (now, peak) = memory_mb();
        println!(
            "| {}x{} {} | {} frames ({:.1}/s) | {:.0} / {:.0} ms | {:.0}% of one core ({:.1}% of {cores} threads) | {now:.0} MB ({peak:.0} peak) |",
            w(),
            h(),
            if SCROLL.load(Ordering::SeqCst) { "scrolling" } else { "still" },
            took.len(),
            took.len() as f64 / wall,
            pct(0.5),
            pct(0.95),
            cpu / wall * 100.0,
            cpu / wall * 100.0 / cores,
        );
    }

    pub fn run() {
        let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(30);
        let arg = std::env::args().nth(2).unwrap_or_default();
        // perf <W>x<H> [still]: the app's Live session on a window that size.
        if arg == "perf" {
            let size = std::env::args().nth(3).unwrap_or_else(|| "1920x1080".into());
            let (ww, hh) =
                size.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).expect("WxH");
            WIDTH.store(ww, Ordering::SeqCst);
            HEIGHT.store(hh, Ordering::SeqCst);
            COLUMNS.store((ww / 600).max(1), Ordering::SeqCst);
            SCROLL.store(std::env::args().nth(4).as_deref() != Some("still"), Ordering::SeqCst);
            std::thread::spawn(source_window);
            while SOURCE.load(Ordering::SeqCst) == 0 {
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(500));
            perf(secs, HWND(SOURCE.load(Ordering::SeqCst) as *mut _));
            return;
        }
        let passes = if arg == "full" { Passes::Full } else { Passes::One };
        let cases: Vec<String> = if arg == "matrix" {
            [
                "",
                "select",
                "dark",
                "dark,select",
                "mono,dark,select",
                "mono,dark,indent,select,caret",
                "mono,indent,caret",
                "mono,select,caret",
                "dark,indent,caret",
                "mono,dark,indent,caret",
            ]
            .map(String::from)
            .to_vec()
        } else {
            vec![std::env::args().nth(3).unwrap_or_default()]
        };
        set_flags(&cases[0]);
        std::thread::spawn(source_window);
        while SOURCE.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(20));
        }
        let hwnd = HWND(SOURCE.load(Ordering::SeqCst) as *mut _);
        let registry = Registry::with_default_rules();
        println!("passes: {passes:?}");
        println!(
            "| Case | Time | Frames | Idle | Values on screen | Visible in mirror | Leaked (detected but shown) | ms p50 / p95 |"
        );
        println!("|---|---:|---:|---:|---:|---:|---:|---:|");
        let mut total = 0;
        for c in &cases {
            set_flags(c);
            std::thread::sleep(Duration::from_millis(500));
            let mut st = case(secs, passes, hwnd, &registry);
            total += st.shown + st.leaked;
            report(if c.is_empty() { "plain" } else { c }, secs, &mut st);
        }
        println!("visible or leaked, all cases: {total}");
    }
}
