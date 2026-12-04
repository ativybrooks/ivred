//! "Keep text" export (docs/pdf-export.md, option (b)): M8 spike, not used by
//! the app. The original file is edited instead of rasterized: everything
//! under a redaction box is removed and the rest of the page stays as it
//! was (selectable text, vectors, images).
//!
//! Per page, through PDFium's page-object API:
//!
//! - annotations and form fields are first merged into the page content
//!   (`FPDFPage_Flatten`), so visible field values stay visible;
//! - every text object on the page is removed and each of its characters
//!   not under a box is drawn again as a one-glyph text object with the
//!   same font, size, colours and render mode, at the character's own
//!   position (so kerning, `TJ` offsets, character spacing and rotation need
//!   no re-layout; PDFium would drop `Tc` from objects left as they were).
//!   Characters are re-encoded from their Unicode value; a character without
//!   one can't be re-emitted and the page is reported;
//! - a Form XObject that touches a box is replaced by copies of its
//!   contents (PDFium can't rewrite a form's own stream);
//! - in images under a box the covered pixels are painted black and the
//!   image is stored again (decoded, so any encoding works);
//! - paths and shadings that lie entirely inside a box are removed;
//! - text right of a box on the same line is moved so that it starts one
//!   space after the box: otherwise its exact position would give away the
//!   exact width of what was removed (the glyph-position leak), which is
//!   more precise than the box itself;
//! - the boxes are drawn as black rectangles on top.
//!
//! Measured on the harness: no value recoverable, but text on pages rotated
//! 180° no longer extracts in order, so this is not shipped (see the M8
//! section of docs/pdf-export.md).
//!
//! The edited file is saved, opened again and its pages imported into a new,
//! empty document, so only what the pages reference is written: no old
//! content streams, metadata, bookmarks, attachments, scripts or earlier
//! revisions.

use crate::flatten::{FlattenError, PageBoxes};
use crate::pdf::{self, PdfError};
use pdfium_render::prelude::*;
use std::os::raw::{c_int, c_ulong, c_void};
use zeroize::Zeroizing;

const FLAT_PRINT: c_int = 1;
const FLATTEN_FAIL: c_int = 0;
const FILLMODE_WINDING: c_int = 2;
const NO_INCREMENTAL: FPDF_DWORD = 2;
const BITMAP_GRAY: c_int = 1;
const BITMAP_BGR: c_int = 2;

/// What an export did, and why a page couldn't be handled safely.
#[derive(Debug, Default, Clone)]
pub struct Report {
    pub text_objects_split: usize,
    pub glyphs_redrawn: usize,
    pub glyphs_removed: usize,
    pub glyphs_moved: usize,
    pub images_blanked: usize,
    pub paths_removed: usize,
    /// Paths and shadings that only partly overlap a box: left in place,
    /// under the black rectangle.
    pub paths_partly_covered: usize,
    /// Per page, per box (in the order given): how far the text after it
    /// on its line was moved, in points (`None`: no text after it).
    pub moves: Vec<Vec<Option<f32>>>,
    /// (page, reason): content under a box that this export can't remove
    /// safely. An export with problems must not be used.
    pub problems: Vec<(usize, String)>,
}

/// A rectangle in page space (points, PDF user space of the page).
#[derive(Clone, Copy, Debug)]
struct Area {
    l: f32,
    b: f32,
    r: f32,
    t: f32,
}

impl Area {
    fn overlap(&self, o: &Area) -> f32 {
        let w = (self.r.min(o.r) - self.l.max(o.l)).max(0.0);
        let h = (self.t.min(o.t) - self.b.max(o.b)).max(0.0);
        w * h
    }

    fn contains(&self, o: &Area, slack: f32) -> bool {
        o.l >= self.l - slack && o.r <= self.r + slack && o.b >= self.b - slack && o.t <= self.t + slack
    }

    fn contains_point(&self, x: f32, y: f32) -> bool {
        x >= self.l && x <= self.r && y >= self.b && y <= self.t
    }

    fn area(&self) -> f32 {
        (self.r - self.l).max(0.0) * (self.t - self.b).max(0.0)
    }
}

#[derive(Clone, Copy)]
struct Matrix {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Matrix {
    const IDENTITY: Self = Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    fn from(m: &FS_MATRIX) -> Self {
        Self { a: m.a, b: m.b, c: m.c, d: m.d, e: m.e, f: m.f }
    }

    fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    /// `self` then `outer`.
    fn then(&self, outer: &Matrix) -> Matrix {
        Matrix {
            a: self.a * outer.a + self.b * outer.c,
            b: self.a * outer.b + self.b * outer.d,
            c: self.c * outer.a + self.d * outer.c,
            d: self.c * outer.b + self.d * outer.d,
            e: self.e * outer.a + self.f * outer.c + outer.e,
            f: self.e * outer.b + self.f * outer.d + outer.f,
        }
    }
}

/// A page object, with the top-level object it sits in (itself at the top
/// level) and the form object holding it, if any.
struct Obj {
    handle: FPDF_PAGEOBJECT,
    kind: c_int,
    top: FPDF_PAGEOBJECT,
    parent: Option<FPDF_PAGEOBJECT>,
    /// Object space to page space.
    ctm: Matrix,
}

/// One character of the page's text, as PDFium's text extraction sees it.
struct Char {
    obj: FPDF_PAGEOBJECT,
    unicode: u32,
    mapped: bool,
    area: Area,
    matrix: Matrix,
    origin: (f32, f32),
    hit: bool,
}

/// `move_text`: move text right of a box to one space after it (on in any
/// real export; off only to measure the leak it closes).
pub fn keep_text(
    original: &[u8],
    pages: &[PageBoxes],
    padding: f32,
    move_text: bool,
) -> Result<(Zeroizing<Vec<u8>>, Report), FlattenError> {
    let pdfium = pdf::instance()?;
    let b = pdfium.bindings();
    let mut report = Report::default();
    let edited = unsafe {
        let doc = b.FPDF_LoadMemDocument64(original, None);
        if doc.is_null() {
            return Err(PdfError::Invalid("PDFium could not open the file".into()).into());
        }
        let result = edit(b, doc, pages, padding, move_text, &mut report).and_then(|()| save(b, doc));
        b.FPDF_CloseDocument(doc);
        result?
    };
    // A new document with only the pages: nothing unreferenced survives.
    let out = unsafe {
        let src = b.FPDF_LoadMemDocument64(&edited, None);
        if src.is_null() {
            return Err(FlattenError::Encode("the edited file could not be read back".into()));
        }
        let dest = b.FPDF_CreateNewDocument();
        let ok = b.FPDF_ImportPagesByIndex(dest, src, std::ptr::null(), 0, 0) != 0;
        let out = if ok { save(b, dest) } else { Err(FlattenError::Encode("importing the pages failed".into())) };
        let out = out.map(|mut o| {
            strip_info(&mut o);
            o
        });
        b.FPDF_CloseDocument(dest);
        b.FPDF_CloseDocument(src);
        out?
    };
    Ok((out, report))
}

unsafe fn edit(
    b: &dyn PdfiumLibraryBindings,
    doc: FPDF_DOCUMENT,
    pages: &[PageBoxes],
    padding: f32,
    move_text: bool,
    report: &mut Report,
) -> Result<(), FlattenError> {
    if unsafe { b.FPDF_GetPageCount(doc) } as usize != pages.len() {
        return Err(FlattenError::PageMismatch);
    }
    for (i, boxes) in pages.iter().enumerate() {
        unsafe {
            // Annotations and fields into the content, then a fresh load.
            let page = b.FPDF_LoadPage(doc, i as c_int);
            if page.is_null() {
                return Err(PdfError::Invalid(format!("page {} could not be read", i + 1)).into());
            }
            if b.FPDFPage_Flatten(page, FLAT_PRINT) == FLATTEN_FAIL {
                report.problems.push((i, "annotations could not be merged into the page".into()));
            }
            b.FPDF_ClosePage(page);
            let mut page = b.FPDF_LoadPage(doc, i as c_int);
            // Pages without boxes keep their content stream as it is.
            let changed = !boxes.boxes.is_empty();
            if changed {
                edit_page(b, doc, &mut page, i, boxes, (padding, move_text), report);
            }
            while b.FPDFPage_GetAnnotCount(page) > 0 {
                if b.FPDFPage_RemoveAnnot(page, 0) == 0 {
                    report.problems.push((i, "an annotation could not be removed".into()));
                    break;
                }
            }
            if changed && b.FPDFPage_GenerateContent(page) == 0 {
                report.problems.push((i, "the page content could not be written".into()));
            }
            b.FPDF_ClosePage(page);
        }
    }
    Ok(())
}

/// The boxes of one page in page space.
unsafe fn areas(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE, boxes: &PageBoxes, padding: f32) -> Vec<Area> {
    let (w, h) = boxes.size;
    boxes
        .boxes
        .iter()
        .map(|r| {
            let (x0, y0, x1, y1) = r.padded_pixels(padding, w, h);
            let corner = |x: u32, y: u32| {
                let (mut px, mut py) = (0.0, 0.0);
                unsafe {
                    b.FPDF_DeviceToPage(page, 0, 0, w as c_int, h as c_int, 0, x as c_int, y as c_int, &mut px, &mut py)
                };
                (px as f32, py as f32)
            };
            let (a, c) = (corner(x0, y0), corner(x1, y1));
            Area { l: a.0.min(c.0), r: a.0.max(c.0), b: a.1.min(c.1), t: a.1.max(c.1) }
        })
        .collect()
}

unsafe fn objects(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE) -> Vec<Obj> {
    fn walk(
        b: &dyn PdfiumLibraryBindings,
        o: FPDF_PAGEOBJECT,
        top: FPDF_PAGEOBJECT,
        parent: Option<FPDF_PAGEOBJECT>,
        outer: Matrix,
        out: &mut Vec<Obj>,
    ) {
        let kind = unsafe { b.FPDFPageObj_GetType(o) };
        let mut m = FS_MATRIX { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
        let own = if unsafe { b.FPDFPageObj_GetMatrix(o, &mut m) } != 0 { Matrix::from(&m) } else { Matrix::IDENTITY };
        let ctm = own.then(&outer);
        out.push(Obj { handle: o, kind, top, parent, ctm });
        if kind == FPDF_PAGEOBJ_FORM as c_int {
            let n = unsafe { b.FPDFFormObj_CountObjects(o) };
            for k in 0..n.max(0) {
                let child = unsafe { b.FPDFFormObj_GetObject(o, k as c_ulong) };
                if !child.is_null() {
                    walk(b, child, top, Some(o), ctm, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    let n = unsafe { b.FPDFPage_CountObjects(page) };
    for k in 0..n {
        let o = unsafe { b.FPDFPage_GetObject(page, k) };
        if !o.is_null() {
            walk(b, o, o, None, Matrix::IDENTITY, &mut out);
        }
    }
    out
}

unsafe fn chars(b: &dyn PdfiumLibraryBindings, tp: FPDF_TEXTPAGE, areas: &[Area]) -> Vec<Char> {
    let n = unsafe { b.FPDFText_CountChars(tp) };
    let mut out = Vec::new();
    for i in 0..n.max(0) {
        unsafe {
            if b.FPDFText_IsGenerated(tp, i) == 1 {
                continue;
            }
            let obj = b.FPDFText_GetTextObject(tp, i);
            if obj.is_null() {
                continue;
            }
            let mut r = FS_RECTF { left: 0.0, top: 0.0, right: 0.0, bottom: 0.0 };
            b.FPDFText_GetLooseCharBox(tp, i, &mut r);
            let area =
                Area { l: r.left.min(r.right), r: r.left.max(r.right), b: r.bottom.min(r.top), t: r.bottom.max(r.top) };
            let mut m = FS_MATRIX { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
            b.FPDFText_GetMatrix(tp, i, &mut m);
            let (mut ox, mut oy) = (0.0, 0.0);
            b.FPDFText_GetCharOrigin(tp, i, &mut ox, &mut oy);
            let unicode = b.FPDFText_GetUnicode(tp, i);
            let mapped = b.FPDFText_HasUnicodeMapError(tp, i) == 0 && unicode != 0;
            let (cx, cy) = ((area.l + area.r) / 2.0, (area.b + area.t) / 2.0);
            // Under a box: its centre, or a fifth of it. A neighbour grazed
            // by the box padding stays.
            let hit = areas.iter().any(|a| a.contains_point(cx, cy) || a.overlap(&area) > 0.2 * area.area().max(0.01));
            out.push(Char {
                obj,
                unicode,
                mapped,
                area,
                matrix: Matrix::from(&m),
                origin: (ox as f32, oy as f32),
                hit,
            });
        }
    }
    out
}

/// Index of `o` among the page's top-level objects.
unsafe fn index_of(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE, o: FPDF_PAGEOBJECT) -> Option<usize> {
    let n = unsafe { b.FPDFPage_CountObjects(page) };
    (0..n).find(|&k| unsafe { b.FPDFPage_GetObject(page, k) } == o).map(|k| k as usize)
}

/// Removes `o` (top-level or inside a form object) and frees it.
unsafe fn remove(b: &dyn PdfiumLibraryBindings, page: FPDF_PAGE, o: &Obj) -> bool {
    let ok = unsafe {
        match o.parent {
            None => b.FPDFPage_RemoveObject(page, o.handle) != 0,
            Some(form) => b.FPDFFormObj_RemoveObject(form, o.handle) != 0,
        }
    };
    if ok {
        unsafe { b.FPDFPageObj_Destroy(o.handle) };
    }
    ok
}

/// Characters right of a box on its line, up to the first wide gap: their
/// positions depend on the width of what the box hides. Returns
/// (char index, shift along the line) so that the first one starts one
/// space after the box.
fn shifts(chars: &[Char], areas: &[Area], moves: &mut Vec<Option<f32>>) -> Vec<(usize, f32)> {
    // (char, shift, end of the box it follows): with several boxes on a
    // line, a character follows the nearest box before it.
    let mut out: Vec<(usize, f32, f32)> = Vec::new();
    moves.clear();
    for a in areas {
        moves.push(None);
        // Removed characters under this box, to find the line and direction.
        // The one most inside it: the box's padding can reach the lines
        // above and below.
        let Some(first) = chars
            .iter()
            .filter(|c| c.hit)
            .map(|c| (c, a.overlap(&c.area) / c.area.area().max(0.01)))
            .filter(|(_, f)| *f > 0.0)
            .max_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(c, _)| c)
        else {
            continue;
        };
        let dir = {
            let (dx, dy) = (first.matrix.a, first.matrix.b);
            let n = (dx * dx + dy * dy).sqrt().max(1e-6);
            (dx / n, dy / n)
        };
        let along = |p: (f32, f32)| p.0 * dir.0 + p.1 * dir.1;
        let across = |p: (f32, f32)| -p.0 * dir.1 + p.1 * dir.0;
        let line = across(first.origin);
        let height = (first.area.t - first.area.b).max(first.area.r - first.area.l).max(1.0);
        // The box's far edge along the line.
        let box_end = [(a.l, a.b), (a.l, a.t), (a.r, a.b), (a.r, a.t)].into_iter().map(along).fold(f32::MIN, f32::max);
        let mut after: Vec<(usize, f32)> = chars
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                !c.hit && (across(c.origin) - line).abs() < 0.3 * height && along(c.origin) >= box_end - 0.01
            })
            .map(|(i, c)| (i, along(c.origin)))
            .collect();
        after.sort_by(|x, y| x.1.total_cmp(&y.1));
        if after.is_empty() {
            continue;
        }
        // Stop at a gap wider than two line heights (another column).
        let mut run = vec![after[0]];
        for w in after.windows(2) {
            if w[1].1 - w[0].1 > 2.0 * height {
                break;
            }
            run.push(w[1]);
        }
        // The first visible glyph lands a fixed gap after the box (spaces
        // before it move along).
        let visible = |i: usize| char::from_u32(chars[i].unicode).is_none_or(|c| !c.is_whitespace());
        let Some(&(_, start)) = run.iter().find(|(i, _)| visible(*i)) else { continue };
        let space = 0.25 * height;
        let delta = box_end + space - start;
        *moves.last_mut().expect("pushed above") = Some(delta);
        for (i, _) in run {
            match out.iter_mut().find(|(j, _, _)| *j == i) {
                Some(e) if e.2 < box_end => *e = (i, delta, box_end),
                Some(_) => {}
                None => out.push((i, delta, box_end)),
            }
        }
    }
    out.into_iter().map(|(i, d, _)| (i, d)).collect()
}

unsafe fn edit_page(
    b: &dyn PdfiumLibraryBindings,
    doc: FPDF_DOCUMENT,
    page: &mut FPDF_PAGE,
    index: usize,
    boxes: &PageBoxes,
    (padding, move_text): (f32, bool),
    report: &mut Report,
) {
    let page_h = *page;
    let areas = unsafe { areas(b, page_h, boxes, padding) };
    if areas.is_empty() {
        return;
    }
    let objs = unsafe { objects(b, page_h) };
    let tp = unsafe { b.FPDFText_LoadPage(page_h) };
    let chars = if tp.is_null() { Vec::new() } else { unsafe { chars(b, tp, &areas) } };
    let mut moves = Vec::new();
    let moved = if move_text { shifts(&chars, &areas, &mut moves) } else { Vec::new() };
    while report.moves.len() <= index {
        report.moves.push(Vec::new());
    }
    report.moves[index] = moves;

    // Every text object on the page is rebuilt, not only those under a box:
    // PDFium writes the page's content again, and its writer drops text
    // state it doesn't model (character and word spacing, horizontal
    // scaling), which would move the text of untouched objects. One glyph per
    // object at its exact position keeps every glyph where it was.
    let mut rebuild: Vec<FPDF_PAGEOBJECT> = Vec::new();
    for c in &chars {
        if !rebuild.contains(&c.obj) {
            rebuild.push(c.obj);
        }
    }
    for t in &rebuild {
        let Some(o) = objs.iter().find(|o| o.handle == *t) else {
            report.problems.push((index, "a text object under a box was not found on the page".into()));
            continue;
        };
        let mine: Vec<(usize, &Char)> = chars.iter().enumerate().filter(|(_, c)| c.obj == *t).collect();
        if let Some((_, c)) = mine
            .iter()
            .find(|(_, c)| !c.hit && !c.mapped && !char::from_u32(c.unicode).is_some_and(char::is_whitespace))
        {
            report.problems.push((
                index,
                format!(
                    "a glyph without a Unicode mapping (U+{:04X}) shares a text object with redacted text",
                    c.unicode
                ),
            ));
            continue;
        }
        unsafe {
            let font = b.FPDFTextObj_GetFont(*t);
            let mut size = 0.0f32;
            b.FPDFTextObj_GetFontSize(*t, &mut size);
            let mode = b.FPDFTextObj_GetTextRenderMode(*t);
            let (mut fr, mut fg, mut fb, mut fa) = (0, 0, 0, 255);
            let has_fill = b.FPDFPageObj_GetFillColor(*t, &mut fr, &mut fg, &mut fb, &mut fa) != 0;
            let (mut sr, mut sg, mut sb, mut sa) = (0, 0, 0, 255);
            let has_stroke = b.FPDFPageObj_GetStrokeColor(*t, &mut sr, &mut sg, &mut sb, &mut sa) != 0;
            // The object's own matrix (without its position) gives the
            // glyph's shape: scale, skew, rotation, horizontal scaling.
            let mut om = FS_MATRIX { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
            b.FPDFPageObj_GetMatrix(*t, &mut om);
            let shape = Matrix { e: 0.0, f: 0.0, ..Matrix::from(&om) };
            // Glyphs inside a form object are placed in page space.
            let outer = match o.parent {
                Some(form) => objs.iter().find(|p| p.handle == form).map_or(Matrix::IDENTITY, |p| p.ctm),
                None => Matrix::IDENTITY,
            };
            let shape = shape.then(&Matrix { e: 0.0, f: 0.0, ..outer });
            let mut new_objs = Vec::new();
            for (i, c) in &mine {
                if c.hit {
                    report.glyphs_removed += 1;
                    continue;
                }
                let Some(ch) = char::from_u32(c.unicode) else { continue };
                let shift = moved.iter().find(|(j, _)| j == i).map(|(_, d)| *d);
                let n = b.FPDFPageObj_CreateTextObj(doc, font, size);
                if n.is_null() {
                    report.problems.push((index, "a text object could not be created".into()));
                    continue;
                }
                let mut wide: Vec<u16> = ch.encode_utf16(&mut [0; 2]).to_vec();
                wide.push(0);
                if b.FPDFText_SetText(n, wide.as_ptr() as FPDF_WIDESTRING) == 0 {
                    b.FPDFPageObj_Destroy(n);
                    report.problems.push((index, format!("U+{:04X} could not be encoded in its font", c.unicode)));
                    continue;
                }
                let (mut x, mut y) = c.origin;
                if let Some(d) = shift {
                    let (dx, dy) = (c.matrix.a, c.matrix.b);
                    let len = (dx * dx + dy * dy).sqrt().max(1e-6);
                    x += d * dx / len;
                    y += d * dy / len;
                    report.glyphs_moved += 1;
                }
                let m = FS_MATRIX { a: shape.a, b: shape.b, c: shape.c, d: shape.d, e: x, f: y };
                b.FPDFPageObj_SetMatrix(n, &m);
                b.FPDFTextObj_SetTextRenderMode(n, mode);
                if has_fill {
                    b.FPDFPageObj_SetFillColor(n, fr, fg, fb, fa);
                }
                if has_stroke {
                    b.FPDFPageObj_SetStrokeColor(n, sr, sg, sb, sa);
                }
                new_objs.push(n);
                report.glyphs_redrawn += 1;
            }
            // Same place in the drawing order as the object they replace
            // (for objects in a form: just after that form, which is
            // replaced by its contents below).
            let at = index_of(b, page_h, o.top).map(|k| k + usize::from(o.parent.is_some()));
            if o.parent.is_none() && !remove(b, page_h, o) {
                report.problems.push((index, "a text object under a box could not be removed".into()));
                for n in new_objs {
                    b.FPDFPageObj_Destroy(n);
                }
                continue;
            }
            report.text_objects_split += 1;
            let mut k = at.unwrap_or(usize::MAX);
            for n in new_objs {
                if k == usize::MAX {
                    b.FPDFPage_InsertObject(page_h, n);
                } else {
                    b.FPDFPage_InsertObjectAtIndex(page_h, n, k);
                    k += 1;
                }
            }
        }
    }
    if !tp.is_null() {
        unsafe { b.FPDFText_ClosePage(tp) };
    }

    // Form XObjects with text or under a box are replaced by their contents,
    // drawn on the page itself: PDFium can't write a form's stream again, so
    // removing something from a form would leave it in the file. Text was
    // rebuilt above; paths and images are copied (images with the pixels
    // under the boxes painted black).
    let forms: Vec<&Obj> = objs
        .iter()
        .filter(|f| f.parent.is_none() && f.kind == FPDF_PAGEOBJ_FORM as c_int)
        .filter(|f| {
            objs.iter().any(|d| {
                d.top == f.handle
                    && d.handle != f.handle
                    && (rebuild.contains(&d.handle)
                        || areas.iter().any(|a| a.overlap(&transformed_unit_square_bounds(b, d)) > 0.0))
            })
        })
        .collect();
    for f in &forms {
        let mut copies = Vec::new();
        let mut ok = true;
        for d in objs.iter().filter(|d| d.top == f.handle && d.handle != f.handle) {
            let kind = d.kind;
            if kind == FPDF_PAGEOBJ_TEXT as c_int || kind == FPDF_PAGEOBJ_FORM as c_int {
                continue;
            }
            let bounds = transformed_unit_square_bounds(b, d);
            if kind == FPDF_PAGEOBJ_PATH as c_int {
                if areas.iter().any(|a| a.contains(&bounds, 1.0)) {
                    report.paths_removed += 1;
                    continue;
                }
                match unsafe { copy_path(b, d) } {
                    Some(n) => copies.push(n),
                    None => ok = false,
                }
            } else if kind == FPDF_PAGEOBJ_IMAGE as c_int {
                match unsafe { copy_image(b, doc, page, d, &areas) } {
                    Some((n, blanked)) => {
                        report.images_blanked += usize::from(blanked);
                        copies.push(n);
                    }
                    None => ok = false,
                }
            } else {
                ok = false;
            }
        }
        if !ok {
            report.problems.push((index, "a form XObject holds content that can't be copied out of it".into()));
        }
        unsafe {
            let at = index_of(b, page_h, f.handle);
            if !remove(b, page_h, f) {
                report.problems.push((index, "a form XObject could not be removed".into()));
            }
            let mut k = at.unwrap_or(usize::MAX);
            for n in copies {
                if k == usize::MAX {
                    b.FPDFPage_InsertObject(page_h, n);
                } else {
                    b.FPDFPage_InsertObjectAtIndex(page_h, n, k);
                    k += 1;
                }
            }
        }
    }

    // Images, paths and shadings under a box.
    for o in &objs {
        if rebuild.contains(&o.handle)
            || o.parent.is_some()
            || o.kind == FPDF_PAGEOBJ_TEXT as c_int
            || o.kind == FPDF_PAGEOBJ_FORM as c_int
        {
            continue;
        }
        let bounds = transformed_unit_square_bounds(b, o);
        if !areas.iter().any(|a| a.overlap(&bounds) > 0.0) {
            continue;
        }
        if o.kind == FPDF_PAGEOBJ_IMAGE as c_int {
            if unsafe { blank_image(b, page, o, &areas) } {
                report.images_blanked += 1;
            } else {
                report.problems.push((index, "an image under a box could not be edited".into()));
            }
        } else if areas.iter().any(|a| a.contains(&bounds, 1.0)) {
            if unsafe { remove(b, page_h, o) } {
                report.paths_removed += 1;
            } else {
                report.problems.push((index, "a path under a box could not be removed".into()));
            }
        } else {
            report.paths_partly_covered += 1;
        }
    }

    // The boxes, on top.
    for a in &areas {
        unsafe {
            let r = b.FPDFPageObj_CreateNewRect(a.l, a.b, a.r - a.l, a.t - a.b);
            b.FPDFPageObj_SetFillColor(r, 0, 0, 0, 255);
            b.FPDFPath_SetDrawMode(r, FILLMODE_WINDING, 0);
            b.FPDFPage_InsertObject(page_h, r);
        }
    }
}

/// A copy of path `o` (from inside a form) for the page: same segments,
/// colours, line width, cap and join, placed with its full matrix.
unsafe fn copy_path(b: &dyn PdfiumLibraryBindings, o: &Obj) -> Option<FPDF_PAGEOBJECT> {
    const LINETO: c_int = 0;
    const BEZIERTO: c_int = 1;
    const MOVETO: c_int = 2;
    unsafe {
        let n = b.FPDFPath_CountSegments(o.handle);
        if n <= 0 {
            return None;
        }
        let point = |i: c_int| {
            let seg = b.FPDFPath_GetPathSegment(o.handle, i);
            let (mut x, mut y) = (0.0f32, 0.0f32);
            b.FPDFPathSegment_GetPoint(seg, &mut x, &mut y);
            (seg, x, y)
        };
        let (_, x0, y0) = point(0);
        let p = b.FPDFPageObj_CreateNewPath(x0, y0);
        let mut i = 1;
        while i < n {
            let (seg, x, y) = point(i);
            match b.FPDFPathSegment_GetType(seg) {
                LINETO => {
                    b.FPDFPath_LineTo(p, x, y);
                }
                MOVETO => {
                    b.FPDFPath_MoveTo(p, x, y);
                }
                BEZIERTO if i + 2 < n => {
                    let (_, x2, y2) = point(i + 1);
                    let (_, x3, y3) = point(i + 2);
                    b.FPDFPath_BezierTo(p, x, y, x2, y2, x3, y3);
                    i += 2;
                }
                _ => {
                    b.FPDFPageObj_Destroy(p);
                    return None;
                }
            }
            let (last, _, _) = point(i);
            if b.FPDFPathSegment_GetClose(last) != 0 {
                b.FPDFPath_Close(p);
            }
            i += 1;
        }
        let (mut fill, mut stroke) = (0, 0);
        b.FPDFPath_GetDrawMode(o.handle, &mut fill, &mut stroke);
        b.FPDFPath_SetDrawMode(p, fill, stroke);
        let (mut r, mut g, mut bl, mut a) = (0, 0, 0, 255);
        if b.FPDFPageObj_GetFillColor(o.handle, &mut r, &mut g, &mut bl, &mut a) != 0 {
            b.FPDFPageObj_SetFillColor(p, r, g, bl, a);
        }
        if b.FPDFPageObj_GetStrokeColor(o.handle, &mut r, &mut g, &mut bl, &mut a) != 0 {
            b.FPDFPageObj_SetStrokeColor(p, r, g, bl, a);
        }
        let mut w = 1.0f32;
        if b.FPDFPageObj_GetStrokeWidth(o.handle, &mut w) != 0 {
            b.FPDFPageObj_SetStrokeWidth(p, w);
        }
        b.FPDFPageObj_SetLineCap(p, b.FPDFPageObj_GetLineCap(o.handle));
        b.FPDFPageObj_SetLineJoin(p, b.FPDFPageObj_GetLineJoin(o.handle));
        let m = o.ctm;
        b.FPDFPageObj_SetMatrix(p, &FS_MATRIX { a: m.a, b: m.b, c: m.c, d: m.d, e: m.e, f: m.f });
        Some(p)
    }
}

/// A copy of image `o` (from inside a form) for the page, with the pixels
/// under the boxes painted black; and whether any were.
unsafe fn copy_image(
    b: &dyn PdfiumLibraryBindings,
    doc: FPDF_DOCUMENT,
    page: &mut FPDF_PAGE,
    o: &Obj,
    areas: &[Area],
) -> Option<(FPDF_PAGEOBJECT, bool)> {
    unsafe {
        let n = b.FPDFPageObj_NewImageObj(doc);
        let bounds = transformed_unit_square_bounds(b, o);
        let under = areas.iter().any(|a| a.overlap(&bounds) > 0.0);
        let bmp = b.FPDFImageObj_GetBitmap(o.handle);
        if n.is_null() || bmp.is_null() {
            return None;
        }
        if under {
            blank_bitmap(b, bmp, o, areas);
        }
        let ok = b.FPDFImageObj_SetBitmap(page, 1, n, bmp) != 0;
        b.FPDFBitmap_Destroy(bmp);
        if !ok {
            b.FPDFPageObj_Destroy(n);
            return None;
        }
        let m = o.ctm;
        b.FPDFPageObj_SetMatrix(n, &FS_MATRIX { a: m.a, b: m.b, c: m.c, d: m.d, e: m.e, f: m.f });
        Some((n, under))
    }
}

/// Page-space bounds of an object. Images map the unit square through their
/// matrix; other objects report their own bounds (in their parent's space).
fn transformed_unit_square_bounds(b: &dyn PdfiumLibraryBindings, o: &Obj) -> Area {
    if o.kind == FPDF_PAGEOBJ_IMAGE as c_int {
        let pts = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(x, y)| o.ctm.apply(x, y));
        return bounds_of(&pts);
    }
    let (mut l, mut bt, mut r, mut t) = (0.0, 0.0, 0.0, 0.0);
    unsafe { b.FPDFPageObj_GetBounds(o.handle, &mut l, &mut bt, &mut r, &mut t) };
    // Bounds are in the space the object is drawn in: map them through the
    // form's matrix when the object sits in a form.
    let own = {
        let mut m = FS_MATRIX { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };
        unsafe { b.FPDFPageObj_GetMatrix(o.handle, &mut m) };
        Matrix::from(&m)
    };
    let outer = invert(&own).map_or(Matrix::IDENTITY, |inv| inv.then(&o.ctm));
    let pts = [(l, bt), (r, bt), (l, t), (r, t)].map(|(x, y)| outer.apply(x, y));
    bounds_of(&pts)
}

fn bounds_of(pts: &[(f32, f32)]) -> Area {
    let l = pts.iter().map(|p| p.0).fold(f32::MAX, f32::min);
    let r = pts.iter().map(|p| p.0).fold(f32::MIN, f32::max);
    let b = pts.iter().map(|p| p.1).fold(f32::MAX, f32::min);
    let t = pts.iter().map(|p| p.1).fold(f32::MIN, f32::max);
    Area { l, b, r, t }
}

fn invert(m: &Matrix) -> Option<Matrix> {
    let det = m.a * m.d - m.b * m.c;
    if det.abs() < 1e-9 {
        return None;
    }
    let (a, b, c, d) = (m.d / det, -m.b / det, -m.c / det, m.a / det);
    Some(Matrix { a, b, c, d, e: -(m.e * a + m.f * c), f: -(m.e * b + m.f * d) })
}

/// Paints the image's pixels under the boxes black and stores it again.
unsafe fn blank_image(b: &dyn PdfiumLibraryBindings, page: &mut FPDF_PAGE, o: &Obj, areas: &[Area]) -> bool {
    unsafe {
        let bmp = b.FPDFImageObj_GetBitmap(o.handle);
        if bmp.is_null() || !blank_bitmap(b, bmp, o, areas) {
            if !bmp.is_null() {
                b.FPDFBitmap_Destroy(bmp);
            }
            return false;
        }
        let ok = b.FPDFImageObj_SetBitmap(page, 1, o.handle, bmp) != 0;
        b.FPDFBitmap_Destroy(bmp);
        ok
    }
}

/// Paints the pixels of `bmp` (the decoded image of `o`) that fall under a
/// box black.
unsafe fn blank_bitmap(b: &dyn PdfiumLibraryBindings, bmp: FPDF_BITMAP, o: &Obj, areas: &[Area]) -> bool {
    unsafe {
        let (w, h) = (b.FPDFBitmap_GetWidth(bmp), b.FPDFBitmap_GetHeight(bmp));
        let stride = b.FPDFBitmap_GetStride(bmp) as usize;
        let bpp = match b.FPDFBitmap_GetFormat(bmp) {
            BITMAP_GRAY => 1,
            BITMAP_BGR => 3,
            _ => 4,
        };
        let buf = b.FPDFBitmap_GetBuffer(bmp) as *mut u8;
        if buf.is_null() || w <= 0 || h <= 0 {
            return false;
        }
        let data = std::slice::from_raw_parts_mut(buf, stride * h as usize);
        for y in 0..h as usize {
            for x in 0..w as usize {
                // Row 0 is the top of the image: v = 1 in image space.
                let (u, v) = ((x as f32 + 0.5) / w as f32, 1.0 - (y as f32 + 0.5) / h as f32);
                let (px, py) = o.ctm.apply(u, v);
                if areas.iter().any(|a| a.contains_point(px, py)) {
                    let p = &mut data[y * stride + x * bpp..y * stride + x * bpp + bpp];
                    p.fill(0);
                    if bpp == 4 {
                        p[3] = 255;
                    }
                }
            }
        }
        true
    }
}

/// PDFium gives every new document an info dictionary (creator, producer,
/// date). Blanks it and its reference in the trailer with spaces, which
/// keeps every byte offset (and so the cross-reference table) valid.
fn strip_info(pdf: &mut [u8]) {
    fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
        hay.get(from..)?.windows(needle.len()).position(|w| w == needle).map(|i| i + from)
    }
    let Some(trailer) = pdf.windows(7).rposition(|w| w == b"trailer") else { return };
    let Some(at) = find(pdf, b"/Info", trailer) else { return };
    // "/Info N G R"
    let rest = &pdf[at + 5..];
    let text: String = rest.iter().take(32).map(|&c| c as char).collect();
    let mut parts = text.split_whitespace();
    let (Some(num), Some(_gen), Some(r)) = (parts.next(), parts.next(), parts.next()) else { return };
    if !r.starts_with('R') || num.parse::<u32>().is_err() {
        return;
    }
    let Some(end) = find(pdf, b"R", at + 5) else { return };
    pdf[at..=end].fill(b' ');
    let Some(obj) = find(
        pdf,
        format!(
            "
{num} 0 obj"
        )
        .as_bytes(),
        0,
    ) else {
        return;
    };
    let (Some(open), Some(close)) = (find(pdf, b"<<", obj), find(pdf, b">>", obj)) else { return };
    if open < close {
        pdf[open + 2..close].fill(b' ');
    }
}

/// Saves `doc` in full (no incremental update) to a zeroizing buffer.
unsafe fn save(b: &dyn PdfiumLibraryBindings, doc: FPDF_DOCUMENT) -> Result<Zeroizing<Vec<u8>>, FlattenError> {
    #[repr(C)]
    struct Writer {
        base: FPDF_FILEWRITE,
        out: Zeroizing<Vec<u8>>,
    }
    unsafe extern "C" fn write_block(this: *mut FPDF_FILEWRITE, data: *const c_void, size: c_ulong) -> c_int {
        // SAFETY: `this` is the `base` field of a live `Writer` (repr(C),
        // first field), and PDFium passes `size` readable bytes at `data`.
        unsafe {
            let w = &mut *(this as *mut Writer);
            w.out.extend_from_slice(std::slice::from_raw_parts(data as *const u8, size as usize));
        }
        1
    }
    let mut w =
        Writer { base: FPDF_FILEWRITE { version: 1, WriteBlock: Some(write_block) }, out: Zeroizing::new(Vec::new()) };
    if unsafe { b.FPDF_SaveAsCopy(doc, &mut w.base, NO_INCREMENTAL) } == 0 {
        return Err(FlattenError::Encode("PDFium could not save the edited file".into()));
    }
    Ok(std::mem::take(&mut w.out))
}
