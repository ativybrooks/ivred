//! An open document (text, image or PDF) and the redaction state the user is editing.

use crate::detect::{Confidence, Match, Registry, Rule, Source};
use crate::myinfo::MyInfo;
use crate::ocr::{OcrError, OcrPage, OcrText, Passes, covers, same_spot};
use crate::pdf::PageScan;
use crate::raster::{PixelRect, Rgba};
use crate::redact::redact_text;
use std::ops::Range;
use zeroize::Zeroizing;

/// Pseudo rule id for areas that look like text but OCR could not read.
pub const UNREAD_RULE: &str = "unread";

/// What export does with a mark, and whether it needs a look first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkState {
    /// Ticked: blacked out on export.
    Redacted,
    /// Unticked: stays readable.
    Visible,
    /// Unticked and low confidence: check it.
    Check,
    /// Looks like text no OCR pass could read: check it.
    Unread,
}

/// How many marks are in each [`MarkState`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub redacted: usize,
    pub visible: usize,
    pub check: usize,
    pub unread: usize,
}

impl Counts {
    /// Marks that need a look before export.
    pub fn needing_a_look(&self) -> usize {
        self.check + self.unread
    }
}

pub struct Item {
    pub m: Match,
    pub checked: bool,
    /// Where the match is on the image or page (empty for text documents).
    pub boxes: Vec<PixelRect>,
    /// Which reading `m.range` refers to. Images: index into
    /// `OcrState::Done::texts`. PDFs: 0 is the page's text layer, `i + 1` is
    /// OCR reading `i`.
    pub text_idx: usize,
    /// PDF page (0 for text and images).
    pub page: usize,
    /// Another copy of the value of `items[i]`, a ticked detection, found
    /// elsewhere in the document (see [`Document::refresh_copies`]).
    pub copy_of: Option<usize>,
}

/// Which mark a tick belongs to, by where it is, so it is found again
/// after the marks are rebuilt (a page or an OCR result arriving).
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    copy: bool,
    rule_id: &'static str,
    page: usize,
    text_idx: usize,
    range: Range<usize>,
    /// Unread areas have no text: their box tells them apart.
    first_box: Option<PixelRect>,
}

impl Spot {
    fn of(item: &Item) -> Self {
        Spot {
            copy: item.copy_of.is_some(),
            rule_id: item.m.rule_id,
            page: item.page,
            text_idx: item.text_idx,
            range: item.m.range.clone(),
            first_box: item.boxes.first().copied(),
        }
    }
}

/// What the user changes by hand, for undo: the ticks and the boxes they
/// drew. Marks are found by where they are, so these still apply after
/// more pages or OCR results added marks.
#[derive(Clone, Debug, PartialEq)]
pub struct Edits {
    ticks: Vec<(Spot, bool)>,
    /// Drawn boxes, per page (one list for an image).
    manual: Vec<Vec<PixelRect>>,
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

/// A PDF page's text layer, positioned in the page image's pixels.
pub struct TextLayer {
    pub text: Zeroizing<String>,
    pub chars: Vec<(usize, PixelRect)>,
    /// Glyphs without a Unicode mapping (only OCR can read them).
    pub unmapped: usize,
    /// The text layer accounts for everything drawn on the page (no images,
    /// no unmapped glyphs, no other text-like ink), so it wasn't OCR'd.
    pub complete: bool,
}

pub enum PageState {
    /// Not analysed yet.
    Pending,
    Done {
        layer: TextLayer,
        ocr: OcrState,
    },
    /// The page could not be read. It is reported, never treated as clean.
    Failed(String),
}

pub struct PdfPage {
    /// Size of the page image in pixels (at the analysis resolution), known
    /// once the page has been rendered.
    pub size: Option<(u32, u32)>,
    pub state: PageState,
    /// Boxes drawn by hand on this page.
    pub manual: Vec<PixelRect>,
}

pub struct PdfBody {
    pub bytes: Zeroizing<Vec<u8>>,
    pub pages: Vec<PdfPage>,
    /// Page shown in the preview.
    pub current: usize,
}

pub enum Body {
    Text(Zeroizing<String>),
    Image(ImageBody),
    Pdf(PdfBody),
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

    /// A PDF with `pages` pages waiting for analysis; feed each page to
    /// [`Self::set_page_scan`].
    pub fn from_pdf(name: String, bytes: Zeroizing<Vec<u8>>, pages: usize) -> Self {
        let pages = (0..pages).map(|_| PdfPage { size: None, state: PageState::Pending, manual: Vec::new() }).collect();
        Self { name, body: Body::Pdf(PdfBody { bytes, pages, current: 0 }), items: Vec::new() }
    }

    pub fn text(&self) -> Option<&str> {
        match &self.body {
            Body::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn image(&self) -> Option<&ImageBody> {
        match &self.body {
            Body::Image(b) => Some(b),
            _ => None,
        }
    }

    pub fn image_mut(&mut self) -> Option<&mut ImageBody> {
        match &mut self.body {
            Body::Image(b) => Some(b),
            _ => None,
        }
    }

    pub fn pdf(&self) -> Option<&PdfBody> {
        match &self.body {
            Body::Pdf(b) => Some(b),
            _ => None,
        }
    }

    pub fn pdf_mut(&mut self) -> Option<&mut PdfBody> {
        match &mut self.body {
            Body::Pdf(b) => Some(b),
            _ => None,
        }
    }

    /// Page shown in the preview (0 unless a PDF).
    pub fn current_page(&self) -> usize {
        self.pdf().map_or(0, |b| b.current)
    }

    /// Pixel size of what the preview shows: the image, or the current PDF
    /// page once rendered.
    pub fn canvas_size(&self) -> Option<(u32, u32)> {
        match &self.body {
            Body::Image(b) => Some((b.image.width, b.image.height)),
            Body::Pdf(b) => b.pages.get(b.current).and_then(|p| p.size),
            Body::Text(_) => None,
        }
    }

    /// Hand-drawn boxes on the image or on the current PDF page.
    pub fn manual(&self) -> &[PixelRect] {
        match &self.body {
            Body::Image(b) => &b.manual,
            Body::Pdf(b) => b.pages.get(b.current).map_or(&[], |p| &p.manual),
            Body::Text(_) => &[],
        }
    }

    pub fn manual_mut(&mut self) -> Option<&mut Vec<PixelRect>> {
        match &mut self.body {
            Body::Image(b) => Some(&mut b.manual),
            Body::Pdf(b) => b.pages.get_mut(b.current).map(|p| &mut p.manual),
            Body::Text(_) => None,
        }
    }

    /// The ticks and drawn boxes, to put back with [`Document::restore`].
    pub fn edits(&self) -> Edits {
        let ticks = self.items.iter().map(|i| (Spot::of(i), i.checked)).collect();
        let manual = match &self.body {
            Body::Image(b) => vec![b.manual.clone()],
            Body::Pdf(b) => b.pages.iter().map(|p| p.manual.clone()).collect(),
            Body::Text(_) => Vec::new(),
        };
        Edits { ticks, manual }
    }

    /// Puts back ticks and drawn boxes taken with [`Document::edits`]. Marks
    /// found since (on a page read later) keep their own tick. Copies of
    /// ticked values are found again, then get their own ticks back.
    pub fn restore(&mut self, edits: &Edits) {
        let tick = |items: &mut [Item], copies: bool| {
            for item in items.iter_mut().filter(|i| i.copy_of.is_some() == copies) {
                let spot = Spot::of(item);
                if let Some((_, checked)) = edits.ticks.iter().find(|(s, _)| *s == spot) {
                    item.checked = *checked;
                }
            }
        };
        tick(&mut self.items, false);
        self.refresh_copies();
        tick(&mut self.items, true);
        match &mut self.body {
            Body::Image(b) if edits.manual.len() == 1 => b.manual.clone_from(&edits.manual[0]),
            Body::Pdf(b) if b.pages.len() == edits.manual.len() => {
                b.pages.iter_mut().zip(&edits.manual).for_each(|(p, m)| p.manual.clone_from(m));
            }
            _ => {}
        }
    }

    /// Text recognition or page analysis is still running: nothing may be
    /// exported until it finishes.
    pub fn analysing(&self) -> bool {
        match &self.body {
            Body::Image(b) => matches!(b.ocr, OcrState::Running),
            Body::Pdf(b) => b.pages.iter().any(|p| matches!(p.state, PageState::Pending)),
            Body::Text(_) => false,
        }
    }

    /// The state an item is shown in: what export will do with it, and
    /// whether it needs a look first.
    pub fn mark_state(item: &Item) -> MarkState {
        if item.checked {
            MarkState::Redacted
        } else if item.m.rule_id == UNREAD_RULE {
            MarkState::Unread
        } else if item.m.confidence == Confidence::Low {
            MarkState::Check
        } else {
            MarkState::Visible
        }
    }

    /// How many marks are in each state (hand-drawn boxes, on every page,
    /// count as blacked out). A value listed under two rules (an email
    /// address also in My info) is one box on the page, so it counts once.
    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        let mut seen: Vec<(usize, usize, Range<usize>)> = Vec::new();
        for item in &self.items {
            let mut state = Self::mark_state(item);
            if item.copy_of.is_none() && item.m.rule_id != UNREAD_RULE {
                let spot = (item.page, item.text_idx, item.m.range.clone());
                if seen.contains(&spot) {
                    continue;
                }
                // Blacked out if either of the two is ticked.
                if self
                    .items
                    .iter()
                    .any(|o| o.copy_of.is_none() && o.checked && (o.page, o.text_idx, o.m.range.clone()) == spot)
                {
                    state = MarkState::Redacted;
                }
                seen.push(spot);
            }
            match state {
                MarkState::Redacted => c.redacted += 1,
                MarkState::Visible => c.visible += 1,
                MarkState::Check => c.check += 1,
                MarkState::Unread => c.unread += 1,
            }
        }
        c.redacted += match &self.body {
            Body::Image(b) => b.manual.len(),
            Body::Pdf(b) => b.pages.iter().map(|p| p.manual.len()).sum(),
            Body::Text(_) => 0,
        };
        c
    }

    /// The items that need a look before export ("to check" and "not
    /// read" ones left unticked), in document order.
    pub fn needing_a_look(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.items.len())
            .filter(|&i| matches!(Self::mark_state(&self.items[i]), MarkState::Check | MarkState::Unread))
            .collect();
        v.sort_by_key(|&i| (self.items[i].page, Self::mark_state(&self.items[i]) == MarkState::Unread));
        v
    }

    /// Ticks or unticks marks, and with each one the marks of other rules
    /// on exactly the same text (an email address that is also in My info
    /// is listed twice): one box, one choice.
    pub fn set_checked(&mut self, items: &[usize], checked: bool) {
        let spots: Vec<(usize, usize, Range<usize>)> = items
            .iter()
            .filter_map(|&i| self.items.get(i))
            .filter(|it| it.copy_of.is_none())
            .map(|it| (it.page, it.text_idx, it.m.range.clone()))
            .collect();
        for (i, it) in self.items.iter_mut().enumerate() {
            let twin = it.copy_of.is_none() && spots.contains(&(it.page, it.text_idx, it.m.range.clone()));
            if twin || items.contains(&i) {
                it.checked = checked;
            }
        }
    }

    /// Ticks every mark that needs a look, so all of them are blacked out
    /// (the confirm step's "Black out these"). Returns how many.
    pub fn tick_needing_a_look(&mut self) -> usize {
        let look = self.needing_a_look();
        for &i in &look {
            self.items[i].checked = true;
        }
        self.refresh_copies();
        look.len()
    }

    pub fn set_ocr_result(
        &mut self,
        result: Result<OcrPage, OcrError>,
        registry: &Registry,
        enabled: impl Fn(&str) -> bool,
    ) {
        if let Some(body) = self.image_mut() {
            body.ocr = ocr_state(result);
        }
        // New results only add marks: the ticks already made stay.
        let kept = self.edits();
        self.rescan(registry, enabled);
        self.restore(&kept);
    }

    /// Stores one analysed PDF page (its scan and the OCR of its image) and
    /// re-runs detection. The page image itself is not kept.
    pub fn set_page_scan(
        &mut self,
        page: usize,
        result: Result<(PageScan, Result<OcrPage, OcrError>), String>,
        registry: &Registry,
        enabled: impl Fn(&str) -> bool,
    ) {
        let Some(p) = self.pdf_mut().and_then(|b| b.pages.get_mut(page)) else { return };
        p.state = match result {
            Ok((scan, ocr)) => {
                p.size = Some((scan.image.width, scan.image.height));
                let complete = matches!(&ocr, Ok(p) if crate::analyse::ocr_was_not_needed(p));
                let layer = TextLayer { text: scan.text, chars: scan.chars, unmapped: scan.unmapped, complete };
                PageState::Done { layer, ocr: ocr_state(ocr) }
            }
            Err(e) => PageState::Failed(e),
        };
        // New results only add marks: the ticks already made stay.
        let kept = self.edits();
        self.rescan(registry, enabled);
        self.restore(&kept);
    }

    /// How each page of this PDF's export is OCR'd by the verification
    /// re-scan: once for pages drawn entirely from their text layer (the
    /// export renders clean vector text), every pass for scans, images and
    /// anything the text layer doesn't explain.
    pub fn check_passes(&self) -> Vec<Passes> {
        let Some(body) = self.pdf() else { return Vec::new() };
        body.pages
            .iter()
            .map(|p| match &p.state {
                PageState::Done { layer, .. } if layer.complete => Passes::One,
                _ => Passes::Full,
            })
            .collect()
    }

    /// Re-runs detection. Low-confidence matches start unchecked. Manual
    /// boxes are kept.
    pub fn rescan(&mut self, registry: &Registry, enabled: impl Fn(&str) -> bool) {
        self.items = match &self.body {
            Body::Text(t) => {
                registry.scan(t, Source::Text, enabled).into_iter().map(|m| new_item(m, Vec::new(), 0, 0)).collect()
            }
            Body::Image(ImageBody { ocr: OcrState::Done { texts, unread, .. }, .. }) => {
                ocr_items(Vec::new(), texts, unread, registry, &enabled, 0, 0, &[])
            }
            Body::Image(_) => Vec::new(),
            Body::Pdf(b) => {
                let mut items = Vec::new();
                for (page, p) in b.pages.iter().enumerate() {
                    if let PageState::Done { layer, ocr } = &p.state {
                        items.extend(page_items(layer, ocr, registry, &enabled, page));
                    }
                }
                items
            }
        };
        self.refresh_copies();
    }

    /// Finds every other copy of each ticked value, anywhere in the document
    /// (all pages, every reading), and lists it as a ticked item of its own,
    /// so a value printed twice is never redacted only once. Copies are found
    /// like My info values (see [`MyInfo::copies`]). Call it again when ticks
    /// change: copies of values no longer ticked go away, and a copy the user
    /// unticked stays unticked. Runs once analysis is done (not per page).
    pub fn refresh_copies(&mut self) {
        // Where each copy is (page, reading, range), and whether it was ticked.
        type Place = (usize, usize, Range<usize>);
        let old: Vec<(Place, bool)> = self
            .items
            .iter()
            .filter(|i| i.copy_of.is_some())
            .map(|i| ((i.page, i.text_idx, i.m.range.clone()), i.checked))
            .collect();
        self.items.retain(|i| i.copy_of.is_none());
        if self.analysing() {
            return;
        }
        // One matcher per distinct ticked value.
        let mut sources: Vec<(usize, Zeroizing<String>, MyInfo)> = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            if !item.checked || item.m.rule_id == UNREAD_RULE {
                continue;
            }
            let value = Zeroizing::new(self.matched_str(item).to_string());
            let folded = crate::fold::normalize(&value).0;
            if sources.iter().any(|(_, v, _)| *crate::fold::normalize(v).0 == *folded) {
                continue;
            }
            let matcher = MyInfo::copies(&value);
            if !matcher.is_empty() {
                sources.push((i, value, matcher));
            }
        }
        if sources.is_empty() {
            return;
        }
        let mut copies: Vec<Item> = Vec::new();
        for reading in self.readings() {
            for (src, _, matcher) in &sources {
                for f in matcher.find(reading.text, reading.source) {
                    let range = f.range;
                    let boxes = reading.boxes(&range);
                    if reading.positioned && boxes.is_empty() {
                        continue;
                    }
                    let covered = |o: &Item| {
                        o.checked
                            && o.page == reading.page
                            && if reading.positioned {
                                boxes.iter().all(|b| o.boxes.iter().any(|a| covers(a, b) || same_spot(a, b)))
                            } else {
                                o.m.range.start < range.end && range.start < o.m.range.end
                            }
                    };
                    if self.items.iter().chain(&copies).any(covered) {
                        continue;
                    }
                    let s = &self.items[*src];
                    let key = (reading.page, reading.text_idx, range.clone());
                    let checked = old.iter().find(|(k, _)| *k == key).is_none_or(|(_, c)| *c);
                    let masked = crate::mask::mask(s.m.rule_id, s.m.kind, &reading.text[range.clone()]);
                    let m = Match { rule_id: s.m.rule_id, kind: s.m.kind, range, confidence: Confidence::High, masked };
                    let (page, text_idx) = (reading.page, reading.text_idx);
                    copies.push(Item { m, checked, boxes, text_idx, page, copy_of: Some(*src) });
                }
            }
        }
        self.items.extend(copies);
    }

    /// Every text the document was read as: the text itself, an image's OCR
    /// readings, each PDF page's text layer and OCR readings.
    fn readings(&self) -> Vec<Reading<'_>> {
        fn ocr<'a>(out: &mut Vec<Reading<'a>>, state: &'a OcrState, page: usize, offset: usize) {
            if let OcrState::Done { texts, .. } = state {
                for (i, t) in texts.iter().enumerate() {
                    out.push(Reading {
                        text: &t.text,
                        source: Source::Ocr,
                        page,
                        text_idx: i + offset,
                        positioned: true,
                        ocr: Some(t),
                        chars: &[],
                    });
                }
            }
        }
        let mut out = Vec::new();
        match &self.body {
            Body::Text(t) => out.push(Reading {
                text: t,
                source: Source::Text,
                page: 0,
                text_idx: 0,
                positioned: false,
                ocr: None,
                chars: &[],
            }),
            Body::Image(b) => ocr(&mut out, &b.ocr, 0, 0),
            Body::Pdf(b) => {
                for (page, p) in b.pages.iter().enumerate() {
                    if let PageState::Done { layer, ocr: o } = &p.state {
                        out.push(Reading {
                            text: &layer.text,
                            source: Source::Text,
                            page,
                            text_idx: 0,
                            positioned: true,
                            ocr: None,
                            chars: &layer.chars,
                        });
                        ocr(&mut out, o, page, 1);
                    }
                }
            }
        }
        out
    }

    /// Matched text of an item: from the file for text documents and PDF
    /// text layers, from the OCR output otherwise.
    pub fn matched_str(&self, item: &Item) -> &str {
        match &self.body {
            Body::Text(t) => &t[item.m.range.clone()],
            Body::Image(ImageBody { ocr: OcrState::Done { texts, .. }, .. }) => {
                texts.get(item.text_idx).map_or("", |t| &t.text[item.m.range.clone()])
            }
            Body::Image(_) => "",
            Body::Pdf(b) => match b.pages.get(item.page).map(|p| &p.state) {
                Some(PageState::Done { layer, .. }) if item.text_idx == 0 => &layer.text[item.m.range.clone()],
                Some(PageState::Done { ocr: OcrState::Done { texts, .. }, .. }) => {
                    texts.get(item.text_idx - 1).map_or("", |t| &t.text[item.m.range.clone()])
                }
                _ => "",
            },
        }
    }

    /// Redacted text, for text documents.
    pub fn redacted_text(&self) -> Option<Zeroizing<String>> {
        let ranges: Vec<_> = self.items.iter().filter(|i| i.checked).map(|i| i.m.range.clone()).collect();
        // (Text documents never have OCR or unread items.)
        self.text().map(|t| redact_text(t, &ranges))
    }

    /// Every box that will be burned into the image: checked detections plus manual boxes.
    pub fn redaction_boxes(&self, hide_length: bool) -> Vec<PixelRect> {
        self.redaction_boxes_on(0, hide_length)
    }

    /// Every box that will be burned into `page` (0 for images), widened
    /// when `hide_length` is on (see [`Document::burned_box`]).
    pub fn redaction_boxes_on(&self, page: usize, hide_length: bool) -> Vec<PixelRect> {
        let ctx = self.length_context(page, hide_length);
        let mut boxes: Vec<PixelRect> = self
            .items
            .iter()
            .filter(|i| i.checked && i.page == page)
            .flat_map(|i| i.boxes.iter().map(|b| burned_box(i, *b, ctx.as_ref())))
            .collect();
        match &self.body {
            Body::Image(b) => boxes.extend(b.manual.iter().copied()),
            Body::Pdf(b) => boxes.extend(b.pages.get(page).into_iter().flat_map(|p| p.manual.iter().copied())),
            Body::Text(_) => {}
        }
        // A value listed twice (an email address also in My info) has one box.
        let mut unique: Vec<PixelRect> = Vec::with_capacity(boxes.len());
        for b in boxes {
            if !unique.contains(&b) {
                unique.push(b);
            }
        }
        unique
    }
}

/// One text the document was read as, with how to place a range of it.
struct Reading<'a> {
    text: &'a str,
    source: Source,
    page: usize,
    /// As in [`Item::text_idx`].
    text_idx: usize,
    /// Ranges have boxes on the image or page (not a text document).
    positioned: bool,
    ocr: Option<&'a OcrText>,
    chars: &'a [(usize, PixelRect)],
}

impl Reading<'_> {
    /// Boxes for `range`: on OCR text the whole token, never part of it.
    fn boxes(&self, range: &Range<usize>) -> Vec<PixelRect> {
        match self.ocr {
            Some(t) => t.boxes_for(&t.token_range(range)),
            None if self.positioned => layer_boxes(self.chars, range),
            None => Vec::new(),
        }
    }
}

/// What Hide length needs to know about a page: its known text and width.
pub struct LengthContext {
    text: Vec<PixelRect>,
    width: f32,
}

impl Document {
    /// `None` when `hide_length` is off or the page isn't analysed.
    pub fn length_context(&self, page: usize, hide_length: bool) -> Option<LengthContext> {
        if !hide_length {
            return None;
        }
        let words = |ocr: &OcrState| -> Vec<PixelRect> {
            match ocr {
                // The merged reading: every word once.
                OcrState::Done { texts, .. } => texts.first().map(|t| t.word_rects().collect()).unwrap_or_default(),
                _ => Vec::new(),
            }
        };
        match &self.body {
            Body::Image(b) => Some(LengthContext { text: words(&b.ocr), width: b.image.width as f32 }),
            Body::Pdf(b) => {
                let p = b.pages.get(page)?;
                let PageState::Done { layer, ocr } = &p.state else { return None };
                let mut text = words(ocr);
                // Letters and digits only: words are runs of them.
                let alnum = |i: usize| layer.text[i..].chars().next().is_some_and(char::is_alphanumeric);
                text.extend(layer.chars.iter().filter(|(i, _)| alnum(*i)).map(|(_, r)| *r));
                Some(LengthContext { text, width: p.size?.0 as f32 })
            }
            Body::Text(_) => None,
        }
    }
}

/// The box burned for `b`, one of `item`'s boxes: widened by Hide length
/// when `ctx` is given. Unread areas aren't text of a known length and are
/// kept as they are; hand-drawn boxes never come through here.
pub fn burned_box(item: &Item, b: PixelRect, ctx: Option<&LengthContext>) -> PixelRect {
    match ctx {
        Some(c) if item.m.rule_id != UNREAD_RULE => crate::hide_length::widen(b, &c.text, c.width),
        _ => b,
    }
}

/// How far (in line heights) unread text may sit from a detected value and
/// still be taken as the rest of it: about one character. A token cut off by
/// OCR counts; so does unread text after a single space, which is redacted
/// too rather than risk leaving part of the value visible.
const CONTINUES_GAP: f32 = 0.5;

/// Kind of an unread area redacted because it continues a detected value.
pub const UNREAD_CONTINUES_KIND: &str = "Unread text continuing a detected value";

fn new_item(m: Match, boxes: Vec<PixelRect>, text_idx: usize, page: usize) -> Item {
    Item { checked: m.confidence == Confidence::High, m, boxes, text_idx, page, copy_of: None }
}

fn ocr_state(result: Result<OcrPage, OcrError>) -> OcrState {
    match result {
        Ok(page) => {
            let mut texts = vec![OcrText::new(&page.lines)];
            texts.extend(page.passes.iter().map(|p| OcrText::new(p)));
            OcrState::Done { texts, unread: page.unread, language: page.language }
        }
        Err(e) => OcrState::Failed(e),
    }
}

/// The boxes share some area (merely adjacent words don't).
fn touches(a: &PixelRect, b: &PixelRect) -> bool {
    a.right().min(b.right()) > a.x.max(b.x) && a.bottom().min(b.bottom()) > a.y.max(b.y)
}

/// Detections on OCR readings, added to `items`, which may already hold exact
/// matches from a PDF text layer (those are never replaced). The same value
/// found by several passes is kept once (the best confidence wins). Unread
/// areas mostly covered by `known` (text-layer characters) are dropped: that
/// text was read from the file.
#[allow(clippy::too_many_arguments)]
fn ocr_items(
    mut items: Vec<Item>,
    texts: &[OcrText],
    unread: &[PixelRect],
    registry: &Registry,
    enabled: &impl Fn(&str) -> bool,
    page: usize,
    idx_offset: usize,
    known: &[PixelRect],
) -> Vec<Item> {
    let fixed = items.len();
    for (ti, t) in texts.iter().enumerate() {
        for m in registry.scan(&t.text, Source::Ocr, enabled) {
            // Boxes cover the whole token, never part of it.
            let boxes = t.boxes_for(&t.token_range(&m.range));
            if boxes.is_empty() {
                continue;
            }
            let new = new_item(m, boxes, ti + idx_offset, page);
            let overlaps =
                |old: &Item| old.boxes.iter().any(|a| new.boxes.iter().any(|b| same_spot(a, b) || same_spot(b, a)));
            let same_rule = items.iter().position(|o| o.m.rule_id == new.m.rule_id && overlaps(o));
            match same_rule {
                Some(i) if i >= fixed && items[i].m.confidence < new.m.confidence => items[i] = new,
                Some(_) => {}
                // A low-confidence reading mostly covered by a confident
                // match of another rule is noise from a misread pass. (A
                // confident phone number inside a partial IBAN does not hide
                // the IBAN.)
                None if new.m.confidence == Confidence::Low
                    && items.iter().any(|o| {
                        o.m.confidence == Confidence::High
                            && new.boxes.iter().all(|b| o.boxes.iter().any(|a| covers(a, b)))
                    }) => {}
                // On a PDF, an OCR reading inside a confident text-layer
                // match (of any rule) is the same text misread: the file's
                // own text is exact and that area is redacted already.
                None if items[..fixed].iter().any(|o| {
                    o.m.confidence == Confidence::High && new.boxes.iter().all(|b| o.boxes.iter().any(|a| covers(a, b)))
                }) => {}
                None => items.push(new),
            }
        }
    }
    // A random-looking string touching a mark of a specific rule is that
    // same value read by another pass (e.g. 37 of a token's 40 characters):
    // it is already caught, so it must not ask for a look. Done after all
    // passes, so the order the passes ran in doesn't matter.
    let specific: Vec<PixelRect> =
        items.iter().filter(|o| !Registry::is_catch_all(o.m.rule_id)).flat_map(|o| o.boxes.iter().copied()).collect();
    let mut index = 0;
    items.retain(|o| {
        index += 1;
        index <= fixed
            || !Registry::is_catch_all(o.m.rule_id)
            || !o.boxes.iter().any(|b| specific.iter().any(|s| touches(b, s)))
    });
    // Unread text is shown unchecked, with a warning: it may be an icon or a
    // line, so the user decides. Unread text touching a detected value on its
    // line is the rest of that token (OCR stopped reading mid-token), so it
    // is redacted with it.
    let detected: Vec<(PixelRect, bool)> =
        items[fixed..].iter().flat_map(|o| o.boxes.iter().map(move |b| (*b, o.checked))).collect();
    let continues = |r: &PixelRect| {
        detected.iter().any(|(b, checked)| {
            let gap = (r.x - b.right()).max(b.x - r.right());
            let overlap = r.bottom().min(b.bottom()) - r.y.max(b.y);
            *checked && gap <= CONTINUES_GAP * b.h && overlap > 0.5 * r.h.min(b.h)
        })
    };
    let read_from_file = |r: &PixelRect| {
        let area: f32 = known
            .iter()
            .map(|k| {
                let w = (r.right().min(k.right()) - r.x.max(k.x)).max(0.0);
                let h = (r.bottom().min(k.bottom()) - r.y.max(k.y)).max(0.0);
                w * h
            })
            .sum();
        area > 0.5 * r.w * r.h
    };
    for (i, r) in unread.iter().filter(|r| !read_from_file(r)).enumerate() {
        let continues = continues(r);
        items.push(Item {
            m: Match {
                rule_id: UNREAD_RULE,
                kind: if continues { UNREAD_CONTINUES_KIND } else { "Text-like area OCR could not read" },
                range: 0..0,
                confidence: Confidence::Low,
                // Named for people, not by position: Show finds it.
                masked: format!("Unread text {}", i + 1),
            },
            checked: continues,
            boxes: vec![*r],
            text_idx: 0,
            page,
            copy_of: None,
        });
    }
    items
}

/// Detections on one analysed PDF page: exact matches on the text layer
/// first, then whatever OCR of the page image adds (scanned pages, pictures,
/// form fields, glyphs without a Unicode mapping).
fn page_items(
    layer: &TextLayer,
    ocr: &OcrState,
    registry: &Registry,
    enabled: &impl Fn(&str) -> bool,
    page: usize,
) -> Vec<Item> {
    let items: Vec<Item> = registry
        .scan(&layer.text, Source::Text, enabled)
        .into_iter()
        .filter_map(|m| {
            let boxes = layer_boxes(&layer.chars, &m.range);
            (!boxes.is_empty()).then(|| new_item(m, boxes, 0, page))
        })
        .collect();
    match ocr {
        OcrState::Done { texts, unread, .. } => {
            let known: Vec<PixelRect> = layer.chars.iter().map(|(_, r)| *r).collect();
            ocr_items(items, texts, unread, registry, enabled, page, 1, &known)
        }
        _ => items,
    }
}

/// Boxes for a text-layer match: the union of its characters' boxes, split
/// where the text continues on another line or jumps (columns). Works for
/// rotated text too: characters join along whichever direction they run.
pub fn layer_boxes(chars: &[(usize, PixelRect)], range: &Range<usize>) -> Vec<PixelRect> {
    let mut out: Vec<PixelRect> = Vec::new();
    let mut prev: Option<PixelRect> = None;
    for (_, r) in chars.iter().filter(|(o, _)| range.contains(o)) {
        let joins = prev.is_some_and(|p| {
            let gap_x = (p.x.max(r.x) - p.right().min(r.right())).max(0.0);
            let gap_y = (p.y.max(r.y) - p.bottom().min(r.bottom())).max(0.0);
            let size = p.w.max(p.h).max(r.w.max(r.h));
            // Same line: the boxes overlap across the reading direction and
            // the gap along it is at most about a word space.
            (p.y < r.bottom() && r.y < p.bottom() && gap_x <= 1.5 * size)
                || (p.x < r.right() && r.x < p.right() && gap_y <= 1.5 * size)
        });
        match out.last_mut() {
            Some(last) if joins => *last = last.union(r),
            _ => out.push(*r),
        }
        prev = Some(*r);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::OcrWord;

    /// My info added after a document was opened (saved, or unlocked)
    /// means a new scan: its marks start ticked like any confident match.
    /// An email address that is also in My info is listed under both, and
    /// the two marks tick and untick together; someone else's address
    /// with the same name in it is an email, not My info.
    #[test]
    fn my_info_marks_start_ticked_and_twins_tick_together() {
        let text = "Email: giulia.ferraresi@example.com, not giulia.ferraresi@example.org
";
        let mut doc =
            Document::from_text("a.txt".into(), Zeroizing::new(text.into()), &Registry::with_default_rules(), |_| true);
        let entry =
            |v: &str| crate::myinfo::Entry { label: Zeroizing::new(String::new()), value: Zeroizing::new(v.into()) };
        doc.rescan(
            &Registry::with_my_info(&[entry("Giulia Ferraresi"), entry("giulia.ferraresi@example.com")]),
            |_| true,
        );
        let mut found: Vec<(&str, String, bool)> =
            doc.items.iter().map(|i| (i.m.rule_id, doc.matched_str(i).to_string(), i.checked)).collect();
        found.sort();
        let com = "giulia.ferraresi@example.com".to_string();
        let org = "giulia.ferraresi@example.org".to_string();
        assert_eq!(found, [("email", com.clone(), true), ("email", org.clone(), true), ("myinfo", com.clone(), true)]);

        let email = doc.items.iter().position(|i| i.m.rule_id == "email" && doc.matched_str(i) == com).unwrap();
        doc.set_checked(&[email], false);
        let ticked =
            |rule: &str, v: &str| doc.items.iter().any(|i| i.m.rule_id == rule && doc.matched_str(i) == v && i.checked);
        assert!(!ticked("myinfo", &com), "its My info twin is unticked with it");
        assert!(ticked("email", &org), "other marks keep their tick");
        // The band counts boxes: the twins are one value, left visible.
        let c = doc.counts();
        assert_eq!((c.redacted, c.visible), (1, 1));
    }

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
        assert_eq!(doc.redaction_boxes(false).len(), 1);
        let unread = doc.items.iter().find(|i| i.m.rule_id == UNREAD_RULE).unwrap();
        assert!(!unread.checked, "unread areas start unchecked");

        doc.image_mut().unwrap().manual.push(PixelRect::new(1.0, 1.0, 5.0, 5.0));
        assert_eq!(doc.redaction_boxes(false).len(), 2);

        // The band: the email and the hand-drawn box are blacked out, the
        // card and the unread area need a look.
        assert_eq!(doc.counts(), Counts { redacted: 2, visible: 0, check: 1, unread: 1 });
        assert_eq!(doc.counts().needing_a_look(), 2);
        let look: Vec<&str> = doc.needing_a_look().iter().map(|&i| doc.items[i].m.rule_id).collect();
        assert_eq!(look, ["card", UNREAD_RULE]);
        let email = doc.items.iter().position(|i| i.m.rule_id == "email").unwrap();
        doc.items[email].checked = false;
        assert_eq!(doc.counts(), Counts { redacted: 1, visible: 1, check: 1, unread: 1 });
        // Ticking the card means it no longer needs a look.
        let card = doc.items.iter().position(|i| i.m.rule_id == "card").unwrap();
        doc.items[card].checked = true;
        assert_eq!(doc.counts().needing_a_look(), 1);

        // "Black out these": the rest is ticked; left-visible marks stay so.
        doc.items[card].checked = false;
        assert_eq!(doc.tick_needing_a_look(), 2);
        assert_eq!(doc.counts(), Counts { redacted: 3, visible: 1, check: 0, unread: 0 });
    }

    /// shots-m3: one pass read a GitHub token without its ghp_ prefix as a
    /// random-looking string, another read the whole token. The string must
    /// not add a "to check" mark, whichever pass came first.
    #[test]
    fn random_strings_overlapping_a_specific_mark_are_dropped() {
        let token = "ghp_8fK2xQmZ7vLw3NcR9tYb1HsJd4Ue6PaGq0Vz".to_string();
        let partial = &token[4..];
        // OCR flags random strings only after a label, as on the ticket.
        let page = |lines: Option<OcrWord>, pass: Option<OcrWord>| OcrPage {
            language: "en-US".into(),
            passes: vec![vec![[word("token:", 0.0)].into_iter().chain(pass).collect()]],
            unread: Vec::new(),
            lines: vec![[word("token:", 0.0)].into_iter().chain(lines).collect()],
        };
        let rules = |doc: &Document| doc.items.iter().map(|i| i.m.rule_id).collect::<Vec<_>>();
        let registry = Registry::with_default_rules();
        let new_doc = || {
            let img = Rgba { width: 600, height: 20, pixels: Zeroizing::new(vec![0; 600 * 20 * 4]) };
            Document::from_image("x.png".into(), img, Vec::new())
        };

        // Alone, the partial reading is flagged: the test would catch nothing otherwise.
        let mut doc = new_doc();
        doc.set_ocr_result(Ok(page(Some(word(partial, 84.0)), None)), &registry, |_| true);
        assert_eq!(rules(&doc), ["entropy"]);

        for (first, second) in [(word(partial, 84.0), word(&token, 60.0)), (word(&token, 60.0), word(partial, 84.0))] {
            let mut doc = new_doc();
            doc.set_ocr_result(Ok(page(Some(first), Some(second))), &registry, |_| true);
            assert_eq!(rules(&doc), ["api_keys"]);
            assert_eq!(doc.counts().needing_a_look(), 0);
        }
    }

    /// pdf_014: OCR read "key: 3342116195:AAnVE1" and stopped; the rest of
    /// the bot token was unread ink right after it. The phone rule matched
    /// only the digits. The box must cover the whole word, and the unread
    /// rest of the token must be redacted with it.
    #[test]
    fn values_cut_short_by_ocr_are_redacted_to_the_end_of_the_token() {
        let img = Rgba { width: 800, height: 100, pixels: Zeroizing::new(vec![0; 800 * 100 * 4]) };
        let mut doc = Document::from_image("x.png".into(), img, Vec::new());
        let page = OcrPage {
            language: "en-US".into(),
            passes: Vec::new(),
            unread: vec![
                PixelRect::new(186.0, -2.0, 304.0, 14.0), // the rest of the token, 2 px on
                PixelRect::new(0.0, 60.0, 100.0, 12.0),   // something else, on another line
            ],
            lines: vec![vec![word("key:", 0.0), word("3342116195:AAnVE1", 48.0)]],
        };
        doc.set_ocr_result(Ok(page), &Registry::with_default_rules(), |_| true);

        let phone = doc.items.iter().find(|i| i.m.rule_id == "phone").expect("the digits look like a phone number");
        assert_eq!(phone.boxes, [PixelRect::new(48.0, 0.0, 136.0, 10.0)], "the whole word, not just the digits");
        let unread: Vec<&Item> = doc.items.iter().filter(|i| i.m.rule_id == UNREAD_RULE).collect();
        assert_eq!(unread.len(), 2);
        assert!(unread[0].checked && unread[0].m.kind == UNREAD_CONTINUES_KIND, "rest of the token is redacted");
        assert!(!unread[1].checked, "unrelated unread areas still start unchecked");
        // Together the boxes reach the end of the token's ink.
        let right = doc.redaction_boxes(false).iter().map(|b| b.right()).fold(0.0, f32::max);
        assert_eq!(right, 490.0);
    }

    /// Characters 10 px wide on a 12 px line, laid out left to right
    /// (`dir` 0) or top to bottom (`dir` 1, a page rotated by 90 degrees).
    fn layer(text: &str, dir: u8) -> Vec<(usize, PixelRect)> {
        let mut out = Vec::new();
        let (mut line, mut col) = (0.0, 0.0);
        for (o, c) in text.char_indices() {
            match c {
                '\n' => (line, col) = (line + 20.0, 0.0),
                ' ' => col += 1.0,
                _ => {
                    let (a, b) = (col * 10.0, line);
                    out.push((
                        o,
                        if dir == 0 { PixelRect::new(a, b, 10.0, 12.0) } else { PixelRect::new(b, a, 12.0, 10.0) },
                    ));
                    col += 1.0;
                }
            }
        }
        out
    }

    #[test]
    fn layer_boxes_join_words_and_split_lines() {
        let text = "pay to ab cd\nef now";
        for dir in [0, 1] {
            let chars = layer(text, dir);
            let start = text.find("ab").unwrap();
            let boxes = layer_boxes(&chars, &(start..text.find(" now").unwrap()));
            assert_eq!(boxes.len(), 2, "dir {dir}: {boxes:?}");
            let (long, short) = if dir == 0 { (boxes[0].w, boxes[0].h) } else { (boxes[0].h, boxes[0].w) };
            assert_eq!((long, short), (50.0, 12.0), "dir {dir}: 'ab cd' is one box");
        }
    }

    #[test]
    fn hide_length_widens_detected_boxes_only() {
        let img = Rgba { width: 400, height: 70, pixels: Zeroizing::new(vec![0; 400 * 70 * 4]) };
        let mut doc = Document::from_image("x.png".into(), img, Vec::new());
        let w = |t: &str, x: f32, y: f32| OcrWord {
            text: Zeroizing::new(t.into()),
            rect: PixelRect::new(x, y, 8.0 * t.len() as f32, 10.0),
        };
        let page = OcrPage {
            language: "en-US".into(),
            passes: Vec::new(),
            unread: vec![PixelRect::new(0.0, 50.0, 100.0, 12.0)],
            lines: vec![
                vec![w("mail", 0.0, 0.0), w("ma@example.com", 40.0, 0.0), w("ok", 300.0, 0.0)],
                vec![w("mail", 0.0, 20.0), w("zz@example.org", 40.0, 20.0)],
            ],
        };
        doc.set_ocr_result(Ok(page), &Registry::with_default_rules(), |_| true);
        doc.items.iter_mut().for_each(|i| i.checked = true);
        doc.image_mut().unwrap().manual.push(PixelRect::new(5.0, 60.0, 7.0, 5.0));

        let plain = doc.redaction_boxes(false);
        let hidden = doc.redaction_boxes(true);
        assert_eq!(plain.len(), hidden.len());
        let find = |boxes: &[PixelRect], y: f32| *boxes.iter().find(|b| b.y == y).unwrap();
        // Followed by "ok": 112 px rounded up to a step of 2 x 10 px.
        assert_eq!(find(&plain, 0.0).w, 112.0);
        assert_eq!(find(&hidden, 0.0).w, 120.0);
        // Ends its line: reaches the right edge of the text ("ok" ends at 316).
        assert_eq!(find(&hidden, 20.0).right(), 316.0);
        // The unread area and the hand-drawn box are unchanged.
        assert_eq!(find(&hidden, 50.0), find(&plain, 50.0));
        assert_eq!(find(&hidden, 60.0), PixelRect::new(5.0, 60.0, 7.0, 5.0));

        // PDFs: the text layer's characters count as text too.
        let mut pdf = Document::from_pdf("x.pdf".into(), Zeroizing::new(Vec::new()), 1);
        let text = "mail ma@example.com";
        let none = OcrPage { language: String::new(), lines: Vec::new(), passes: Vec::new(), unread: Vec::new() };
        pdf.set_page_scan(0, Ok((scan(text, layer(text, 0)), Ok(none))), &Registry::with_default_rules(), |_| true);
        let b = pdf.redaction_boxes_on(0, true);
        assert_eq!(pdf.redaction_boxes_on(0, false)[0].w, 140.0);
        assert_eq!(b[0].w, 144.0, "a whole number of 24 px steps");
    }

    fn scan(text: &str, chars: Vec<(usize, PixelRect)>) -> PageScan {
        let image = Rgba { width: 600, height: 200, pixels: Zeroizing::new(vec![255; 600 * 200 * 4]) };
        PageScan { image, text: Zeroizing::new(text.into()), chars, unmapped: 0, images: 0, crops: Vec::new() }
    }

    #[test]
    fn pdf_pages_combine_text_layer_and_ocr() {
        let registry = Registry::with_default_rules();
        let mut doc = Document::from_pdf("x.pdf".into(), Zeroizing::new(Vec::new()), 2);
        assert!(doc.analysing());

        // Page 0: the e-mail is in the text layer and OCR reads it too; a
        // second e-mail is only in a picture (OCR only); one unread area is
        // over text-layer characters, another is not.
        let text = "mail ma@example.com";
        let chars = layer(text, 0);
        let ocr = OcrPage {
            language: "en-US".into(),
            passes: Vec::new(),
            unread: vec![PixelRect::new(50.0, 0.0, 100.0, 12.0), PixelRect::new(0.0, 150.0, 80.0, 12.0)],
            lines: vec![
                vec![word("mail", 0.0), word("ma@example.com", 50.0)],
                vec![OcrWord {
                    text: Zeroizing::new("pic@example.org".into()),
                    rect: PixelRect::new(300.0, 100.0, 120.0, 12.0),
                }],
                // A pass misreading part of the e-mail as a phone number.
                vec![
                    OcrWord { text: Zeroizing::new("Tel".into()), rect: PixelRect::new(52.0, 1.0, 14.0, 10.0) },
                    OcrWord { text: Zeroizing::new("+39".into()), rect: PixelRect::new(70.0, 1.0, 20.0, 10.0) },
                    OcrWord { text: Zeroizing::new("347".into()), rect: PixelRect::new(94.0, 1.0, 20.0, 10.0) },
                    OcrWord { text: Zeroizing::new("1234567".into()), rect: PixelRect::new(118.0, 1.0, 50.0, 10.0) },
                ],
            ],
        };
        doc.set_page_scan(0, Ok((scan(text, chars), Ok(ocr))), &registry, |_| true);
        assert!(doc.analysing(), "page 1 is still pending");
        doc.set_page_scan(1, Err("broken page".into()), &registry, |_| true);
        assert!(!doc.analysing());

        let emails: Vec<&Item> = doc.items.iter().filter(|i| i.m.rule_id == "email").collect();
        assert_eq!(emails.len(), 2, "same e-mail from layer and OCR is kept once");
        assert_eq!(emails[0].text_idx, 0, "text-layer match wins");
        assert_eq!(emails[0].boxes, [PixelRect::new(50.0, 0.0, 140.0, 12.0)]);
        assert_eq!(doc.matched_str(emails[0]), "ma@example.com");
        assert_eq!(emails[1].text_idx, 1);
        assert_eq!(doc.matched_str(emails[1]), "pic@example.org");
        assert!(!doc.items.iter().any(|i| i.m.rule_id == "phone"), "misread inside a text-layer match is dropped");
        let unread: Vec<&Item> = doc.items.iter().filter(|i| i.m.rule_id == UNREAD_RULE).collect();
        assert_eq!(unread.len(), 1, "the area over text-layer characters was read from the file");
        assert_eq!(unread[0].boxes[0].y, 150.0);
        assert_eq!(unread[0].m.masked, "Unread text 1", "named for people: no sizes or coordinates");

        assert!(doc.items.iter().all(|i| i.page == 0));
        assert_eq!(doc.redaction_boxes_on(0, false).len(), 2);
        assert!(doc.redaction_boxes_on(1, false).is_empty());
        doc.pdf_mut().unwrap().current = 1;
        doc.manual_mut().unwrap().push(PixelRect::new(1.0, 1.0, 5.0, 5.0));
        assert_eq!(doc.redaction_boxes_on(1, false).len(), 1);
        assert_eq!(doc.redaction_boxes_on(0, false).len(), 2, "manual boxes stay on their page");
        assert!(matches!(doc.pdf().unwrap().pages[1].state, PageState::Failed(_)));
    }
}
