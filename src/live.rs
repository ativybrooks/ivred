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
use crate::ocr::{OcrError, OcrPage, OcrText, OcrWord, TOKEN_SEPARATORS, disagreements, valuable};
use crate::platform::TextLayout;
use crate::raster::{PixelRect, Rgba};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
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
/// While the window shows nothing new, it is looked at this often.
const IDLE_FRAME_TIME: Duration = Duration::from_millis(400);
/// Longest wait for the window's own text (UI Automation) after OCR is done.
const TEXT_WAIT: Duration = Duration::from_secs(1);
/// Columns of a box that may change while its text is the same: a caret.
const CARET_COLUMNS: usize = 3;
/// Unread areas this much inside controls whose text is known are left alone.
const KNOWN_SHARE: f32 = 0.85;
/// Widest bar taken for a caret (px).
const CARET_WIDTH: usize = 3;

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
    let (mut flat, banded, page) = flatten_marked(img);
    let plain = crate::platform::ocr_with(img, Passes::One)?;
    erase_carets(&mut flat, page, &plain.lines);
    let remapped = crate::platform::ocr_with(&flat, Passes::One)?;
    let mut lines = plain.lines.clone();
    merge_lines(&mut lines, remapped.lines.clone());
    let read: Vec<PixelRect> = plain.lines.iter().chain(&remapped.lines).flatten().map(|w| w.rect).collect();
    let mut unread = unread_regions(&flat, &read);
    unread.extend(disagreements(&[plain.lines.clone(), remapped.lines.clone()]));
    unread.extend(banded_values(&banded, img.width as usize, plain.lines.iter().chain(&remapped.lines).flatten()));
    Ok(OcrPage { language: plain.language, lines, passes: vec![plain.lines, remapped.lines], unread })
}

/// A word of at least 20 characters with at least 3 letters and 3 digits.
fn key_like(t: &str) -> bool {
    t.chars().count() >= 20
        && t.chars().filter(|c| c.is_ascii_digit()).count() >= 3
        && t.chars().filter(|c| c.is_alphabetic()).count() >= 3
}

/// Boxes of words that could be values ([`valuable`]) whose middle row
/// touches a band (`banded`: pixels on another background than the page's)
/// over a tenth of it or more: a selection may start or end inside them.
fn banded_values<'a>(banded: &[bool], width: usize, words: impl Iterator<Item = &'a OcrWord>) -> Vec<PixelRect> {
    let height = banded.len() / width.max(1);
    words
        .filter(|w| valuable(&w.text))
        .filter(|w| {
            let y = ((w.rect.y + w.rect.h / 2.0) as usize).min(height.saturating_sub(1));
            let xs = (w.rect.x.max(0.0) as usize).min(width)..(w.rect.right().max(0.0) as usize).min(width);
            let n = xs.len();
            n > 0 && xs.filter(|&x| banded[y * width + x]).count() * 10 >= n
        })
        .map(|w| w.rect)
        .collect()
}

/// Copy of a screen capture with every area on another background than the
/// page's (a selection band, a coloured bar) redrawn as text on the page's
/// background, and a dark page turned light. A pixel's background is the colour of the nearest
/// plain run (one colour, at least [`BG_RUN`] wide) above or below it in
/// its column; the page's is the commonest. Pixels on the page's own
/// background are left as they are (OCR reads plain text best untouched).
/// So OCR doesn't split a word where a selection starts, and the
/// unread-area check sees text inside the band.
/// Carets taller than the words of `read` are taken out too ([`erase_carets`]).
pub fn flatten(img: &Rgba, read: &[Vec<OcrWord>]) -> Rgba {
    let (mut flat, _, page) = flatten_marked(img);
    erase_carets(&mut flat, page, read);
    flat
}

/// [`flatten`], plus which pixels sit on another background than the
/// page's, and the copy's page colour.
fn flatten_marked(img: &Rgba) -> (Rgba, Vec<bool>, [u8; 4]) {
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
    // A dark page is read a second time as dark text on a light one: OCR
    // reads that best, and so the second reading differs from the first.
    let mut flat_page = page;
    if page_lum <= 127 {
        for p in out.as_chunks_mut::<4>().0.iter_mut().chain([&mut flat_page]) {
            for c in &mut p[..3] {
                *c = 255 - *c;
            }
        }
    }
    (Rgba { width: img.width, height: img.height, pixels: out }, banded, flat_page)
}

/// Paints over carets: solid vertical bars at most [`CARET_WIDTH`] wide and
/// taller than the text read on their line. A caret on a value splits it for
/// OCR ("1|010" is not "1010"). Also takes out '|', '[' and thin rules, which
/// are never part of a value.
fn erase_carets(img: &mut Rgba, page: [u8; 4], lines: &[Vec<OcrWord>]) {
    let (w, h) = (img.width as usize, img.height as usize);
    let dist = |a: &[u8; 4], b: &[u8; 4]| (0..3).map(|i| (i32::from(a[i]) - i32::from(b[i])).abs()).sum::<i32>();
    // Word heights: a word touching a caret is read as tall as the caret,
    // so the reference is the middle height of the other words on its line,
    // or of all words where the line was not read.
    let words: Vec<&OcrWord> = lines.iter().flatten().collect();
    let median = |mut h: Vec<f32>| {
        h.sort_by(f32::total_cmp);
        h.get(h.len() / 2).copied()
    };
    let Some(page_h) = median(words.iter().map(|w| w.rect.h).collect()) else { return };
    let text_height = |x: usize, y0: usize, y1: usize| {
        let (x, y0, y1) = (x as f32, y0 as f32, y1 as f32);
        median(
            words
                .iter()
                .filter(|w| w.rect.y < y1 && w.rect.bottom() > y0 && !(w.rect.x..w.rect.right() + 1.0).contains(&x))
                .map(|w| w.rect.h)
                .collect(),
        )
        .unwrap_or(page_h)
    };
    let px = img.pixels.as_chunks::<4>().0;
    // Tall solid runs, per column: (x, top, bottom).
    let mut bars = Vec::new();
    for x in 0..w {
        let mut y = 0;
        while y < h {
            let c = px[y * w + x];
            if dist(&c, &page) <= FULL_INK {
                y += 1;
                continue;
            }
            let y0 = y;
            while y < h && dist(&px[y * w + x], &c) <= 60 && dist(&px[y * w + x], &page) > FULL_INK {
                y += 1;
            }
            let len = (y - y0) as f32;
            if len >= 8.0 && len >= text_height(x, y0, y) + 2.0 {
                bars.push((x, y0, y));
            }
        }
    }
    // Runs side by side make one bar; only thin bars are carets.
    bars.sort_by_key(|&(x, y0, _)| (y0, x));
    let mut i = 0;
    while i < bars.len() {
        let mut j = i + 1;
        while j < bars.len()
            && bars[j].0 == bars[j - 1].0 + 1
            && bars[j].1.abs_diff(bars[i].1) <= 2
            && bars[j].2.abs_diff(bars[i].2) <= 2
        {
            j += 1;
        }
        if j - i <= CARET_WIDTH {
            for &(x, y0, y1) in &bars[i..j] {
                for y in y0..y1 {
                    let k = (y * w + x) * 4;
                    img.pixels[k..k + 4].copy_from_slice(&page);
                }
            }
        }
        i = j;
    }
}

/// A redacted frame, ready to show.
pub struct Frame {
    pub image: Rgba,
    /// Boxes blacked out: detected values and areas OCR could not read,
    /// then the boxes kept from the last frame.
    pub boxes: Vec<PixelRect>,
    /// How many of `boxes` were found on this frame.
    pub fresh: usize,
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

/// Blacks out every value `registry` finds in any of `page`'s readings or
/// in the window's own text (`text`), and every area OCR could not read
/// unless the window reported its text, on a copy of `img`. `keep` are
/// boxes kept from the last frame, blacked out as they are.
pub fn redact_frame(
    img: &Rgba,
    page: &OcrPage,
    registry: &Registry,
    enabled: &dyn Fn(&str) -> bool,
    text: &TextLayout,
    keep: &[PixelRect],
) -> Frame {
    let inside =
        |u: &PixelRect, k: &PixelRect| u.x >= k.x && u.y >= k.y && u.right() <= k.right() && u.bottom() <= k.bottom();
    let unread: Vec<PixelRect> = page
        .unread
        .iter()
        .filter(|u| known_share(u, &text.known) < KNOWN_SHARE)
        .map(|u| widen_unread(*u, &page.lines))
        .collect();
    let mut boxes = Vec::new();
    let all_words: Vec<&OcrWord> = page.lines.iter().chain(page.passes.iter().flatten()).flatten().collect();
    // Long words of letters and digits are keys, IDs or hashes: blacked out
    // even when OCR garbled the prefix or checksum a rule looks for.
    boxes.extend(all_words.iter().filter(|w| key_like(&w.text)).map(|w| w.rect));
    let readings: Vec<Vec<Vec<OcrWord>>> =
        std::iter::once(&page.lines).chain(&page.passes).map(|l| join_separators(l)).collect();
    let zeroed: Vec<Vec<Vec<OcrWord>>> = readings.iter().map(|l| zero_lookalikes(l)).collect();
    for lines in readings.iter().chain(&zeroed) {
        let t = OcrText::new(lines);
        for m in registry.scan(&t.text, Source::Ocr, enabled) {
            boxes.extend(t.boxes_for(&m.range).into_iter().map(|b| take_in_neighbours(b, &all_words)));
        }
    }
    // Every box covers its whole token on the image, whatever OCR's split,
    // then is as tall as its line (OCR can read a word on a selection
    // shorter than it is).
    let words: Vec<PixelRect> =
        page.lines.iter().chain(page.passes.iter().flatten()).flatten().map(|w| w.rect).collect();
    // Unread areas are widened too, but stop at plain words read next to them
    // (a label such as "IBAN:" touching the area must stay readable). A word
    // ending or starting with a joiner ("mario." before an unread
    // "rossi.fake@…") may be part of the value: no stop.
    // Nor does a word glued to an unread area or a found value with less
    // than a space between them ("examp" in a selected email): a token
    // has no spaces, a label has one before its value.
    let joined = |t: &str| t.ends_with(TOKEN_SEPARATORS) || t.starts_with(TOKEN_SEPARATORS);
    let glued = |w: &PixelRect| {
        page.unread.iter().chain(&boxes).any(|o| {
            let gap = (o.x - w.right()).max(w.x - o.right());
            o.y < w.bottom() && w.y < o.bottom() && gap < WORD_GAP * w.h
        })
    };
    let plain: Vec<PixelRect> = all_words
        .iter()
        .filter(|w| !valuable(&w.text) && !joined(&w.text) && !glued(&w.rect))
        .map(|w| w.rect)
        .collect();
    let mut boxes: Vec<PixelRect> = boxes
        .into_iter()
        .map(|b| widen_token(img, b, true, &[]))
        .chain(unread.into_iter().map(|u| {
            let stops: Vec<PixelRect> = plain.iter().filter(|p| !overlap(p, &u)).copied().collect();
            widen_token(img, u, true, &stops)
        }))
        .map(|b| line_height(b, &words))
        .collect();
    // The window's own boxes are exact: no underscores to look for below them.
    boxes.extend(text.values.iter().map(|b| widen_token(img, *b, false, &[])));
    let fresh = boxes.len();
    let kept: Vec<PixelRect> = keep.iter().filter(|k| !boxes.iter().any(|b| inside(k, b))).copied().collect();
    boxes.extend(kept);
    let mut image = Rgba { width: img.width, height: img.height, pixels: img.pixels.clone() };
    for b in &boxes {
        black_out(&mut image, b);
    }
    Frame { image, boxes, fresh, took: Duration::ZERO }
}

/// Redacts one window's frames in turn. Boxes stay from frame to frame
/// while the pixels under them stay the same (OCR may miss a value in one
/// frame that it found in the last: a caret over it, a selection starting),
/// and for one more frame after they change.
pub struct Mirror {
    last: Option<(Rgba, Vec<(PixelRect, bool)>)>,
}

impl Mirror {
    pub fn new() -> Self {
        Self { last: None }
    }

    /// Whether `img` shows nothing new since the last frame redacted (a
    /// caret blinking at most), so that frame can stay up.
    pub fn unchanged(&self, img: &Rgba) -> bool {
        self.last.as_ref().is_some_and(|(prev, _)| {
            prev.width == img.width
                && changed_columns(prev, img, &PixelRect::new(0.0, 0.0, img.width as f32, img.height as f32))
                    <= CARET_COLUMNS
        })
    }

    pub fn redact(
        &mut self,
        img: &Rgba,
        page: &OcrPage,
        registry: &Registry,
        enabled: &dyn Fn(&str) -> bool,
        text: &TextLayout,
    ) -> Frame {
        let kept = self.last.as_ref().map(|(prev, boxes)| carry(prev, img, boxes)).unwrap_or_default();
        let keep: Vec<PixelRect> = kept.iter().map(|(b, _)| *b).collect();
        let f = redact_frame(img, page, registry, enabled, text, &keep);
        // New boxes, then kept ones with whether their pixels changed since found.
        let mut boxes: Vec<(PixelRect, bool)> = f.boxes[..f.fresh].iter().map(|b| (*b, false)).collect();
        boxes.extend(kept.into_iter().filter(|(b, _)| f.boxes[f.fresh..].contains(b)));
        self.last = Some((Rgba { width: img.width, height: img.height, pixels: img.pixels.clone() }, boxes));
        f
    }

    /// Forgets the last frame (after a pause).
    pub fn reset(&mut self) {
        self.last = None;
    }
}

impl Default for Mirror {
    fn default() -> Self {
        Self::new()
    }
}

/// The last frame's boxes to keep on `now`: those whose pixels are the same,
/// and those whose pixels changed for the first time (marked so).
fn carry(prev: &Rgba, now: &Rgba, boxes: &[(PixelRect, bool)]) -> Vec<(PixelRect, bool)> {
    let same_size = prev.width == now.width && prev.height == now.height;
    boxes
        .iter()
        .filter_map(|&(b, aged)| {
            let moved = !same_size
                || changed_columns(prev, now, &PixelRect::new(b.x - PAD, b.y - PAD, b.w + 2.0 * PAD, b.h + 2.0 * PAD))
                    > CARET_COLUMNS;
            match (moved, aged) {
                (false, _) => Some((b, aged)),
                (true, false) => Some((b, true)),
                (true, true) => None,
            }
        })
        .collect()
}

/// Columns of `r` in which any pixel differs between `a` and `b` (same size).
fn changed_columns(a: &Rgba, b: &Rgba, r: &PixelRect) -> usize {
    let w = a.width as usize;
    let (x0, x1) = ((r.x.max(0.0) as usize).min(w), (r.right().max(0.0) as usize).min(w));
    let h = a.height as usize;
    let (y0, y1) = ((r.y.max(0.0) as usize).min(h), (r.bottom().max(0.0) as usize).min(h));
    let (pa, pb) = (a.pixels.as_chunks::<4>().0, b.pixels.as_chunks::<4>().0);
    let mut changed = vec![false; x1.saturating_sub(x0)];
    for y in y0..y1 {
        let (ra, rb) = (&pa[y * w + x0..y * w + x1], &pb[y * w + x0..y * w + x1]);
        for ((c, p), q) in changed.iter_mut().zip(ra).zip(rb) {
            *c |= p != q;
        }
    }
    changed.into_iter().filter(|c| *c).count()
}

/// A short group made mostly of digits and the letters OCR reads digits as
/// in code fonts ("lelß" for "1010", "eøøe" for "0000").
fn digit_like(t: &str) -> bool {
    let n = t.chars().count();
    let like = t.chars().filter(|c| c.is_ascii_digit() || "oOøØeQDlI|ßSBZ".contains(*c)).count();
    (1..=6).contains(&n) && like * 2 >= n
}

/// A reading with words OCR split at a lone '.', '@', '_', '-' or '/'
/// joined back when the gaps are under a space ("giulia" "." "ferraresi@…"
/// in code fonts, where a dot has a whole letter's width).
fn join_separators(lines: &[Vec<OcrWord>]) -> Vec<Vec<OcrWord>> {
    lines
        .iter()
        .map(|l| {
            let mut out: Vec<OcrWord> = Vec::new();
            let mut glue = false;
            for w in l {
                let lone = w.text.chars().count() == 1 && w.text.starts_with(TOKEN_SEPARATORS);
                let close =
                    out.last().is_some_and(|p: &OcrWord| w.rect.x - p.rect.right() < 0.7 * w.rect.h.max(p.rect.h));
                match out.last_mut() {
                    Some(p) if close && (lone || glue) => {
                        p.text.push_str(&w.text);
                        p.rect = p.rect.union(&w.rect);
                    }
                    _ => out.push(OcrWord { text: w.text.clone(), rect: w.rect }),
                }
                glue = lone;
            }
            out
        })
        .collect()
}

/// A reading with the letters OCR takes a code font's slashed zero for
/// ('o', 'ø', 'e', 'Q', 'D') read as 0 in words that look like numbers
/// (with a digit, or made of such letters alone): "IT6e XØ54 oøøe" is
/// "IT60 X054 0000". Scanned besides the readings themselves, so it can
/// only add boxes.
fn zero_lookalikes(lines: &[Vec<OcrWord>]) -> Vec<Vec<OcrWord>> {
    let zero = |c: char| matches!(c, 'o' | 'O' | 'ø' | 'Ø' | 'e' | 'Q' | 'D');
    lines
        .iter()
        .map(|l| {
            l.iter()
                .map(|w| {
                    let t = w.text.as_str();
                    let numeric = t.contains(|c: char| c.is_ascii_digit())
                        || (t.chars().count() >= 2 && t.chars().all(|c| zero(c) || c.is_ascii_digit()));
                    let text = if numeric {
                        t.chars().map(|c| if zero(c) { '0' } else { c }).collect()
                    } else {
                        t.to_string()
                    };
                    OcrWord { text: Zeroizing::new(text), rect: w.rect }
                })
                .collect()
        })
        .collect()
}

/// Share of `u`'s columns that lie in a control whose text the window
/// reported (a row of toolbar buttons makes one unread area).
fn known_share(u: &PixelRect, known: &[PixelRect]) -> f32 {
    let (x0, x1) = (u.x.floor() as i32, u.right().ceil() as i32);
    let covered = (x0..x1)
        .filter(|&x| {
            let x = x as f32 + 0.5;
            known.iter().any(|k| k.x <= x && x < k.right() && k.y <= u.y + 2.0 && k.bottom() >= u.bottom() - 2.0)
        })
        .count();
    covered as f32 / (x1 - x0).max(1) as f32
}

/// A found value's box grown over the words next to it on its line that
/// could be part of it ([`valuable`]): OCR may match only the first groups
/// of an IBAN when a caret or a selection edge garbles the rest.
fn take_in_neighbours(b: PixelRect, words: &[&OcrWord]) -> PixelRect {
    let mut r = b;
    let row = |r: &PixelRect, a: &PixelRect| a.y.max(r.y) < a.bottom().min(r.bottom()) - r.h.min(a.h) * 0.5;
    loop {
        let next = words.iter().find(|w| {
            let a = w.rect;
            let gap = (a.x - r.right()).max(r.x - a.right());
            // A space is up to about a text height wide in code fonts.
            row(&r, &a) && gap < 1.6 * r.h && r.union(&a) != r && (valuable(&w.text) || digit_like(&w.text))
        });
        match next {
            Some(w) => r = r.union(&w.rect),
            None => return r,
        }
    }
}

fn overlap(a: &PixelRect, b: &PixelRect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

/// `b` grown to the top and bottom of the words on its line.
fn line_height(b: PixelRect, words: &[PixelRect]) -> PixelRect {
    words
        .iter()
        .filter(|w| w.y.max(b.y) < w.bottom().min(b.bottom()) - 0.5 * w.h.min(b.h))
        .fold(b, |r, w| PixelRect::from_corners((r.x, r.y.min(w.y)), (r.right(), r.bottom().max(w.bottom()))))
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

/// Grows a box sideways over the rest of its token on the image itself, and
/// up and down over glyph parts it cut off: ink
/// (anything unlike the row's commonest colour) with no gap as wide as a
/// space. OCR can split a token where a selection starts and match only
/// part of it; the pixels don't. On a selection band the band itself is
/// unlike the row, so a box there grows over the whole selected run.
fn widen_token(img: &Rgba, b: PixelRect, underscores: bool, stops: &[PixelRect]) -> PixelRect {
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
    let inky =
        |x: usize, y: usize| (0..3).map(|i| (i32::from(px[y * w + x][i]) - i32::from(bg[i])).abs()).sum::<i32>() > 120;
    // Underscores, at the foot of the line: short runs of ink there join a
    // token ("ghp_a1"), long ones are underlines or borders and don't.
    let mut foot = vec![false; w];
    let foot_rows = if underscores { y1..((b.bottom() + b.h * 0.35) as usize).min(h) } else { 0..0 };
    for y in foot_rows {
        let mut x = 0;
        while x < w {
            let s = x;
            while x < w && inky(x, y) {
                x += 1;
            }
            if x > s && ((x - s) as f32) < 3.0 * b.h {
                foot[s..x].fill(true);
            }
            x += 1;
        }
    }
    // Columns of `stops` on this line: growth ends there.
    let mut stop = vec![false; w];
    for s in stops.iter().filter(|s| s.y < y1 as f32 && s.bottom() > y0 as f32) {
        stop[(s.x.max(0.0) as usize).min(w)..(s.right().max(0.0) as usize).min(w)].fill(true);
    }
    let stopped = |x: usize| stop[x];
    let ink = |x: usize| foot[x] || (y0..y1).any(|y| inky(x, y));
    let gap = (b.h * WORD_GAP).max(2.0) as usize;
    let (mut left, mut right) = ((b.x.max(0.0) as usize).min(w), (b.right().max(0.0) as usize).min(w));
    let mut blank = 0;
    let start = right;
    for x in start..w {
        if stopped(x) {
            break;
        }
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
        if stopped(x) {
            break;
        }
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
    // Up and down over rows with ink across the box, up to half its height:
    // glyph tops and tails OCR left out of the word's box.
    let row_ink = |y: usize| {
        (left..right).any(|x| (0..3).map(|i| (i32::from(px[y * w + x][i]) - i32::from(bg[i])).abs()).sum::<i32>() > 120)
    };
    let reach = (b.h * 0.5) as usize;
    let (mut top, mut bottom) = ((b.y.max(0.0) as usize).min(h), (b.bottom().max(0.0) as usize).min(h));
    while top > 0 && (b.y as usize).saturating_sub(top - 1) <= reach && row_ink(top - 1) {
        top -= 1;
    }
    while bottom < h && bottom.saturating_sub(b.bottom() as usize) < reach && row_ink(bottom) {
        bottom += 1;
    }
    PixelRect::new(left as f32, top as f32, (right - left) as f32, (bottom - top) as f32)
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

/// Picks the values in a piece of the window's own text (byte ranges).
pub type Find<'a> = &'a dyn Fn(&str) -> Vec<Range<usize>>;
/// Reads the window's own text and where it is (UI Automation on Windows).
pub type TextReader = Box<dyn FnMut(Find) -> TextLayout>;

impl Session {
    /// Starts the worker. `capture` returns the window's current pixels, or
    /// None when it can't (closed, minimised); `ocr` reads a frame; `text`
    /// makes, on a thread of its own, a reader of the window's own text, if
    /// the window offers one.
    pub fn start<C, O, T>(mut capture: C, ocr: O, text: T, registry: Registry, enabled: Vec<String>) -> Self
    where
        C: FnMut() -> Option<Rgba> + Send + 'static,
        O: Fn(&Rgba) -> Result<OcrPage, OcrError> + Send + 'static,
        T: FnOnce() -> Option<TextReader> + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(Status::Starting));
        let (s, st) = (stop.clone(), status.clone());
        let registry = Arc::new(registry);
        let enabled = Arc::new(enabled);
        // The text thread reads the window's text when asked, frame number in, (number, layout) out.
        let (ask, asked) = mpsc::channel::<u64>();
        let (told, answer) = mpsc::channel::<(u64, TextLayout)>();
        let (reg, on) = (registry.clone(), enabled.clone());
        std::thread::spawn(move || {
            let Some(mut read) = text() else { return };
            let find = |t: &str| {
                reg.scan(t, Source::Ocr, |id| on.iter().any(|e| e == id)).into_iter().map(|m| m.range).collect()
            };
            while let Ok(mut n) = asked.recv() {
                // Only the latest request matters.
                while let Ok(m) = asked.try_recv() {
                    n = m;
                }
                if told.send((n, read(&find))).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let is_on = |id: &str| enabled.iter().any(|e| e == id);
            let mut mirror = Mirror::new();
            let (mut failed, mut n) = (0, 0u64);
            while !s.load(Ordering::Relaxed) {
                let t0 = Instant::now();
                n += 1;
                // Read in parallel with capture and OCR: the text read brackets the capture.
                let _ = ask.send(n);
                let img = capture();
                failed = if img.is_some() { 0 } else { failed + 1 };
                let idle = img.as_ref().is_some_and(|i| mirror.unchanged(i));
                let next = match img {
                    // A capture fails now and then: the last redacted frame
                    // stays up (it shows nothing new) unless it keeps failing.
                    None if failed < PAUSE_AFTER => None,
                    None => Some(Status::Paused("The window can't be captured (closed or minimised).")),
                    // Nothing new on screen: the last frame stays up, no OCR.
                    Some(_) if idle => None,
                    Some(img) => match ocr(&img) {
                        Err(_) => Some(Status::Paused("OCR failed on this frame.")),
                        Ok(page) => {
                            let layout = latest_text(&answer, n);
                            let mut f = mirror.redact(&img, &page, &registry, &is_on, &layout);
                            f.took = t0.elapsed();
                            Some(Status::Live(Arc::new(f)))
                        }
                    },
                };
                if s.load(Ordering::Relaxed) {
                    break;
                }
                if let Some(next) = next {
                    if matches!(next, Status::Paused(_)) {
                        mirror.reset();
                    }
                    *st.lock().unwrap_or_else(|e| e.into_inner()) = next;
                }
                let pace = if idle { IDLE_FRAME_TIME } else { MIN_FRAME_TIME };
                std::thread::sleep(pace.saturating_sub(t0.elapsed()));
            }
        });
        Self { stop, status }
    }

    /// What to show now.
    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// The window's text as read for frame `n`; empty if the window offers none
/// or it takes too long (OCR alone then covers the frame).
fn latest_text(answer: &mpsc::Receiver<(u64, TextLayout)>, n: u64) -> TextLayout {
    let deadline = Instant::now() + TEXT_WAIT;
    loop {
        match answer.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok((m, layout)) if m >= n => return layout,
            Ok(_) => continue, // an answer for an earlier frame
            Err(_) => return TextLayout::default(),
        }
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
        let b = widen_token(&img, PixelRect::new(30.0, 2.0, 20.0, 16.0), true, &[]);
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
    fn boxes_stay_while_their_pixels_do_and_one_frame_after() {
        let (a, mut b) = (white(100, 40), white(100, 40));
        let boxes = vec![(PixelRect::new(10.0, 10.0, 30.0, 16.0), false)];
        // A caret blinking inside the box: still the same text.
        for y in 10..26 {
            let i = (y * 100 + 20) * 4;
            b.pixels[i..i + 3].copy_from_slice(&[0, 0, 0]);
        }
        assert_eq!(carry(&a, &b, &boxes), boxes);
        assert!(Mirror { last: Some((a.clone(), boxes.clone())) }.unchanged(&b));
        // The text changed: kept once more, then dropped.
        for y in 12..20 {
            for x in 12..30 {
                let i = (y * 100 + x) * 4;
                b.pixels[i..i + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
        let once = carry(&a, &b, &boxes);
        assert_eq!(once, vec![(boxes[0].0, true)]);
        assert!(carry(&a, &b, &once).is_empty());
        assert!(!Mirror { last: Some((a, boxes)) }.unchanged(&b));
    }

    #[test]
    fn carets_are_erased_and_letters_kept() {
        // A word 12 px high read at 10..22; a 2-px caret from 6 to 28 and a
        // letter stem as high as the word.
        let mut img = white(120, 34);
        let px = img.pixels.as_chunks_mut::<4>().0;
        for y in 6..28 {
            px[y * 120 + 50] = [0, 0, 0, 255];
            px[y * 120 + 51] = [0, 0, 0, 255];
        }
        for y in 10..22 {
            px[y * 120 + 20] = [0, 0, 0, 255];
        }
        let read = vec![vec![word("ab", 10.0), word("cd", 60.0)]];
        let read: Vec<Vec<OcrWord>> = read
            .into_iter()
            .map(|l| {
                l.into_iter()
                    .map(|mut w| {
                        w.rect = PixelRect::new(w.rect.x, 10.0, w.rect.w, 12.0);
                        w
                    })
                    .collect()
            })
            .collect();
        erase_carets(&mut img, [255, 255, 255, 255], &read);
        let at = |x: usize, y: usize| img.pixels[(y * 120 + x) * 4];
        assert_eq!((at(50, 15), at(51, 15)), (255, 255), "caret gone");
        assert_eq!(at(20, 15), 0, "letter kept");
    }

    #[test]
    fn zero_lookalikes_in_numbers_read_as_zero() {
        let w = |t: &str| OcrWord { text: Zeroizing::new(t.into()), rect: PixelRect::new(0.0, 0.0, 1.0, 1.0) };
        let lines = vec![vec![w("IBAN:"), w("IT6e"), w("XØ54"), w("oøøe"), w("Do"), w("note")]];
        let z = zero_lookalikes(&lines);
        let t: Vec<&str> = z[0].iter().map(|w| w.text.as_str()).collect();
        assert_eq!(t, ["IBAN:", "IT60", "X054", "0000", "00", "note"]);
    }

    #[test]
    fn words_split_at_a_dot_are_joined() {
        let w = |t: &str, x: f32, wd: f32| OcrWord {
            text: Zeroizing::new(t.into()),
            rect: PixelRect::new(x, 0.0, wd, 10.0),
        };
        let lines =
            vec![vec![w("a", 0.0, 8.0), w("giulia", 20.0, 50.0), w(".", 73.0, 4.0), w("ferraresi@x.org", 80.0, 120.0)]];
        let j = join_separators(&lines);
        let t: Vec<&str> = j[0].iter().map(|w| w.text.as_str()).collect();
        assert_eq!(t, ["a", "giulia.ferraresi@x.org"]);
        assert!(digit_like("lelß") && digit_like("eøøe") && !digit_like("per") && !digit_like("documenti"));
    }

    #[test]
    fn words_that_could_be_values() {
        for v in ["4111", "a@b", "giulia.ferraresi*xample.org", "ghp_a1", "rossi.fake", "x-y", "rossi.-:a"] {
            assert!(valuable(v), "{v}");
        }
        for w in ["Ciao", "Giulia,", "documenti.", "IBAN:", "(note", "e'", "...", "Ok,"] {
            assert!(!valuable(w), "{w}");
        }
        assert!(key_like("alB2a1B2a1B2a1B2a1B2a1B2a1B2"));
        assert!(!key_like("precipitevolissimevolmente") && !key_like("2026-12-10"));
    }

    #[test]
    fn readings_that_disagree_on_a_value_are_unread() {
        let w = |t: &str, x: f32| OcrWord { text: Zeroizing::new(t.into()), rect: PixelRect::new(x, 0.0, 60.0, 20.0) };
        let a = vec![vec![w("Server:", 0.0), w("192.168.1020", 70.0), w("ok", 140.0)]];
        let b = vec![vec![w("Server:", 0.0), w("19216810.20", 70.0), w("o", 140.0)]];
        let d = disagreements(&[a, b]);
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
        let out = flatten(&img, &[]);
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
        let f = redact_frame(&img, &page, &Registry::with_default_rules(), &|_| true, &TextLayout::default(), &[]);
        assert_eq!(black_share(&f.image, &email.rect), 1.0);
        assert_eq!(black_share(&f.image, &page.unread[0]), 1.0);
        // The label stays readable.
        assert_eq!(black_share(&f.image, &PixelRect::new(10.0, 10.0, 30.0, 16.0)), 0.0);
        // A switched-off rule is not applied.
        let off = redact_frame(
            &img,
            &page,
            &Registry::with_default_rules(),
            &|id| id != "email",
            &TextLayout::default(),
            &[],
        );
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
        let s = Session::start(|| None, |_| unreachable!(), || None, Registry::with_default_rules(), rules());
        assert!(matches!(wait_for(&s, |s| matches!(s, Status::Paused(_))), Status::Paused(_)));
        // OCR fails: paused, never the raw frame.
        let s = Session::start(
            || Some(white(50, 20)),
            |_| Err(OcrError::NoLanguage),
            || None,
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
            || None,
            Registry::with_default_rules(),
            vec!["email".to_string()],
        );
        match wait_for(&s, |s| matches!(s, Status::Live(_))) {
            Status::Live(f) => assert_eq!(black_share(&f.image, &email.rect), 1.0),
            _ => panic!("no frame"),
        }
    }
}
