//! Undo and redo of what the user changes by hand: ticking and unticking
//! marks, and drawing or removing boxes.
//!
//! The document's [`Edits`] are compared once per frame, after every
//! change of the frame was made: a difference is one step. Pages and OCR
//! results arriving only add marks, so the steps stay (see
//! [`History::arrived`]). A new scan of the whole document (a rule switched
//! on or off, My info saved or unlocked) replaces the marks and starts a
//! new history.

use ivred::document::{Document, Edits};

/// Steps kept; the oldest go first.
const LIMIT: usize = 100;

#[derive(Default)]
pub struct History {
    undo: Vec<Edits>,
    redo: Vec<Edits>,
    /// The edits as of the end of the last frame.
    last: Option<Edits>,
}

impl History {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Records the frame's changes, if any, as one step.
    pub fn observe(&mut self, doc: Option<&Document>) {
        let Some(doc) = doc else {
            self.clear();
            return;
        };
        let now = doc.edits();
        if let Some(last) = self.last.take()
            && last != now
        {
            self.undo.push(last);
            if self.undo.len() > LIMIT {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        self.last = Some(now);
    }

    /// A page or an OCR result arrived and added marks: not a step of the
    /// user's, and the steps before it still apply.
    pub fn arrived(&mut self, doc: Option<&Document>) {
        self.last = doc.map(Document::edits);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Goes back one step. False when there is none.
    pub fn undo(&mut self, doc: &mut Document) -> bool {
        let Some(to) = self.undo.pop() else { return false };
        self.step(doc, to, false)
    }

    /// Goes forward one step again. False when there is none.
    pub fn redo(&mut self, doc: &mut Document) -> bool {
        let Some(to) = self.redo.pop() else { return false };
        self.step(doc, to, true)
    }

    fn step(&mut self, doc: &mut Document, to: Edits, forward: bool) -> bool {
        let now = doc.edits();
        doc.restore(&to);
        if forward {
            self.undo.push(now);
        } else {
            self.redo.push(now);
        }
        self.last = Some(doc.edits());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ivred::detect::Registry;
    use ivred::raster::PixelRect;

    fn doc() -> Document {
        let text = "Mail mario.rossi@example.com or call +39 347 555 0192.\n";
        Document::from_text(
            "a.txt".into(),
            zeroize::Zeroizing::new(text.into()),
            &Registry::with_default_rules(),
            |_| true,
        )
    }

    fn ticks(d: &Document) -> Vec<bool> {
        d.items.iter().map(|i| i.checked).collect()
    }

    #[test]
    fn each_frame_of_changes_is_one_step() {
        let mut d = doc();
        let mut h = History::default();
        h.observe(Some(&d));
        assert!(!h.can_undo());
        let start = ticks(&d);
        // Two marks unticked in one frame (a category): one step.
        d.items.iter_mut().for_each(|i| i.checked = false);
        h.observe(Some(&d));
        h.observe(Some(&d)); // nothing changed: no step
        assert!(h.can_undo() && !h.can_redo());
        assert!(h.undo(&mut d));
        assert_eq!(ticks(&d), start);
        assert!(!h.can_undo() && h.can_redo());
        assert!(h.redo(&mut d));
        assert!(ticks(&d).iter().all(|t| !t));
        // A new change drops what could be redone.
        assert!(h.undo(&mut d));
        d.items[0].checked = false;
        h.observe(Some(&d));
        assert!(!h.can_redo());
    }

    #[test]
    fn drawn_boxes_are_undone() {
        let img = ivred::raster::Rgba { width: 20, height: 20, pixels: zeroize::Zeroizing::new(vec![255; 1600]) };
        let mut d = Document::from_image("a.png".into(), img, Vec::new());
        let mut h = History::default();
        h.observe(Some(&d));
        d.manual_mut().unwrap().push(PixelRect::new(1.0, 1.0, 5.0, 5.0));
        h.observe(Some(&d));
        d.manual_mut().unwrap().clear();
        h.observe(Some(&d));
        assert!(h.undo(&mut d));
        assert_eq!(d.manual(), [PixelRect::new(1.0, 1.0, 5.0, 5.0)]);
        assert!(h.undo(&mut d));
        assert!(d.manual().is_empty());
    }

    /// A PDF page: its text, one character box per byte.
    fn page(text: &str) -> ivred::pdf::PageScan {
        let chars = text.char_indices().map(|(o, _)| (o, PixelRect::new(o as f32 * 10.0, 0.0, 10.0, 12.0))).collect();
        let image =
            ivred::raster::Rgba { width: 600, height: 40, pixels: zeroize::Zeroizing::new(vec![255; 600 * 40 * 4]) };
        ivred::pdf::PageScan {
            image,
            text: zeroize::Zeroizing::new(text.into()),
            chars,
            unmapped: 0,
            images: 0,
            crops: Vec::new(),
        }
    }

    fn no_ocr() -> Result<ivred::ocr::OcrPage, ivred::ocr::OcrError> {
        Ok(ivred::ocr::OcrPage { language: "en-US".into(), lines: Vec::new(), passes: Vec::new(), unread: Vec::new() })
    }

    /// Tick a mark on page 1, page 2 finishes reading, Ctrl+Z still unticks it.
    #[test]
    fn undo_survives_pages_arriving() {
        let registry = Registry::with_default_rules();
        let mut d = Document::from_pdf("a.pdf".into(), zeroize::Zeroizing::new(Vec::new()), 2);
        // A random-looking string: low confidence, so it starts unticked.
        d.set_page_scan(0, Ok((page("ref Xq7vL2pT9mRk4sWzA1bN8cYd for the build"), no_ocr())), &registry, |_| true);
        let mut h = History::default();
        h.arrived(Some(&d));
        let find = |d: &Document, page: usize, rule: &str| {
            d.items.iter().position(|i| i.page == page && i.m.rule_id == rule).unwrap()
        };
        let token = find(&d, 0, "entropy");
        assert!(!d.items[token].checked);
        d.items[token].checked = true; // ticked by the user
        h.observe(Some(&d));

        // Page 2 is read: a new mark, and the tick on page 1 stays.
        d.set_page_scan(1, Ok((page("Write to anna.verdi@example.org"), no_ocr())), &registry, |_| true);
        h.arrived(Some(&d));
        h.observe(Some(&d));
        let token = find(&d, 0, "entropy");
        let mail = find(&d, 1, "email");
        assert!(d.items[token].checked, "page 1's tick was kept");
        assert!(d.items[mail].checked);

        // Ctrl+Z
        assert!(h.undo(&mut d));
        assert!(!d.items[find(&d, 0, "entropy")].checked, "the tick is undone");
        assert!(d.items[find(&d, 1, "email")].checked, "page 2's mark is left alone");
        assert!(!h.can_undo());
        assert!(h.redo(&mut d));
        assert!(d.items[find(&d, 0, "entropy")].checked);
    }

    #[test]
    fn a_scan_starts_a_new_history() {
        let mut d = doc();
        let mut h = History::default();
        h.observe(Some(&d));
        d.items[0].checked = false;
        h.observe(Some(&d));
        h.clear(); // what the app does before a scan
        h.observe(Some(&d));
        assert!(!h.can_undo());
    }
}
