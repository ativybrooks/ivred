//! An open document (text or image) and the redaction state the user is editing.

use crate::detect::{Confidence, Match, Registry, Source};
use crate::ocr::{OcrError, OcrPage, OcrText, covers, same_spot};
use crate::raster::{PixelRect, Rgba};
use crate::redact::redact_text;
use zeroize::Zeroizing;

/// Pseudo rule id for areas that look like text but OCR could not read.
pub const UNREAD_RULE: &str = "unread";

pub struct Item {
    pub m: Match,
    pub checked: bool,
    /// Where the match is on the image (empty for text documents).
    pub boxes: Vec<PixelRect>,
    /// Which OCR reading `m.range` refers to (index into `OcrState::Done::texts`).
    pub text_idx: usize,
}

pub enum OcrState {
    Running,
    Done {
        language: String,
        /// Merged reading first, then each pass's own reading.
        texts: Vec<OcrText>,
        /// Text-like areas no pass could read.
        unread: Vec<PixelRect>,
    },
    Failed(OcrError),
}

pub struct ImageBody {
    pub image: Rgba,
    /// Kinds of metadata found in the file; all of it is stripped on export.
    pub metadata: Vec<String>,
    pub ocr: OcrState,
    /// Boxes drawn by hand.
    pub manual: Vec<PixelRect>,
}

pub enum Body {
    Text(Zeroizing<String>),
    Image(ImageBody),
}

pub struct Document {
    /// File name shown in the UI and used for the suggested export name.
    pub name: String,
    pub body: Body,
    pub items: Vec<Item>,
}

impl Document {
    pub fn from_text(
        name: String,
        text: Zeroizing<String>,
        registry: &Registry,
        enabled: impl Fn(&str) -> bool,
    ) -> Self {
        let mut doc = Self { name, body: Body::Text(text), items: Vec::new() };
        doc.rescan(registry, enabled);
        doc
    }

    /// An image waiting for OCR; call [`Self::set_ocr_result`] when it finishes.
    pub fn from_image(name: String, image: Rgba, metadata: Vec<String>) -> Self {
        let body = ImageBody { image, metadata, ocr: OcrState::Running, manual: Vec::new() };
        Self { name, body: Body::Image(body), items: Vec::new() }
    }

    pub fn text(&self) -> Option<&str> {
        match &self.body {
            Body::Text(t) => Some(t),
            Body::Image(_) => None,
        }
    }

    pub fn image(&self) -> Option<&ImageBody> {
        match &self.body {
            Body::Image(b) => Some(b),
            Body::Text(_) => None,
        }
    }

    pub fn image_mut(&mut self) -> Option<&mut ImageBody> {
        match &mut self.body {
            Body::Image(b) => Some(b),
            Body::Text(_) => None,
        }
    }

    pub fn set_ocr_result(
        &mut self,
        result: Result<OcrPage, OcrError>,
        registry: &Registry,
        enabled: impl Fn(&str) -> bool,
    ) {
        if let Some(body) = self.image_mut() {
            body.ocr = match result {
                Ok(page) => {
                    let mut texts = vec![OcrText::new(&page.lines)];
                    texts.extend(page.passes.iter().map(|p| OcrText::new(p)));
                    OcrState::Done { texts, unread: page.unread, language: page.language }
                }
                Err(e) => OcrState::Failed(e),
            };
        }
        self.rescan(registry, enabled);
    }

    /// Re-runs detection. Low-confidence matches start unchecked. Manual
    /// boxes are kept.
    pub fn rescan(&mut self, registry: &Registry, enabled: impl Fn(&str) -> bool) {
        let item = |m: Match, boxes, text_idx| Item { checked: m.confidence == Confidence::High, m, boxes, text_idx };
        self.items = match &self.body {
            Body::Text(t) => {
                registry.scan(t, Source::Text, enabled).into_iter().map(|m| item(m, Vec::new(), 0)).collect()
            }
            Body::Image(ImageBody { ocr: OcrState::Done { texts, unread, .. }, .. }) => {
                // Detection runs on every reading; the same value found by
                // several passes is kept once (the best confidence wins).
                let mut items: Vec<Item> = Vec::new();
                for (ti, t) in texts.iter().enumerate() {
                    for m in registry.scan(&t.text, Source::Ocr, &enabled) {
                        let boxes = t.boxes_for(&m.range);
                        if boxes.is_empty() {
                            continue;
                        }
                        let new = item(m, boxes, ti);
                        let overlaps = |old: &Item| {
                            old.boxes.iter().any(|a| new.boxes.iter().any(|b| same_spot(a, b) || same_spot(b, a)))
                        };
                        let same_rule = items.iter().position(|o| o.m.rule_id == new.m.rule_id && overlaps(o));
                        match same_rule {
                            Some(i) if items[i].m.confidence < new.m.confidence => items[i] = new,
                            Some(_) => {}
                            // A low-confidence reading mostly covered by a confident
                            // match of another rule is noise from a misread pass. (A
                            // confident phone number inside a partial IBAN does not
                            // hide the IBAN.)
                            None if new.m.confidence == Confidence::Low
                                && items.iter().any(|o| {
                                    o.m.confidence == Confidence::High
                                        && new.boxes.iter().all(|b| o.boxes.iter().any(|a| covers(a, b)))
                                }) => {}
                            None => items.push(new),
                        }
                    }
                }
                // Unread text is shown unchecked, with a warning: it may be
                // an icon or a line, so the user decides.
                for (i, r) in unread.iter().enumerate() {
                    items.push(Item {
                        m: Match {
                            rule_id: UNREAD_RULE,
                            kind: "Text-like area OCR could not read",
                            range: 0..0,
                            confidence: Confidence::Low,
                            masked: format!("Area {} · {:.0}×{:.0} px at ({:.0}, {:.0})", i + 1, r.w, r.h, r.x, r.y),
                        },
                        checked: false,
                        boxes: vec![*r],
                        text_idx: 0,
                    });
                }
                items
            }
            Body::Image(_) => Vec::new(),
        };
    }

    /// Matched text of an item: from the file for text documents, from the
    /// OCR output for images.
    pub fn matched_str(&self, item: &Item) -> &str {
        match &self.body {
            Body::Text(t) => &t[item.m.range.clone()],
            Body::Image(ImageBody { ocr: OcrState::Done { texts, .. }, .. }) => {
                texts.get(item.text_idx).map_or("", |t| &t.text[item.m.range.clone()])
            }
            Body::Image(_) => "",
        }
    }

    /// Redacted text, for text documents.
    pub fn redacted_text(&self) -> Option<Zeroizing<String>> {
        let ranges: Vec<_> = self.items.iter().filter(|i| i.checked).map(|i| i.m.range.clone()).collect();
        // (Text documents never have OCR or unread items.)
        self.text().map(|t| redact_text(t, &ranges))
    }

    /// Every box that will be burned in: checked detections plus manual boxes.
    pub fn redaction_boxes(&self) -> Vec<PixelRect> {
        let mut boxes: Vec<PixelRect> =
            self.items.iter().filter(|i| i.checked).flat_map(|i| i.boxes.iter().copied()).collect();
        if let Some(body) = self.image() {
            boxes.extend(body.manual.iter().copied());
        }
        boxes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::OcrWord;

    fn word(t: &str, x: f32) -> OcrWord {
        OcrWord { text: Zeroizing::new(t.into()), rect: PixelRect::new(x, 0.0, 8.0 * t.len() as f32, 10.0) }
    }

    #[test]
    fn ocr_matches_get_boxes_and_low_confidence_starts_unchecked() {
        let img = Rgba { width: 400, height: 20, pixels: Zeroizing::new(vec![0; 400 * 20 * 4]) };
        let mut doc = Document::from_image("x.png".into(), img, Vec::new());
        let page = OcrPage {
            language: "en-US".into(),
            passes: Vec::new(),
            unread: vec![PixelRect::new(0.0, 50.0, 100.0, 12.0)],
            lines: vec![vec![
                word("mail", 0.0),
                word("ma@example.com", 40.0),
                word("card", 200.0),
                word("4111111111111112", 240.0),
            ]],
        };
        let registry = Registry::with_default_rules();
        doc.set_ocr_result(Ok(page), &registry, |_| true);

        let email = doc.items.iter().find(|i| i.m.rule_id == "email").unwrap();
        assert!(email.checked);
        assert_eq!(email.boxes, [PixelRect::new(40.0, 0.0, 112.0, 10.0)]);
        let card = doc.items.iter().find(|i| i.m.rule_id == "card").unwrap();
        assert_eq!(card.m.confidence, Confidence::Low);
        assert!(!card.checked);
        assert_eq!(doc.redaction_boxes().len(), 1);
        let unread = doc.items.iter().find(|i| i.m.rule_id == UNREAD_RULE).unwrap();
        assert!(!unread.checked, "unread areas start unchecked");

        doc.image_mut().unwrap().manual.push(PixelRect::new(1.0, 1.0, 5.0, 5.0));
        assert_eq!(doc.redaction_boxes().len(), 2);
    }
}
