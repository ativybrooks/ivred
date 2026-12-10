//! "Hide length": widening redaction boxes so their width doesn't reveal how
//! long the hidden text was (see docs/pdf-export.md, "Box width reveals
//! length"). Off by default.
//!
//! A box is widened to the next multiple of [`STEP_HEIGHTS`] times its own
//! height (about four characters of text that size: images and scanned
//! pages have no font to measure, so the text height is the one measure
//! every source shares). When nothing else is written after it on its line,
//! it is extended to the right edge of the page's text instead, so a value
//! ending a line gives away nothing at all. A box never ends inside a word:
//! if the step lands in one, the box takes the rest of it. Boxes only grow,
//! and never past the page or image.

use crate::raster::PixelRect;

/// Width step, in box heights. Characters are about half as wide as they
/// are tall, so one step is about four characters.
pub const STEP_HEIGHTS: f32 = 2.0;

/// Pieces of text closer than this (in box heights) are one word: the
/// letters of a text layer touch, words are a space apart.
const SAME_WORD_GAP: f32 = 0.12;

/// `b` widened; `text` is every piece of text known on the page (OCR words,
/// text-layer letters and digits), used to find what else is on `b`'s line,
/// where its words end and where the text column ends; `page_width` is the
/// clip limit.
pub fn widen(b: PixelRect, text: &[PixelRect], page_width: f32) -> PixelRect {
    if b.w <= 0.0 || b.h <= 0.0 {
        return b;
    }
    let step = STEP_HEIGHTS * b.h;
    let mut right = b.x + (b.w / step).ceil() * step;

    // Text outside the box (the box's own characters are inside it).
    let outside = || text.iter().filter(|t| !b.contains(t.x + t.w / 2.0, t.y + t.h / 2.0));
    let same_line = |t: &&PixelRect| {
        let overlap = t.bottom().min(b.bottom()) - t.y.max(b.y);
        overlap > 0.5 * t.h.min(b.h)
    };
    let ends_line = !outside().filter(same_line).any(|t| t.x + t.w / 2.0 > b.right());
    if ends_line {
        let column = outside().chain(std::iter::once(&b)).map(PixelRect::right).fold(0.0, f32::max);
        right = right.max(column);
    } else {
        // Never stop inside a word: take in a piece the edge falls in, then
        // every piece touching it, until a space.
        let mut grew = true;
        while grew {
            grew = false;
            for t in outside().filter(same_line) {
                if t.x < right + SAME_WORD_GAP * b.h && t.right() > right && t.x > b.x {
                    right = t.right();
                    grew = true;
                }
            }
        }
    }
    let right = right.min(page_width).max(b.right());
    PixelRect::new(b.x, b.y, right - b.x, b.h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> PixelRect {
        PixelRect::new(x, y, w, h)
    }

    #[test]
    fn widths_round_up_to_whole_steps() {
        // A value followed by more text on its line: step multiples only.
        let after = r(500.0, 100.0, 40.0, 20.0);
        for w in [1.0, 39.0, 40.0, 41.0, 80.0, 123.0, 399.0] {
            let b = r(50.0, 100.0, w, 20.0);
            let out = widen(b, &[after], 2000.0);
            let steps = out.w / 40.0;
            assert!((steps - steps.round()).abs() < 1e-3 && out.w >= w, "{w} -> {}", out.w);
            assert_eq!((out.x, out.y, out.h), (b.x, b.y, b.h), "only the right edge moves");
        }
        // Values of different lengths in the same step look identical.
        let a = widen(r(50.0, 100.0, 45.0, 20.0), &[after], 2000.0);
        let b = widen(r(50.0, 100.0, 78.0, 20.0), &[after], 2000.0);
        assert_eq!(a, b);
    }

    #[test]
    fn a_box_never_ends_inside_a_word() {
        // "Giulia Ferraresi abita" as letters of a text layer: 10 px each,
        // touching within a word, a 6 px space between words.
        let mut letters = Vec::new();
        let mut x = 0.0;
        for word in ["Giulia", "Ferraresi", "abita"] {
            for _ in word.chars() {
                letters.push(r(x, 100.0, 10.0, 20.0));
                x += 10.0;
            }
            x += 6.0;
        }
        // "Giulia" is 60 px: the 40 px step makes it 80, inside "Ferraresi".
        let out = widen(r(0.0, 100.0, 60.0, 20.0), &letters, 2000.0);
        assert_eq!(out.right(), 156.0, "takes the whole of \"Ferraresi\", not \"Fe\"");
    }

    #[test]
    fn values_ending_a_line_reach_the_text_column_edge() {
        let lines = [
            r(50.0, 10.0, 700.0, 20.0), // the widest line sets the column edge (750)
            r(50.0, 100.0, 60.0, 20.0), // "Tel:" before the value
            r(50.0, 200.0, 300.0, 20.0),
        ];
        let b = r(120.0, 100.0, 90.0, 20.0);
        let out = widen(b, &lines, 2000.0);
        assert_eq!(out.right(), 750.0);

        // A word after the value on the same line: no extension.
        let mut with_next = lines.to_vec();
        with_next.push(r(260.0, 102.0, 50.0, 18.0));
        assert_eq!(widen(b, &with_next, 2000.0).w, 120.0);
    }

    #[test]
    fn the_boxs_own_characters_and_other_lines_dont_count() {
        let b = r(100.0, 100.0, 50.0, 20.0);
        // Characters of the value itself, a word on the next line, and one
        // on the line above that is further right.
        let text = [r(100.0, 100.0, 10.0, 20.0), r(140.0, 100.0, 10.0, 20.0), r(300.0, 125.0, 40.0, 20.0)];
        assert_eq!(widen(b, &text, 2000.0).right(), 340.0, "ends its line: reaches the column edge");
    }

    #[test]
    fn boxes_never_shrink_or_leave_the_page() {
        let b = r(950.0, 0.0, 45.0, 20.0);
        let out = widen(b, &[], 1000.0);
        assert_eq!(out.right(), 1000.0);
        // Already wider than the page: unchanged, not shrunk.
        let wide = r(0.0, 0.0, 1200.0, 20.0);
        assert_eq!(widen(wide, &[], 1000.0), wide);
        // Degenerate boxes pass through.
        assert_eq!(widen(r(5.0, 5.0, 0.0, 10.0), &[], 100.0).w, 0.0);
    }
}
