//! Live mode: a mirror of another window with its sensitive values blacked
//! out, for sharing a screen in a call.
//!
//! A worker thread captures the window, reads it with OCR (one fast pass),
//! runs detection, and blacks out every detected value and every area OCR
//! could not read. Only then is the frame published. The mirror never shows
//! a captured frame as it is, nor a frame with boxes from another frame: if
//! capture or OCR fails, it shows a blank "paused" frame instead (fail
//! closed). See docs/live-mode.md for the measurements behind this design.

use crate::detect::{Registry, Source};
use crate::ocr::{OcrError, OcrPage, OcrText, OcrWord};
use crate::raster::{PixelRect, Rgba};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// Extra pixels blacked out around each box (OCR boxes are tight).
const PAD: f32 = 3.0;
/// Unread areas reach read words up to this many text heights away.
const GAP_REACH: f32 = 6.0;
/// Failed captures in a row before the mirror pauses.
const PAUSE_AFTER: u32 = 3;
/// At least this long between frames (at most ~7 per second): enough for
/// reading along, and
/// leaves the CPU to the call.
const MIN_FRAME_TIME: Duration = Duration::from_millis(150);

/// A redacted frame, ready to show.
pub struct Frame {
    pub image: Rgba,
    /// Boxes blacked out: detected values and areas OCR could not read.
    pub boxes: Vec<PixelRect>,
    /// Capture to publish.
    pub took: Duration,
}

/// What the mirror shows.
#[derive(Clone)]
pub enum Status {
    Starting,
    Live(Arc<Frame>),
    /// Nothing is shown; the reason is for the user.
    Paused(&'static str),
}

/// Blacks out every value `registry` finds in any of `page`'s readings, and
/// every area OCR could not read, on a copy of `img`.
pub fn redact_frame(img: &Rgba, page: &OcrPage, registry: &Registry, enabled: &dyn Fn(&str) -> bool) -> Frame {
    let mut boxes: Vec<PixelRect> = page.unread.iter().map(|u| widen_unread(*u, &page.lines)).collect();
    for lines in std::iter::once(&page.lines).chain(&page.passes) {
        let text = OcrText::new(lines);
        for m in registry.scan(&text.text, Source::Ocr, enabled) {
            boxes.extend(text.boxes_for(&m.range));
        }
    }
    let mut image = Rgba { width: img.width, height: img.height, pixels: img.pixels.clone() };
    for b in &boxes {
        black_out(&mut image, b);
    }
    Frame { image, boxes, took: Duration::ZERO }
}

/// An unread area grown to the read words beside it on its line, and over
/// those with digits. Windows OCR can skip part of a number: the number is
/// then not detected, and its skipped part right next to a read word is
/// taken for the end of that word ("Card:" read, "4111" not), so it would
/// stay visible beside the black box. Files get a second OCR engine for
/// this; Live mode is too fast for it.
fn widen_unread(unread: PixelRect, lines: &[Vec<OcrWord>]) -> PixelRect {
    let mut r = unread;
    let row = |r: &PixelRect, a: &PixelRect| a.y.max(r.y) < a.bottom().min(r.bottom()) - r.h.min(a.h) * 0.5;
    // The gaps up to the nearest read word on each side, if close.
    let reach = GAP_REACH * r.h;
    let words = || lines.iter().flatten().map(|w| w.rect).filter(|a| row(&unread, a));
    let left = words().filter(|a| a.right() <= r.x).map(|a| a.right()).fold(f32::MIN, f32::max);
    let right = words().filter(|a| a.x >= r.right()).map(|a| a.x).fold(f32::MAX, f32::min);
    if r.x - left <= reach {
        r = PixelRect::new(left, r.y, r.right() - left, r.h);
    }
    if right - r.right() <= reach {
        r = PixelRect::new(r.x, r.y, right - r.x, r.h);
    }
    loop {
        let next = lines.iter().flatten().find(|w| {
            let a = w.rect;
            let gap = (a.x - r.right()).max(r.x - a.right());
            row(&r, &a) && gap < r.h && r.union(&a) != r && w.text.chars().any(|c| c.is_ascii_digit())
        });
        match next {
            Some(w) => r = r.union(&w.rect),
            None => return r,
        }
    }
}

fn black_out(img: &mut Rgba, b: &PixelRect) {
    let x0 = (b.x - PAD).max(0.0) as u32;
    let y0 = (b.y - PAD).max(0.0) as u32;
    let x1 = ((b.right() + PAD).max(0.0) as u32).min(img.width);
    let y1 = ((b.bottom() + PAD).max(0.0) as u32).min(img.height);
    for y in y0..y1 {
        let row = (y * img.width) as usize * 4;
        for x in x0..x1 {
            let i = row + x as usize * 4;
            img.pixels[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);
        }
    }
}

/// A running mirror. Dropping it stops the worker.
pub struct Session {
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
}

impl Session {
    /// Starts the worker. `capture` returns the window's current pixels, or
    /// None when it can't (closed, minimised); `ocr` reads a frame.
    pub fn start<C, O>(mut capture: C, ocr: O, registry: Registry, enabled: Vec<String>) -> Self
    where
        C: FnMut() -> Option<Rgba> + Send + 'static,
        O: Fn(&Rgba) -> Result<OcrPage, OcrError> + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(Status::Starting));
        let (s, st) = (stop.clone(), status.clone());
        std::thread::spawn(move || {
            let is_on = |id: &str| enabled.iter().any(|e| e == id);
            let mut failed = 0;
            while !s.load(Ordering::Relaxed) {
                let t0 = Instant::now();
                let img = capture();
                failed = if img.is_some() { 0 } else { failed + 1 };
                let next = match img {
                    // A capture fails now and then: the last redacted frame
                    // stays up (it shows nothing new) unless it keeps failing.
                    None if failed < PAUSE_AFTER => {
                        std::thread::sleep(MIN_FRAME_TIME);
                        continue;
                    }
                    None => Status::Paused("The window can't be captured (closed or minimised)."),
                    Some(img) => match ocr(&img) {
                        Err(_) => Status::Paused("OCR failed on this frame."),
                        Ok(page) => {
                            let mut f = redact_frame(&img, &page, &registry, &is_on);
                            f.took = t0.elapsed();
                            Status::Live(Arc::new(f))
                        }
                    },
                };
                if s.load(Ordering::Relaxed) {
                    break;
                }
                *st.lock().unwrap_or_else(|e| e.into_inner()) = next;
                std::thread::sleep(MIN_FRAME_TIME.saturating_sub(t0.elapsed()));
            }
        });
        Self { stop, status }
    }

    /// What to show now.
    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A frame's pixels with nothing visible, for tests and placeholders.
pub fn blank(width: u32, height: u32) -> Rgba {
    Rgba { width, height, pixels: Zeroizing::new(vec![0; (width * height * 4) as usize]) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::OcrWord;

    fn word(text: &str, x: f32) -> OcrWord {
        OcrWord { text: Zeroizing::new(text.into()), rect: PixelRect::new(x, 10.0, 8.0 * text.len() as f32, 16.0) }
    }

    fn white(w: u32, h: u32) -> Rgba {
        Rgba { width: w, height: h, pixels: Zeroizing::new(vec![255; (w * h * 4) as usize]) }
    }

    fn black_share(img: &Rgba, r: &PixelRect) -> f32 {
        let (mut black, mut all) = (0, 0);
        for y in r.y as u32..r.bottom() as u32 {
            for x in r.x as u32..r.right() as u32 {
                let i = ((y * img.width + x) * 4) as usize;
                all += 1;
                black += u32::from(img.pixels[i..i + 3] == [0, 0, 0]);
            }
        }
        black as f32 / all as f32
    }

    #[test]
    fn detected_values_and_unread_areas_are_blacked_out() {
        let email = word("mario.rossi@example.com", 60.0);
        let page = OcrPage {
            language: "en".into(),
            lines: vec![vec![word("Mail:", 10.0), email.clone()]],
            passes: Vec::new(),
            unread: vec![PixelRect::new(20.0, 60.0, 100.0, 20.0)],
        };
        let img = white(400, 100);
        let f = redact_frame(&img, &page, &Registry::with_default_rules(), &|_| true);
        assert_eq!(black_share(&f.image, &email.rect), 1.0);
        assert_eq!(black_share(&f.image, &page.unread[0]), 1.0);
        // The label stays readable.
        assert_eq!(black_share(&f.image, &PixelRect::new(10.0, 10.0, 30.0, 16.0)), 0.0);
        // A switched-off rule is not applied.
        let off = redact_frame(&img, &page, &Registry::with_default_rules(), &|id| id != "email");
        assert_eq!(black_share(&off.image, &email.rect), 0.0);
    }

    #[test]
    fn unread_areas_take_in_the_digits_next_to_them() {
        // "Card: 4111" read, the rest of the number not.
        let (label, first) = (word("Card:", 10.0), word("4111", 60.0));
        let unread = PixelRect::new(100.0, 10.0, 120.0, 16.0);
        let lines = vec![vec![label.clone(), first.clone()], vec![word("5555", 60.0 + 400.0)]];
        let r = widen_unread(unread, &lines);
        assert_eq!(r, unread.union(&first.rect));
        // Neither the label nor a number further along is taken.
        assert!(r.x > label.rect.right());
        assert!(r.right() < 400.0);
        // "Card:" read, "4111" skipped and not boxed: the gap up to "Card:" is covered.
        let r = widen_unread(unread, &[vec![label.clone()]]);
        assert_eq!((r.x, r.right()), (label.rect.right(), unread.right()));
        // A far word is not reached.
        let far = word("Total", 10.0);
        let r = widen_unread(PixelRect::new(300.0, 10.0, 50.0, 16.0), &[vec![far]]);
        assert_eq!(r.x, 300.0);
    }

    fn wait_for(session: &Session, ok: impl Fn(&Status) -> bool) -> Status {
        let t0 = Instant::now();
        loop {
            let s = session.status();
            if ok(&s) || t0.elapsed() > Duration::from_secs(5) {
                return s;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn failures_pause_instead_of_showing_the_frame() {
        let rules = || vec!["email".to_string()];
        // Capture fails: paused.
        let s = Session::start(|| None, |_| unreachable!(), Registry::with_default_rules(), rules());
        assert!(matches!(wait_for(&s, |s| matches!(s, Status::Paused(_))), Status::Paused(_)));
        // OCR fails: paused, never the raw frame.
        let s = Session::start(
            || Some(white(50, 20)),
            |_| Err(OcrError::NoLanguage),
            Registry::with_default_rules(),
            rules(),
        );
        assert!(matches!(wait_for(&s, |s| matches!(s, Status::Paused(_))), Status::Paused(_)));
    }

    #[test]
    fn frames_are_published_only_after_redaction() {
        let email = word("mario.rossi@example.com", 60.0);
        let e2 = email.clone();
        let s = Session::start(
            || Some(white(400, 40)),
            move |_| {
                Ok(OcrPage {
                    language: "en".into(),
                    lines: vec![vec![e2.clone()]],
                    passes: Vec::new(),
                    unread: Vec::new(),
                })
            },
            Registry::with_default_rules(),
            vec!["email".to_string()],
        );
        match wait_for(&s, |s| matches!(s, Status::Live(_))) {
            Status::Live(f) => assert_eq!(black_share(&f.image, &email.rect), 1.0),
            _ => panic!("no frame"),
        }
    }
}
