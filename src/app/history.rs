//! Undo and redo of what the user changes by hand: ticking and unticking
//! marks, and drawing or removing boxes.
//!
//! The document's [`Edits`] are compared once per frame, after every
//! change of the frame was made: a difference is one step. A scan (a page
//! arriving, a rule switched on or off, My info saved or unlocked)
//! replaces the detections, so it starts a new history.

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
        if self.last.as_ref().is_some_and(|last| !last.same_detections(&now)) {
            // A page or an OCR result arrived: new detections.
            self.clear();
        }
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
        if !doc.restore(&to) {
            // From other detections: nothing to go back to.
            self.clear();
            return false;
        }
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

    #[test]
    fn arriving_detections_are_not_a_step() {
        let img = ivred::raster::Rgba { width: 20, height: 20, pixels: zeroize::Zeroizing::new(vec![255; 1600]) };
        let mut d = Document::from_image("a.png".into(), img, Vec::new());
        let mut h = History::default();
        h.observe(Some(&d));
        // OCR found something: the document gained a mark.
        let text = doc();
        d.items.push(text.items.into_iter().next().unwrap());
        h.observe(Some(&d));
        assert!(!h.can_undo());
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
        // Steps from other detections are dropped, not applied.
        let mut other = Document::from_text(
            "b.txt".into(),
            zeroize::Zeroizing::new("nothing".into()),
            &Registry::with_default_rules(),
            |_| true,
        );
        h.observe(Some(&d));
        d.items[0].checked = true;
        h.observe(Some(&d));
        assert!(!h.undo(&mut other));
        assert!(!h.can_undo());
    }
}
