//! Platform-independent OCR types and the mapping from text matches back
//! to word bounding boxes. The OCR engine itself lives in `platform`.

use crate::raster::{PixelRect, Rgba};
use std::ops::Range;
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct OcrWord {
    pub text: Zeroizing<String>,
    /// In original image pixels.
    pub rect: PixelRect,
}

pub struct OcrPage {
    /// BCP-47 tag of the recognizer language, e.g. "it-IT".
    pub language: String,
    /// All passes merged (duplicates removed by overlapping boxes).
    pub lines: Vec<Vec<OcrWord>>,
    /// Each pass's own reading. Detection also runs on these, so a value
    /// misread by one pass is still found if another pass read it right.
    pub passes: Vec<Vec<Vec<OcrWord>>>,
    /// Areas that look like text but where no pass recognised any word.
    pub unread: Vec<PixelRect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OcrError {
    /// None of the user's profile languages has an OCR pack installed.
    NoLanguage,
    Failed(String),
}

impl std::fmt::Display for OcrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoLanguage => f.write_str(
                "No OCR language is available for your Windows display languages. Install one in \
                 Settings > Time & language > Language & region > (your language) > Language options > \
                 Optical character recognition. You can still draw boxes by hand.",
            ),
            Self::Failed(e) => write!(f, "OCR failed: {e}. You can still draw boxes by hand."),
        }
    }
}

/// A single OCR engine call. Implemented per platform.
pub trait Recognizer {
    /// BCP-47 tag of the recognizer language.
    fn language(&self) -> String;
    /// Largest width/height the engine accepts.
    fn max_dimension(&self) -> u32;
    /// Lines of words, with boxes in `img`'s own pixel coordinates.
    fn recognize(&self, img: &Rgba) -> Result<Vec<Vec<OcrWord>>, OcrError>;
}

/// How many OCR passes to run on an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Passes {
    /// One pass on the image as is: for clean renderings of vector text.
    One,
    /// Every pass of [`recognize_robust`].
    Full,
}

/// OCR with `passes`.
pub fn recognize(rec: &dyn Recognizer, img: &Rgba, passes: Passes) -> Result<OcrPage, OcrError> {
    match passes {
        Passes::Full => recognize_robust(rec, img),
        Passes::One => {
            let longest = img.width.max(img.height).max(1) as f32;
            let scale = (rec.max_dimension().max(1) as f32 / longest).min(1.0);
            let lines = run_pass(rec, img, scale, Prep::None)?;
            let read: Vec<PixelRect> = lines.iter().flatten().map(|w| w.rect).collect();
            let unread = unread_regions(img, &read);
            Ok(OcrPage { language: rec.language(), lines: lines.clone(), passes: vec![lines], unread })
        }
    }
}

/// Text shorter than this (median word height, px) is upscaled.
const SMALL_TEXT_PX: f32 = 20.0;
/// Height small text is scaled up to.
const TARGET_TEXT_PX: f32 = 32.0;
const MAX_UPSCALE: f32 = 4.0;

/// OCR in several passes, merged, because a silently skipped line is the
/// worst failure for a redaction tool:
/// 1. the image as is (downscaled only if above the engine limit);
/// 2. if the median text height is small, the image upscaled so text is
///    about [`TARGET_TEXT_PX`] tall (decided by text size, not image size,
///    so large screenshots with small text are upscaled too);
/// 3. a preprocessed copy (grayscale, contrast stretch, dark mode inverted)
///    at 2x.
///
/// Words found by a later pass are added only where no earlier word overlaps.
pub fn recognize_robust(rec: &dyn Recognizer, img: &Rgba) -> Result<OcrPage, OcrError> {
    let longest = img.width.max(img.height).max(1) as f32;
    let cap = rec.max_dimension().max(1) as f32 / longest;

    let base = cap.min(1.0);
    let first = run_pass(rec, img, base, Prep::None)?;
    let median = median_height(&first);
    let mut merged = Vec::new();
    let mut passes = vec![first.clone()];
    merge_lines(&mut merged, first);

    let up = match median {
        Some(h) if h >= SMALL_TEXT_PX => 1.0,
        Some(h) => (TARGET_TEXT_PX / h).clamp(2.0, MAX_UPSCALE),
        None => 2.0, // nothing found: maybe the text is just too small
    }
    .min(cap);
    // Later passes are best effort: a failure keeps what we already have.
    if up > base * 1.25
        && let Ok(lines) = run_pass(rec, img, up, Prep::None)
    {
        passes.push(lines.clone());
        merge_lines(&mut merged, lines);
    }
    for prep in [Prep::Contrast, Prep::Sharpen] {
        if let Ok(lines) = run_pass(rec, img, 2.0f32.min(cap), prep) {
            passes.push(lines.clone());
            merge_lines(&mut merged, lines);
        }
    }

    // Second engine: Windows OCR drops some lines entirely (runs of one
    // digit) and misreads others. PaddleOCR's reading is a pass of its own
    // (detection runs on it too) and fills the gaps in the merged text. It
    // reads every page: gated to the areas Windows OCR doubted, it lost
    // detections on all test corpora (docs/decisions.md).
    let second = {
        let _lease = MemoryLease::take(crate::paddle::memory_needed(img));
        crate::paddle::read_page(img)
    };
    if !second.is_empty() {
        passes.push(second.clone());
        merge_lines(&mut merged, second);
    }

    merged.sort_by(|a, b| line_box(a).y.total_cmp(&line_box(b).y));
    let read: Vec<PixelRect> = merged.iter().flatten().map(|w| w.rect).collect();
    let unread = unread_regions(img, &read);
    Ok(OcrPage { language: rec.language(), lines: merged, passes, unread })
}

/// Whether a word read by OCR could be (part of) a value: it holds a digit
/// or '@', or signs between letters ("rossi.fake", "a_b", "x*y": an
/// address or key misread). Plain words, also with a comma or a full stop
/// after them, are not.
pub fn valuable(t: &str) -> bool {
    let c: Vec<char> = t.chars().collect();
    // A run of signs between letters counts too ("rossi.-:a": a selection
    // edge garbled the '.' and '@').
    let inner = c.iter().position(|c| c.is_alphanumeric()).zip(c.iter().rposition(|c| c.is_alphanumeric()));
    c.iter().any(|c| c.is_ascii_digit() || *c == '@')
        || inner.is_some_and(|(a, b)| c[a..b].iter().any(|c| !c.is_alphanumeric() && !c.is_whitespace()))
}

/// Boxes of value-like words ([`valuable`]) that two readings put on the
/// same spot with different text.
pub fn disagreements(readings: &[Vec<Vec<OcrWord>>]) -> Vec<PixelRect> {
    let mut out = Vec::new();
    for (i, a) in readings.iter().enumerate() {
        for b in &readings[i + 1..] {
            for wa in a.iter().flatten() {
                for wb in b.iter().flatten() {
                    if same_spot(&wa.rect, &wb.rect) && wa.text != wb.text && (valuable(&wa.text) || valuable(&wb.text))
                    {
                        out.push(wa.rect.union(&wb.rect));
                    }
                }
            }
        }
    }
    out
}

/// Image preparation for one OCR pass.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Prep {
    None,
    /// Grayscale, contrast stretch, dark mode inverted.
    Contrast,
    /// Unsharp mask (for blurred text), then as `Contrast`.
    Sharpen,
}

/// One engine call on a scaled (and optionally preprocessed) copy; boxes
/// are mapped back to `img` coordinates.
fn run_pass(rec: &dyn Recognizer, img: &Rgba, scale: f32, prep: Prep) -> Result<Vec<Vec<OcrWord>>, OcrError> {
    let pixels = (img.width as f64 * scale as f64) * (img.height as f64 * scale as f64);
    let per_pixel = if prep == Prep::Sharpen { SHARPEN_BYTES_PER_PIXEL } else { PASS_BYTES_PER_PIXEL };
    let _lease = MemoryLease::take((pixels * per_pixel) as usize);
    let unscaled = (scale - 1.0).abs() < 1e-3;
    let preprocess = prep != Prep::None;
    let mut owned = (!unscaled || preprocess).then(|| if unscaled { img.clone() } else { img.resized(scale) });
    if let Some(o) = &mut owned {
        if prep == Prep::Sharpen {
            o.sharpen(SHARPEN_SIGMA * scale.max(1.0));
        }
        if preprocess {
            o.preprocess_for_ocr();
        }
    }
    let target = owned.as_ref().unwrap_or(img);
    let (sx, sy) = (target.width as f32 / img.width as f32, target.height as f32 / img.height as f32);
    let mut lines = rec.recognize(target)?;
    for w in lines.iter_mut().flatten() {
        w.rect = PixelRect::new(w.rect.x / sx, w.rect.y / sy, w.rect.w / sx, w.rect.h / sy);
    }
    Ok(lines)
}

/// Memory all OCR passes running at once may use, process-wide. Several
/// pages are OCR'd in parallel (the export check, the harness), and a pass
/// on a page upscaled 2x to 4x needs hundreds of MB; without a limit six of
/// them at once took 2.4 GB. A pass that doesn't fit waits for others to
/// finish; one larger than the whole budget runs alone.
pub const OCR_MEMORY_BUDGET: usize = 1 << 30;

/// Estimated bytes per pixel of the image a pass reads: IVRed's scaled copy,
/// the BGRA copy and the Windows bitmap (4 bytes each), plus the engine's
/// own working memory.
const PASS_BYTES_PER_PIXEL: f64 = 16.0;
/// The unsharp mask also builds floating-point copies (blur passes).
const SHARPEN_BYTES_PER_PIXEL: f64 = 48.0;

static BUDGET_USED: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
static BUDGET_FREED: std::sync::Condvar = std::sync::Condvar::new();

/// A share of [`OCR_MEMORY_BUDGET`], given back when dropped.
struct MemoryLease(usize);

impl MemoryLease {
    fn take(bytes: usize) -> Self {
        let bytes = bytes.min(OCR_MEMORY_BUDGET);
        let mut used = BUDGET_USED.lock().unwrap_or_else(|e| e.into_inner());
        while *used + bytes > OCR_MEMORY_BUDGET {
            used = BUDGET_FREED.wait(used).unwrap_or_else(|e| e.into_inner());
        }
        *used += bytes;
        Self(bytes)
    }
}

impl Drop for MemoryLease {
    fn drop(&mut self) {
        let mut used = BUDGET_USED.lock().unwrap_or_else(|e| e.into_inner());
        *used -= self.0;
        BUDGET_FREED.notify_all();
    }
}

fn median_height(lines: &[Vec<OcrWord>]) -> Option<f32> {
    let mut h: Vec<f32> = lines.iter().flatten().map(|w| w.rect.h).collect();
    h.sort_by(f32::total_cmp);
    h.get(h.len() / 2).copied()
}

fn line_box(words: &[OcrWord]) -> PixelRect {
    words.iter().skip(1).fold(words[0].rect, |acc, w| acc.union(&w.rect))
}

fn intersection(a: &PixelRect, b: &PixelRect) -> (f32, f32) {
    ((a.right().min(b.right()) - a.x.max(b.x)).max(0.0), (a.bottom().min(b.bottom()) - a.y.max(b.y)).max(0.0))
}

/// Two boxes are the same spot if they overlap by more than half of the smaller one.
pub fn same_spot(a: &PixelRect, b: &PixelRect) -> bool {
    let (iw, ih) = intersection(a, b);
    iw * ih > 0.5 * (a.w * a.h).min(b.w * b.h)
}

/// `big` covers more than half of `small`.
pub fn covers(big: &PixelRect, small: &PixelRect) -> bool {
    let (iw, ih) = intersection(big, small);
    iw * ih > 0.5 * small.w * small.h
}

/// Same text row: vertical overlap over half the smaller height, and
/// horizontally close (so separate columns stay separate lines).
fn same_row(a: &PixelRect, b: &PixelRect) -> bool {
    let (_, ih) = intersection(a, b);
    let gap = (a.x.max(b.x) - a.right().min(b.right())).max(0.0);
    ih > 0.5 * a.h.min(b.h) && gap < 3.0 * a.h.max(b.h)
}

/// Adds words from `new` that no existing word already covers, joining
/// them into an existing line on the same row or adding new lines.
pub fn merge_lines(merged: &mut Vec<Vec<OcrWord>>, new: Vec<Vec<OcrWord>>) {
    for line in new {
        let fresh: Vec<OcrWord> =
            line.into_iter().filter(|w| !merged.iter().flatten().any(|m| same_spot(&m.rect, &w.rect))).collect();
        if fresh.is_empty() {
            continue;
        }
        let fb = line_box(&fresh);
        match merged.iter_mut().find(|l| same_row(&line_box(l), &fb)) {
            Some(target) => {
                target.extend(fresh);
                target.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
            }
            None => merged.push(fresh),
        }
    }
}

/// Maps a box from the engine's deskewed frame back onto the image: the
/// engine reports text rotated `angle_deg` clockwise around the image
/// centre, and boxes as if the page had been straightened. The result is
/// the axis-aligned box around the rotated corners (slightly larger, never
/// smaller, than the word).
pub fn unskew(r: PixelRect, angle_deg: f32, width: f32, height: f32) -> PixelRect {
    if angle_deg.abs() < 0.01 {
        return r;
    }
    let (s, c) = angle_deg.to_radians().sin_cos();
    let (cx, cy) = (width / 2.0, height / 2.0);
    let corners = [(r.x, r.y), (r.right(), r.y), (r.x, r.bottom()), (r.right(), r.bottom())].map(|(x, y)| {
        let (dx, dy) = (x - cx, y - cy);
        (cx + c * dx - s * dy, cy + s * dx + c * dy)
    });
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in corners {
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    PixelRect::from_corners((x0, y0), (x1, y1))
}

/// Code fonts (Consolas, Cascadia) draw a slashed zero, which OCR reads as
/// "Ø": in a word with digits, or made of it alone, it is a zero.
fn slashed_zeros(word: &str) -> std::borrow::Cow<'_, str> {
    let slashed = |c: char| matches!(c, 'Ø' | 'ø');
    if word.contains(slashed) && (word.contains(|c: char| c.is_ascii_digit()) || word.chars().all(slashed)) {
        word.replace(slashed, "0").into()
    } else {
        word.into()
    }
}

/// An email address OCR split after its dots, as in monospace fonts
/// ("mario. rossi@example. com"): the space is not part of it.
fn split_address(left: &str, right: &str) -> bool {
    let after_dot = left.ends_with('.') && right.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit());
    (after_dot || right.starts_with('.')) && (left.contains('@') || right.contains('@'))
}

/// Gaps between OCR words below this fraction of the line height are not
/// spaces (a space is about 0.4-0.6 of the word height in common fonts).
const JOIN_GAP: f32 = 0.3;

/// Characters that hold a URL, address or token together: a single space
/// next to one (OCR's doing) doesn't end the token.
pub const TOKEN_SEPARATORS: [char; 5] = ['.', '/', '@', '_', '-'];

/// Ink runs at least this long (horizontal or vertical) are rules, table
/// borders or frames, not glyphs.
const LINE_RUN: usize = 40;

/// Unsharp-mask radius (in original pixels) for the sharpening pass.
const SHARPEN_SIGMA: f32 = 1.0;

/// Text-likeness thresholds for unread areas (see `looks_like_glyphs`).
const MIN_GLYPH_INK: usize = 15;
const MAX_GLYPH_FILL_PCT: usize = 60;
const MIN_STEM_COLUMNS_PCT: usize = 12;
/// Unread ink this close to a recognised word (in word heights, measured
/// from its box) and at most this wide is treated as part of that word.
const FRAGMENT_GAP: f32 = 0.5;
const FRAGMENT_MAX_W: f32 = 5.0;

/// Side of the grid cells used to find ink, in pixels.
const CELL: u32 = 4;

/// Finds text-like areas with no recognised word on them, so text the OCR
/// engine skipped is flagged instead of silently left unredacted.
///
/// Ink is any pixel clearly different from the dominant (background)
/// luminance. Ink not under a recognised word (plus a margin) is grouped
/// on a coarse grid into connected blobs; glyph-sized blobs (6-120 px tall)
/// are joined per row, and rows wider than tall are returned. Photo-like
/// images (ink everywhere) return nothing: the check is only meaningful on
/// documents and screenshots.
pub fn unread_regions(img: &Rgba, read: &[PixelRect]) -> Vec<PixelRect> {
    let (w, h) = (img.width, img.height);
    if w < CELL || h < CELL {
        return Vec::new();
    }
    let lum: Vec<u8> = img
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let a = u32::from(p[3]);
            let on_white = |c: u8| (u32::from(c) * a + 255 * (255 - a)) / 255;
            ((on_white(p[0]) * 299 + on_white(p[1]) * 587 + on_white(p[2]) * 114) / 1000) as u8
        })
        .collect();
    let mut hist = [0u32; 256];
    lum.iter().for_each(|&v| hist[v as usize] += 1);
    let bg = hist.iter().enumerate().max_by_key(|(_, n)| **n).map_or(255, |(v, _)| v) as i32;
    let is_ink = |v: u8| (i32::from(v) - bg).abs() > 60;
    let ink_total = lum.iter().filter(|&&v| is_ink(v)).count();
    if ink_total * 100 > lum.len() * 35 {
        return Vec::new(); // photo-like
    }

    // Ink mask without table borders and rules: long straight runs.
    let (wu, hu) = (w as usize, h as usize);
    let mut ink: Vec<bool> = lum.iter().map(|&v| is_ink(v)).collect();
    let mut line = vec![false; ink.len()];
    let mut mark_runs = |cells: &mut dyn Iterator<Item = usize>| {
        let mut run: Vec<usize> = Vec::new();
        for i in cells.chain(std::iter::once(usize::MAX)) {
            if i != usize::MAX && ink[i] {
                run.push(i);
            } else {
                if run.len() >= LINE_RUN {
                    run.iter().for_each(|&j| line[j] = true);
                }
                run.clear();
            }
        }
    };
    for y in 0..hu {
        mark_runs(&mut (y * wu..(y + 1) * wu));
    }
    for x in 0..wu {
        mark_runs(&mut (0..hu).map(|y| y * wu + x));
    }
    ink.iter_mut().zip(&line).for_each(|(i, l)| *i &= !l);

    // Grid of cells containing ink not covered by a recognised word.
    let (gw, gh) = (w.div_ceil(CELL) as usize, h.div_ceil(CELL) as usize);
    let mut grid = vec![false; gw * gh];
    let covered = |x: u32, y: u32| {
        read.iter().any(|r| {
            let m = r.h * 0.3; // glyph parts poking out of the word box
            x as f32 >= r.x - m && x as f32 <= r.right() + m && y as f32 >= r.y - m && y as f32 <= r.bottom() + m
        })
    };
    // `free`: ink that is not a line and not under a recognised word.
    let mut free = vec![false; ink.len()];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            if ink[i] && !covered(x, y) {
                free[i] = true;
                grid[(y / CELL) as usize * gw + (x / CELL) as usize] = true;
            }
        }
    }

    // Connected components (8-neighbourhood) over the grid.
    let mut seen = vec![false; grid.len()];
    let mut blobs: Vec<PixelRect> = Vec::new();
    for start in 0..grid.len() {
        if !grid[start] || seen[start] {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(c) = stack.pop() {
            let (cx, cy) = (c % gw, c / gw);
            (x0, y0, x1, y1) = (x0.min(cx), y0.min(cy), x1.max(cx), y1.max(cy));
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (nx, ny) = (cx as i64 + dx, cy as i64 + dy);
                    if nx < 0 || ny < 0 || nx >= gw as i64 || ny >= gh as i64 {
                        continue;
                    }
                    let n = ny as usize * gw + nx as usize;
                    if grid[n] && !seen[n] {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
        }
        let c = CELL as f32;
        blobs.push(PixelRect::new(x0 as f32 * c, y0 as f32 * c, (x1 - x0 + 1) as f32 * c, (y1 - y0 + 1) as f32 * c));
    }

    // Glyph-sized blobs only, joined into rows.
    let mut rows: Vec<PixelRect> = Vec::new();
    let text_like = |b: &PixelRect| looks_like_glyphs(&free, wu, hu, b);
    // A short piece of ink touching a recognised word on the same row is the
    // rest of that word (the engine's box was too tight), not unread text.
    let fragment = |b: &PixelRect| {
        read.iter().any(|r| {
            let touching = (b.x - r.right()).max(r.x - b.right()) <= FRAGMENT_GAP * r.h;
            touching && intersection(r, b).1 > 0.5 * r.h.min(b.h) && b.w <= FRAGMENT_MAX_W * r.h
        })
    };
    let candidates = blobs.into_iter().filter(|b| (6.0..=120.0).contains(&b.h) && b.w >= 4.0);
    for b in candidates.filter(|b| text_like(b) && !fragment(b)) {
        match rows.iter_mut().find(|r| same_row(r, &b)) {
            Some(r) => *r = r.union(&b),
            None => rows.push(b),
        }
    }
    // A row of text is wider than tall; lone specks and icons are dropped.
    rows.retain(|r| r.w >= 1.5 * r.h);
    rows.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    rows.truncate(50);
    rows
}

/// Whether the ink inside `r` looks like glyphs rather than dotted lines,
/// underlines, form borders, scan specks or solid shapes.
///
/// Glyphs have vertical strokes (stems of l, d, m, n, 1…) spanning a good
/// part of their height; thin horizontal strokes and specks do not. Solid
/// shapes (logos, filled boxes) are almost entirely ink; text is not.
fn looks_like_glyphs(free: &[bool], width: usize, height: usize, r: &PixelRect) -> bool {
    let x0 = (r.x.max(0.0) as usize).min(width);
    let y0 = (r.y.max(0.0) as usize).min(height);
    let x1 = (r.right().ceil() as usize).min(width);
    let y1 = (r.bottom().ceil() as usize).min(height);
    // Tight ink box and ink count.
    let (mut tx0, mut ty0, mut tx1, mut ty1, mut count) = (usize::MAX, usize::MAX, 0, 0, 0usize);
    for y in y0..y1 {
        for x in x0..x1 {
            if free[y * width + x] {
                (tx0, ty0, tx1, ty1) = (tx0.min(x), ty0.min(y), tx1.max(x + 1), ty1.max(y + 1));
                count += 1;
            }
        }
    }
    if count < MIN_GLYPH_INK || ty1 <= ty0 {
        return false;
    }
    let ink_h = ty1 - ty0;
    if ink_h < 6 || count * 100 > (tx1 - tx0) * ink_h * MAX_GLYPH_FILL_PCT {
        return false;
    }
    // Columns whose longest vertical ink run is a real stroke.
    let stroke = (ink_h * 2 / 5).max(3);
    let (mut inked, mut stems) = (0usize, 0usize);
    for x in tx0..tx1 {
        let (mut best, mut run) = (0, 0);
        for y in ty0..ty1 {
            run = if free[y * width + x] { run + 1 } else { 0 };
            best = best.max(run);
        }
        if best > 0 {
            inked += 1;
            stems += usize::from(best >= stroke);
        }
    }
    stems * 100 >= inked * MIN_STEM_COLUMNS_PCT && stems >= 2
}

struct WordSpan {
    range: Range<usize>,
    line: usize,
    rect: PixelRect,
    chars: usize,
}

/// The OCR result flattened to text (words joined by spaces, lines by
/// newlines) plus where each word sits, so detector matches on the text can
/// be turned into boxes on the image.
pub struct OcrText {
    pub text: Zeroizing<String>,
    spans: Vec<WordSpan>,
}

impl OcrText {
    /// Every word's box.
    pub fn word_rects(&self) -> impl Iterator<Item = PixelRect> + '_ {
        self.spans.iter().map(|s| s.rect)
    }

    pub fn new(lines: &[Vec<OcrWord>]) -> Self {
        // Lines on the same visual row (form/table cells: "pwd:" | "value")
        // become one text line, left to right, so label-based rules see the
        // label and the value together.
        let mut rows: Vec<(PixelRect, Vec<&OcrWord>)> = Vec::new();
        for l in lines.iter().filter(|l| !l.is_empty()) {
            let b = line_box(l);
            let row = rows.iter_mut().find(|(r, _)| intersection(r, &b).1 > 0.5 * r.h.min(b.h));
            match row {
                Some((r, words)) => {
                    *r = r.union(&b);
                    words.extend(l.iter());
                }
                None => rows.push((b, l.iter().collect())),
            }
        }
        rows.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
        for (_, words) in &mut rows {
            words.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
        }

        let mut text = Zeroizing::new(String::new());
        let mut spans = Vec::new();
        for (line, (_, words)) in rows.iter().enumerate() {
            if line > 0 {
                text.push('\n');
            }
            // The engine splits punctuation into separate words ("https" ":"
            // "//" "x.eu"). Words closer than a real space are joined back
            // without one, so URLs and tokens survive.
            let mut heights: Vec<f32> = words.iter().map(|w| w.rect.h).collect();
            heights.sort_by(f32::total_cmp);
            let line_h = heights.get(heights.len() / 2).copied().unwrap_or(0.0);
            for (i, w) in words.iter().enumerate() {
                if i > 0
                    && w.rect.x - words[i - 1].rect.right() >= JOIN_GAP * line_h
                    && !split_address(&text[text.rfind([' ', '\n']).map_or(0, |i| i + 1)..], &w.text)
                {
                    text.push(' ');
                }
                let start = text.len();
                let word = slashed_zeros(&w.text);
                text.push_str(&word);
                spans.push(WordSpan { range: start..text.len(), line, rect: w.rect, chars: word.chars().count() });
            }
        }
        Self { text, spans }
    }

    /// `range` grown to the whole run of text without spaces around it, so a
    /// box never ends mid-token: when OCR cuts a token short, or a rule
    /// matches only part of it (the digits before the `:` of a bot token
    /// look like a phone number), the rest of the run is hidden too. A
    /// leading label joined to the value ("password=", "Tel:") is not part
    /// of it and stays visible.
    pub fn token_range(&self, range: &Range<usize>) -> Range<usize> {
        let t: &str = &self.text;
        let (a, b) = (range.start.min(t.len()), range.end.min(t.len()));
        // OCR sometimes puts a space inside a URL or address ("http://www
        // .example.it/"): a single space next to a separator doesn't end it.
        // A run ending in "." followed by a capital is the end of a sentence.
        let joins = |left: &str, right: &str| {
            right.starts_with(TOKEN_SEPARATORS)
                || left.ends_with(['/', '@', '_', '-'])
                || (left.ends_with('.') && !right.starts_with(char::is_uppercase))
        };
        let mut end = t[b..].find(char::is_whitespace).map_or(t.len(), |i| b + i);
        while t[end..].starts_with(' ') && !t[end + 1..].starts_with(char::is_whitespace) && end + 1 < t.len() {
            let next_end = t[end + 1..].find(char::is_whitespace).map_or(t.len(), |i| end + 1 + i);
            let left_start = t[..end].rfind(char::is_whitespace).map_or(0, |i| i + 1);
            if !joins(&t[left_start..end], &t[end + 1..next_end]) {
                break;
            }
            end = next_end;
        }
        let run_start = |to: usize| {
            t[..to].char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8())
        };
        let mut start = run_start(a);
        let prefix = &t[start..a];
        let label = prefix
            .strip_suffix(['=', ':'])
            .is_some_and(|l| !l.is_empty() && l.chars().all(|c| c.is_alphabetic() || matches!(c, '_' | '-' | '.')));
        if label {
            return a..end;
        }
        while start >= 2 && t[..start].ends_with(' ') && !t[..start - 1].ends_with(char::is_whitespace) {
            let prev_start = run_start(start - 1);
            let (left, right) = (&t[prev_start..start - 1], &t[start..end]);
            if left.ends_with([':', '=']) || !joins(left, right) {
                break;
            }
            start = prev_start;
        }
        start..end
    }

    /// One box per OCR line touched by `range`. When a match covers only
    /// part of a word (e.g. the value in "password=x"), the box is estimated
    /// from the character position, widened by one character on each side
    /// to absorb uneven glyph widths.
    pub fn boxes_for(&self, range: &Range<usize>) -> Vec<PixelRect> {
        let mut out: Vec<(usize, PixelRect)> = Vec::new();
        for s in self.spans.iter().filter(|s| s.range.start < range.end && range.start < s.range.end) {
            let rect = if range.start <= s.range.start && s.range.end <= range.end {
                s.rect
            } else {
                let word = &self.text[s.range.clone()];
                let char_at =
                    |byte: usize| word[..byte.clamp(s.range.start, s.range.end) - s.range.start].chars().count();
                let a = char_at(range.start).saturating_sub(1);
                let b = (char_at(range.end) + 1).min(s.chars);
                let cw = s.rect.w / s.chars.max(1) as f32;
                PixelRect::new(s.rect.x + cw * a as f32, s.rect.y, cw * (b - a) as f32, s.rect.h)
            };
            match out.iter_mut().find(|(l, _)| *l == s.line) {
                Some((_, r)) => *r = r.union(&rect),
                None => out.push((s.line, rect)),
            }
        }
        out.into_iter().map(|(_, r)| r).collect()
    }
}

#[cfg(test)]
mod unskew_tests {
    use super::*;

    #[test]
    fn unskew_rotates_around_centre() {
        let r = PixelRect::new(90.0, 45.0, 20.0, 10.0); // centred in 200x100
        let u = unskew(r, 90.0, 200.0, 100.0);
        assert!((u.w - 10.0).abs() < 0.01 && (u.h - 20.0).abs() < 0.01, "{u:?}");
        // Text left of centre, rotated clockwise (y down): moves up.
        let left = unskew(PixelRect::new(0.0, 45.0, 10.0, 10.0), 2.0, 200.0, 100.0);
        assert!(left.y < 45.0 - 2.0, "{left:?}");
        assert_eq!(unskew(r, 0.0, 200.0, 100.0), r);
    }

    #[test]
    fn close_words_are_joined_without_space() {
        let w = |t: &str, x: f32, wd: f32| OcrWord {
            text: Zeroizing::new(t.into()),
            rect: PixelRect::new(x, 0.0, wd, 20.0),
        };
        // Gaps of 2 px (punctuation split) vs 10 px (a real space) at 20 px height.
        let line = vec![w("Sito:", 0.0, 50.0), w("https", 60.0, 50.0), w(":", 112.0, 4.0), w("//x.eu", 118.0, 60.0)];
        assert_eq!(&*OcrText::new(&[line]).text, "Sito: https://x.eu");
    }

    #[test]
    fn code_font_readings_are_mended() {
        let w = |t: &str, x: f32| OcrWord {
            text: Zeroizing::new(t.into()),
            rect: PixelRect::new(x, 0.0, 10.0 * t.chars().count() as f32, 20.0),
        };
        let words = |ts: &[&str]| {
            let mut x = 0.0;
            ts.iter()
                .map(|t| {
                    let r = w(t, x);
                    x += r.rect.w + 12.0;
                    r
                })
                .collect::<Vec<_>>()
        };
        let t = OcrText::new(&[words(&["Mail:", "mario.", "rossi.fake@example", ".", "com"])]);
        assert_eq!(&*t.text, "Mail: mario.rossi.fake@example.com");
        let t = OcrText::new(&[words(&["IBAN:", "IT6ø", "XØ54", "ØØØØ", "Øst", "fine.", "next"])]);
        assert_eq!(&*t.text, "IBAN: IT60 X054 0000 Øst fine. next");
        // Byte ranges follow the mended text.
        assert_eq!(t.boxes_for(&(6..10)), vec![PixelRect::new(62.0, 0.0, 40.0, 20.0)]);
    }

    #[test]
    fn table_borders_are_not_unread_text() {
        // White 300x100 image with a black frame and a divider line, no text.
        let (w, h) = (300u32, 100u32);
        let mut px = vec![255u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                if x == 10 || x == 290 || x == 150 || y == 10 || y == 90 || y == 50 {
                    let i = ((y * w + x) * 4) as usize;
                    px[i..i + 3].copy_from_slice(&[0, 0, 0]);
                }
            }
        }
        let img = Rgba { width: w, height: h, pixels: Zeroizing::new(px) };
        assert!(unread_regions(&img, &[]).is_empty());
    }

    #[test]
    fn dotted_lines_and_specks_are_not_unread_text() {
        let (w, h) = (300u32, 100u32);
        let mut px = vec![255u8; (w * h * 4) as usize];
        let mut dot = |x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            px[i..i + 3].copy_from_slice(&[0, 0, 0]);
        };
        // A 2 px thick dotted underline (2 on, 3 off) and a short dashed rule.
        for x in (20..280).filter(|x| x % 5 < 2) {
            dot(x, 60);
            dot(x, 61);
        }
        for x in (20..120).filter(|x| x % 8 < 5) {
            dot(x, 30);
        }
        // Scattered 1-2 px specks.
        for (x, y) in [(40, 80), (41, 80), (90, 85), (150, 78), (151, 79), (200, 88), (260, 82)] {
            dot(x, y);
        }
        let img = Rgba { width: w, height: h, pixels: Zeroizing::new(px) };
        assert!(unread_regions(&img, &[]).is_empty(), "{:?}", unread_regions(&img, &[]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(t: &str, x: f32, y: f32) -> OcrWord {
        OcrWord { text: Zeroizing::new(t.into()), rect: PixelRect::new(x, y, 10.0 * t.chars().count() as f32, 12.0) }
    }

    fn page() -> OcrPage {
        OcrPage {
            language: "en-US".into(),
            passes: Vec::new(),
            unread: Vec::new(),
            lines: vec![
                vec![word("IBAN", 0.0, 0.0), word("IT60", 50.0, 0.0), word("X054", 100.0, 0.0)],
                vec![word("password=hunter2", 0.0, 20.0)],
            ],
        }
    }

    /// Returns `words` (in original coordinates, scaled to the call) on
    /// calls whose index is in `answer_on`, and records each call's size.
    struct Fake {
        words: Vec<(&'static str, PixelRect)>,
        answer_on: Vec<usize>,
        calls: std::cell::RefCell<Vec<(u32, u32)>>,
        orig_w: u32,
    }

    impl Recognizer for Fake {
        fn language(&self) -> String {
            "xx".into()
        }
        fn max_dimension(&self) -> u32 {
            10_000
        }
        fn recognize(&self, img: &Rgba) -> Result<Vec<Vec<OcrWord>>, OcrError> {
            let n = self.calls.borrow().len();
            self.calls.borrow_mut().push((img.width, img.height));
            if !self.answer_on.contains(&n) {
                return Ok(Vec::new());
            }
            let s = img.width as f32 / self.orig_w as f32;
            let line = self
                .words
                .iter()
                .map(|(t, r)| OcrWord {
                    text: Zeroizing::new((*t).into()),
                    rect: PixelRect::new(r.x * s, r.y * s, r.w * s, r.h * s),
                })
                .collect();
            Ok(vec![line])
        }
    }

    fn blank(w: u32, h: u32) -> Rgba {
        Rgba { width: w, height: h, pixels: Zeroizing::new(vec![255; (w * h * 4) as usize]) }
    }

    /// Passes on several threads never hold more than the budget at once;
    /// a pass bigger than the budget still runs (alone).
    #[test]
    fn ocr_passes_share_a_memory_budget() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for _ in 0..5 {
                        let lease = MemoryLease::take(OCR_MEMORY_BUDGET / 3);
                        let n = now.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(n, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        now.fetch_sub(1, Ordering::SeqCst);
                        drop(lease);
                    }
                });
            }
        });
        assert!(most.load(Ordering::SeqCst) <= 3, "{} passes at once", most.load(Ordering::SeqCst));
        drop(MemoryLease::take(usize::MAX));
    }

    #[test]
    fn small_text_triggers_upscale_by_text_height_not_image_size() {
        // 2000 px wide (big enough to skip size-based upscaling) but 10 px text:
        // upscale 3.2x, then the preprocessed pass at 2x.
        let fake = Fake {
            words: vec![("hello", PixelRect::new(10.0, 10.0, 40.0, 10.0))],
            answer_on: vec![0],
            calls: Default::default(),
            orig_w: 2000,
        };
        recognize_robust(&fake, &blank(2000, 50)).unwrap();
        assert_eq!(*fake.calls.borrow(), [(2000, 50), (6400, 160), (4000, 100), (4000, 100)]);

        // Big text: no upscale pass, preprocessed pass at 2x.
        let fake = Fake {
            words: vec![("hello", PixelRect::new(10.0, 10.0, 80.0, 30.0))],
            answer_on: vec![0],
            calls: Default::default(),
            orig_w: 400,
        };
        recognize_robust(&fake, &blank(400, 200)).unwrap();
        assert_eq!(*fake.calls.borrow(), [(400, 200), (800, 400), (800, 400)]);
    }

    #[test]
    fn later_pass_fills_skipped_line_without_duplicates() {
        // Only the preprocessed pass (call 1) sees the words; boxes map back to original coords.
        let fake = Fake {
            words: vec![
                ("4111", PixelRect::new(10.0, 50.0, 40.0, 30.0)),
                ("1111", PixelRect::new(60.0, 50.0, 40.0, 30.0)),
            ],
            answer_on: vec![1],
            calls: Default::default(),
            orig_w: 400,
        };
        let page = recognize_robust(&fake, &blank(400, 200)).unwrap();
        assert_eq!(page.lines.len(), 1);
        assert_eq!(page.lines[0].len(), 2);
        assert!((page.lines[0][1].rect.x - 60.0).abs() < 0.01);
    }

    #[test]
    fn merge_dedupes_overlaps_and_joins_rows() {
        let w = |t: &str, x: f32, y: f32, width: f32| OcrWord {
            text: Zeroizing::new(t.into()),
            rect: PixelRect::new(x, y, width, 12.0),
        };
        let mut merged = vec![vec![w("Card:", 0.0, 0.0, 50.0)]];
        // Same word again (shifted 2 px) plus a new word on the same row and a new row.
        merge_lines(
            &mut merged,
            vec![vec![w("Card:", 2.0, 1.0, 50.0), w("4111", 60.0, 0.0, 40.0)], vec![w("next", 0.0, 40.0, 40.0)]],
        );
        let texts: Vec<Vec<&str>> = merged.iter().map(|l| l.iter().map(|w| w.text.as_str()).collect()).collect();
        assert_eq!(texts, [vec!["Card:", "4111"], vec!["next"]]);
    }

    #[test]
    fn joined_text() {
        assert_eq!(OcrText::new(&page().lines).text.as_str(), "IBAN IT60 X054\npassword=hunter2");
    }

    #[test]
    fn multi_word_match_is_one_box_per_line() {
        let t = OcrText::new(&page().lines);
        let start = t.text.find("IT60").unwrap();
        let boxes = t.boxes_for(&(start..start + 9));
        assert_eq!(boxes, [PixelRect::new(50.0, 0.0, 90.0, 12.0)]);
    }

    #[test]
    fn partial_word_box_covers_value_only() {
        let t = OcrText::new(&page().lines);
        let start = t.text.find("hunter2").unwrap();
        let b = t.boxes_for(&(start..start + 7));
        // Word is 16 chars wide (10 px each); value is chars 9..16, plus one char margin on the left.
        assert_eq!(b, [PixelRect::new(80.0, 20.0, 80.0, 12.0)]);
    }

    #[test]
    fn token_range_never_ends_mid_token() {
        let lines = vec![
            // pdf_014: OCR read "3342116195:AAnVE1" (the rest of a bot token
            // was unread); the phone rule matched only the digits.
            vec![word("key:", 0.0, 0.0), word("3342116195:AAnVE1", 50.0, 0.0)],
            vec![word("password=hunter2", 0.0, 20.0), word("next", 200.0, 20.0)],
            vec![word("ref", 0.0, 40.0), word("abc/3342116195.", 50.0, 40.0)],
            vec![word("Tel:+393331234567", 0.0, 60.0)],
            // OCR put spaces inside a URL and an address.
            vec![word("Sito:", 0.0, 80.0), word("http://www", 60.0, 80.0), word(".casalodi.com/", 170.0, 80.0)],
            vec![word("mail", 0.0, 100.0), word("mario.", 50.0, 100.0), word("rossi@example.com", 120.0, 100.0)],
            vec![word("end.", 0.0, 120.0), word("Next", 50.0, 120.0)],
        ];
        let t = OcrText::new(&lines);
        let at = |s: &str| {
            let i = t.text.find(s).unwrap();
            let r = t.token_range(&(i..i + s.len()));
            &t.text[r]
        };
        assert_eq!(at("3342116195"), "3342116195:AAnVE1");
        assert_eq!(at("AAnVE1"), "3342116195:AAnVE1", "a number before the ':' is part of the token");
        assert_eq!(at("hunter2"), "hunter2", "a joined label stays visible");
        assert_eq!(at("3342116195."), "abc/3342116195.");
        assert_eq!(at("+39333"), "+393331234567", "grows to the end, keeps the label");
        assert_eq!(at("next"), "next", "a whole word doesn't grow");
        assert_eq!(at("http://www"), "http://www .casalodi.com/", "a space after www isn't the end");
        assert_eq!(at("rossi@"), "mario.rossi@example.com", "a split address is read whole");
        assert_eq!(at("Next"), "Next", "a sentence end doesn't join");
        let first = t.text.find("3342116195").unwrap();
        let boxes = t.boxes_for(&t.token_range(&(first..first + 10)));
        assert_eq!(boxes, [PixelRect::new(50.0, 0.0, 170.0, 12.0)], "the whole word is boxed");
    }
}
