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
/// A gap this wide (in text heights) ends a token: about a space.
const WORD_GAP: f32 = 0.3;
/// Failed captures in a row before the mirror pauses.
const PAUSE_AFTER: u32 = 3;
/// At least this long between frames (at most ~7 per second): enough for
/// reading along, and
/// leaves the CPU to the call.
const MIN_FRAME_TIME: Duration = Duration::from_millis(150);

/// Plain background runs are at least this long (px). Shorter runs of one
/// colour may be glyph strokes (an underscore is about 10 px at 20 px text).
const BG_RUN: usize = 16;
/// Colours this close (sum of RGB differences) are one background.
const BG_TOLERANCE: i32 = 24;
/// Distance from the background at which a pixel is full ink.
const FULL_INK: i32 = 150;

/// Reads a captured frame: one OCR pass on it as it is and one on its
/// [`flatten`]ed copy. Each reading catches values the other misreads
/// (selected text split at the selection's edge in one, dots dropped from
/// remapped text in the other); detection runs on both. Unread areas are
/// looked for on the flattened copy, which shows text inside bands. A word
/// with a digit or '@' that the two readings read differently is OCR
/// unsure of a value: it counts as unread (blacked out), and so does any
/// such word on a selection or other band, where OCR misreads most.
pub fn ocr_frame(img: &Rgba) -> Result<OcrPage, OcrError> {
    use crate::ocr::{Passes, merge_lines, unread_regions};
    let (flat, banded) = flatten_marked(img);
    let plain = crate::platform::ocr_with(img, Passes::One)?;
    let remapped = crate::platform::ocr_with(&flat, Passes::One)?;
    let mut lines = plain.lines.clone();
    merge_lines(&mut lines, remapped.lines.clone());
    let read: Vec<PixelRect> = plain.lines.iter().chain(&remapped.lines).flatten().map(|w| w.rect).collect();
    let mut unread = unread_regions(&flat, &read);
    unread.extend(disagreements(&plain.lines, &remapped.lines));
    unread.extend(banded_values(&banded, img.width as usize, plain.lines.iter().chain(&remapped.lines).flatten()));
    Ok(OcrPage { language: plain.language, lines, passes: vec![plain.lines, remapped.lines], unread })
}

/// Boxes of words that the two readings put on the same spot with different
/// text, when either holds a digit or '@' (the stuff of values).
fn disagreements(a: &[Vec<OcrWord>], b: &[Vec<OcrWord>]) -> Vec<PixelRect> {
    let valuable = |t: &str| t.contains(|c: char| c.is_ascii_digit() || c == '@');
    let mut out = Vec::new();
    for wa in a.iter().flatten() {
        for wb in b.iter().flatten() {
            if crate::ocr::same_spot(&wa.rect, &wb.rect)
                && wa.text != wb.text
                && (valuable(&wa.text) || valuable(&wb.text))
            {
                out.push(wa.rect.union(&wb.rect));
            }
        }
    }
    out
}

/// Boxes of words with a digit or '@' whose middle row lies mostly on a band
/// (`banded`: pixels on another background than the page's).
fn banded_values<'a>(banded: &[bool], width: usize, words: impl Iterator<Item = &'a OcrWord>) -> Vec<PixelRect> {
    let valuable = |t: &str| t.contains(|c: char| c.is_ascii_digit() || c == '@');
    let height = banded.len() / width.max(1);
    words
        .filter(|w| valuable(&w.text))
        .filter(|w| {
            let y = ((w.rect.y + w.rect.h / 2.0) as usize).min(height.saturating_sub(1));
            let xs = (w.rect.x.max(0.0) as usize).min(width)..(w.rect.right().max(0.0) as usize).min(width);
            let n = xs.len();
            n > 0 && xs.filter(|&x| banded[y * width + x]).count() * 2 > n
        })
        .map(|w| w.rect)
        .collect()
}

/// Copy of a screen capture with every area on another background than the
/// page's (a selection band, a coloured bar) redrawn as dark text on the
/// page's background. A pixel's background is the colour of the nearest
/// plain run (one colour, at least [`BG_RUN`] wide) above or below it in
/// its column; the page's is the commonest. Pixels on the page's own
/// background are left as they are (OCR reads plain text best untouched).
/// So OCR doesn't split a word where a selection starts, and the
/// unread-area check sees text inside the band.
pub fn flatten(img: &Rgba) -> Rgba {
    flatten_marked(img).0
}

/// [`flatten`], plus which pixels sit on another background than the page's.
fn flatten_marked(img: &Rgba) -> (Rgba, Vec<bool>) {
    let (w, h) = (img.width as usize, img.height as usize);
    let px = img.pixels.as_chunks::<4>().0;
    let dist = |a: &[u8; 4], b: &[u8; 4]| (0..3).map(|i| (i32::from(a[i]) - i32::from(b[i])).abs()).sum::<i32>();
    // Pixels in plain runs, per row.
    let mut plain = vec![false; w * h];
    for y in 0..h {
        let row = y * w;
        let mut start = 0;
        for x in 1..=w {
            if x == w || dist(&px[row + x], &px[row + start]) > BG_TOLERANCE {
                if x - start >= BG_RUN {
                    plain[row + start..row + x].fill(true);
                }
                start = x;
            }
        }
    }
    let mut counts = std::collections::HashMap::new();
    for (p, _) in px.iter().zip(&plain).filter(|(_, p)| **p) {
        *counts.entry(*p).or_insert(0usize) += 1;
    }
    let page = counts.into_iter().max_by_key(|(_, n)| *n).map_or([255, 255, 255, 255], |(c, _)| c);
    let page_lum = (u32::from(page[0]) * 299 + u32::from(page[1]) * 587 + u32::from(page[2]) * 114) / 1000;
    // Ink is dark on a light page, light on a dark one.
    let ink = if page_lum > 127 { [0u8, 0, 0, 255] } else { [255u8, 255, 255, 255] };
    let mut out = img.pixels.clone();
    let mut banded = vec![false; w * h];
    // Nearest plain pixel in each column, looking up and down.
    for x in 0..w {
        let mut up: Vec<Option<usize>> = vec![None; h];
        let mut last = None;
        for y in 0..h {
            if plain[y * w + x] {
                last = Some(y);
            }
            up[y] = last;
        }
        let mut down = None;
        for y in (0..h).rev() {
            if plain[y * w + x] {
                down = Some(y);
            }
            let near = match (up[y], down) {
                (Some(u), Some(d)) => Some(if y - u <= d - y { u } else { d }),
                (u, d) => u.or(d),
            };
            let bg = near.map_or(&page, |n| &px[n * w + x]);
            if dist(bg, &page) <= BG_TOLERANCE {
                continue;
            }
            banded[y * w + x] = true;
            let t = (dist(&px[y * w + x], bg) * 255 / FULL_INK).min(255);
            let i = (y * w + x) * 4;
            for c in 0..3 {
                out[i + c] = ((i32::from(page[c]) * (255 - t) + i32::from(ink[c]) * t) / 255) as u8;
            }
        }
    }
    (Rgba { width: img.width, height: img.height, pixels: out }, banded)
}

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
    // Every box covers its whole token on the image, whatever OCR's split.
    let boxes: Vec<PixelRect> = boxes.into_iter().map(|b| widen_token(img, b)).collect();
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

/// Grows a box sideways over the rest of its token on the image itself: ink
/// (anything unlike the row's commonest colour) with no gap as wide as a
/// space. OCR can split a token where a selection starts and match only
/// part of it; the pixels don't. On a selection band the band itself is
/// unlike the row, so a box there grows over the whole selected run.
fn widen_token(img: &Rgba, b: PixelRect) -> PixelRect {
    let (w, h) = (img.width as usize, img.height as usize);
    // The middle of the text, away from underlines and table borders.
    let y0 = ((b.y + b.h * 0.2).max(0.0) as usize).min(h);
    let y1 = ((b.bottom() - b.h * 0.2).max(0.0) as usize).min(h);
    if y1 <= y0 || w == 0 {
        return b;
    }
    let px = img.pixels.as_chunks::<4>().0;
    let mut counts = std::collections::HashMap::new();
    for y in y0..y1 {
        for p in &px[y * w..(y + 1) * w] {
            *counts.entry(*p).or_insert(0usize) += 1;
        }
    }
    let bg = counts.into_iter().max_by_key(|(_, n)| *n).map_or([255; 4], |(c, _)| c);
    let ink = |x: usize| {
        (y0..y1).any(|y| (0..3).map(|i| (i32::from(px[y * w + x][i]) - i32::from(bg[i])).abs()).sum::<i32>() > 120)
    };
    let gap = (b.h * WORD_GAP).max(2.0) as usize;
    let (mut left, mut right) = ((b.x.max(0.0) as usize).min(w), (b.right().max(0.0) as usize).min(w));
    let mut blank = 0;
    let start = right;
    for x in start..w {
        if ink(x) {
            right = x + 1;
            blank = 0;
        } else {
            blank += 1;
            if blank > gap {
                break;
            }
        }
    }
    blank = 0;
    for x in (0..left).rev() {
        if ink(x) {
            left = x;
            blank = 0;
        } else {
            blank += 1;
            if blank > gap {
                break;
            }
        }
    }
    PixelRect::new(left as f32, b.y, (right - left) as f32, b.h)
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
    #[test]
    fn a_box_grows_over_the_rest_of_its_token() {
        // Light ink on black from x 10 to 70 (a token, 1 px gaps), a space,
        // then another word at 80..100.
        let mut img = blank(200, 20);
        let px = img.pixels.as_chunks_mut::<4>().0;
        for y in 4..16 {
            for x in (10..70).chain(80..100) {
                if x % 4 != 0 {
                    px[y * 200 + x] = [255, 255, 255, 255];
                }
            }
        }
        let b = widen_token(&img, PixelRect::new(30.0, 2.0, 20.0, 16.0));
        assert_eq!((b.x, b.right()), (10.0, 70.0));
    }

    #[test]
    fn values_on_a_selection_band_are_unread() {
        let w = |t: &str, x: f32| OcrWord { text: Zeroizing::new(t.into()), rect: PixelRect::new(x, 0.0, 10.0, 10.0) };
        let mut banded = vec![false; 40 * 10];
        for y in 0..10 {
            banded[y * 40 + 20..y * 40 + 40].fill(true);
        }
        let words = [w("IBAN:", 0.0), w("IT6€", 20.0), w("ok", 30.0)];
        let b = banded_values(&banded, 40, words.iter());
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].x, 20.0);
    }

    #[test]
    fn readings_that_disagree_on_a_value_are_unread() {
        let w = |t: &str, x: f32| OcrWord { text: Zeroizing::new(t.into()), rect: PixelRect::new(x, 0.0, 60.0, 20.0) };
        let a = vec![vec![w("Server:", 0.0), w("192.168.1020", 70.0), w("ok", 140.0)]];
        let b = vec![vec![w("Server:", 0.0), w("19216810.20", 70.0), w("o", 140.0)]];
        let d = disagreements(&a, &b);
        assert_eq!(d.len(), 1, "only the value, not ordinary words");
        assert_eq!(d[0].x, 70.0);
    }

    #[test]
    fn selected_text_flattens_like_plain_text() {
        // Left: dark text on white. Right: white text on a blue selection band.
        let (w, h) = (120u32, 20u32);
        let mut img = blank(w, h);
        let px = img.pixels.as_chunks_mut::<4>().0;
        for y in 0..h as usize {
            for x in 0..w as usize {
                px[y * w as usize + x] = if x >= 80 { [0, 120, 215, 255] } else { [255, 255, 255, 255] };
            }
        }
        let stem = |x: usize| (6..14).map(move |y| y * w as usize + x);
        for i in stem(10).chain(stem(11)) {
            px[i] = [20, 60, 120, 255];
        }
        for i in stem(100).chain(stem(101)) {
            px[i] = [255, 255, 255, 255];
        }
        let out = flatten(&img);
        let at = |x: usize, y: usize| out.pixels[(y * w as usize + x) * 4];
        assert!(at(10, 8) < 60 && at(100, 8) < 60, "both strokes are ink");
        assert!(at(30, 8) == 255 && at(90, 8) == 255 && at(90, 2) == 255, "both backgrounds are white");
    }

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
