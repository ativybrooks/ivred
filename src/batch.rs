//! Batch mode for the test harness (cargo feature `harness`, never in
//! release builds of the app): `ivred --batch <in_dir> <out_dir>`.
//!
//! Redacts every supported file in `in_dir` (not recursive) with default
//! settings (or those of [`Settings`]), writes the outputs to `out_dir`, plus `report.json` and
//! `report.html`. The reports hold locations, categories and counts, never
//! matched text. Files ending in `.truth.json` (ground truth written by
//! `tools/gen_synth.py`) are skipped.

use crate::analyse;
use crate::detect::{Confidence, Registry};
use crate::document::{Document, OcrState, PageState, UNREAD_RULE, burned_box};
use crate::export::{self, Format};
use crate::flatten;
use crate::raster::{self, PixelRect};
use crate::text_io::{self, FileKind};
use crate::verify;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// Same default as the app.
const PADDING: f32 = 3.0;

/// Export settings (the app's defaults unless given on the command line).
#[derive(Clone, Debug)]
pub struct Settings {
    pub flatten: flatten::Options,
    pub hide_length: bool,
    /// Pages OCR'd at once by a PDF's verification. Files already run in
    /// parallel, so 1 by default; the app uses [`verify::ocr_threads`].
    pub verify_threads: usize,
    /// Files processed at once (`--jobs N`); default: one per logical CPU,
    /// at most 8. Each holds its own page images and OCR engine.
    pub jobs: Option<usize>,
    /// "My info" values to detect, read from a file of `label<TAB>value`
    /// lines (`--myinfo FILE`; the harness writes fake ones).
    pub my_info: Vec<(String, String)>,
    /// Export PDFs with the "keep text" spike ([`crate::keep_text`]) instead
    /// of flattening, and measure it (`--keep-text`).
    pub keep_text: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            flatten: flatten::Options::default(),
            hide_length: false,
            verify_threads: 1,
            jobs: None,
            my_info: Vec::new(),
            keep_text: false,
        }
    }
}

impl Settings {
    /// `--dpi N`, `--jpeg` or `--lossless` (default: smaller per page), `--hide-length`,
    /// `--verify-threads N`, `--jobs N`, `--myinfo FILE`.
    pub fn from_args(args: &[String]) -> Result<Self, String> {
        let mut s = Self::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--dpi" => {
                    let n = it.next().and_then(|v| v.parse().ok()).filter(|n| flatten::DPIS.contains(n));
                    s.flatten.dpi = n.ok_or(format!("--dpi takes one of {:?}", flatten::DPIS))?;
                }
                "--lossless" => s.flatten.images = flatten::PageImages::Lossless,
                "--jpeg" => s.flatten.images = flatten::PageImages::Jpeg,
                "--hide-length" => s.hide_length = true,
                "--keep-text" => s.keep_text = true,
                "--myinfo" => {
                    let path = it.next().ok_or("--myinfo takes a file")?;
                    let text = std::fs::read_to_string(path).map_err(|e| format!("Cannot read {path}: {e}"))?;
                    s.my_info = text
                        .lines()
                        .filter_map(|l| l.split_once('\t'))
                        .map(|(label, value)| (label.to_string(), value.to_string()))
                        .collect();
                }
                "--jobs" => {
                    let n = it.next().and_then(|v| v.parse().ok()).filter(|n| (1..=64).contains(n));
                    s.jobs = Some(n.ok_or("--jobs takes a number from 1 to 64")?);
                }
                "--verify-threads" => {
                    let n = it.next().and_then(|v| v.parse().ok()).filter(|n| (1..=64).contains(n));
                    s.verify_threads = n.ok_or("--verify-threads takes a number from 1 to 64")?;
                }
                other => return Err(format!("unknown option {other}")),
            }
        }
        Ok(s)
    }
}

struct FileReport {
    file: String,
    kind: &'static str,
    error: Option<String>,
    millis: u128,
    language: String,
    /// JSON objects, one per detection.
    detections: Vec<String>,
    counts: BTreeMap<String, usize>,
    low_confidence: usize,
    unread: usize,
    /// PDFs: `[[width, height], ...]` of each page image in pixels at
    /// `analyse::ANALYSIS_DPI`, and how many pages could not be read.
    pages: Vec<(u32, u32)>,
    page_errors: usize,
    /// PDFs: size of the exported file and the time the export took.
    output_bytes: usize,
    export_millis: u128,
    /// Verification re-scan of the output: ticked values still readable
    /// (the output is then not written), its time, and whether OCR ran.
    still_readable: usize,
    verify_millis: u128,
    verify_ocr: bool,
    /// `--keep-text`: what the export did and the checks of its output, as
    /// a JSON object.
    keep_text: Option<String>,
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Records a verification; true when the output may be written.
fn checked(rep: &mut FileReport, report: &verify::Report, started: Instant) -> bool {
    rep.still_readable = report.findings.len();
    rep.verify_millis = started.elapsed().as_millis();
    rep.verify_ocr = report.ocr_checked;
    report.findings.is_empty()
}

fn process(path: &Path, out_dir: &Path, registry: &Registry, settings: &Settings) -> FileReport {
    let file = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let start = Instant::now();
    let mut rep = FileReport {
        file: file.clone(),
        kind: "text",
        error: None,
        millis: 0,
        language: String::new(),
        detections: Vec::new(),
        counts: BTreeMap::new(),
        low_confidence: 0,
        unread: 0,
        pages: Vec::new(),
        page_errors: 0,
        output_bytes: 0,
        export_millis: 0,
        still_readable: 0,
        verify_millis: 0,
        verify_ocr: false,
        keep_text: None,
    };
    let result = (|| -> Result<Document, String> {
        match text_io::kind_of(path) {
            Some(FileKind::Text) => {
                let text = text_io::decode_text(&text_io::read_file(path, text_io::MAX_TEXT_BYTES)?)?;
                let doc = Document::from_text(file.clone(), text, registry, |_| true);
                let out = doc.redacted_text().unwrap_or_default();
                let t = Instant::now();
                let report =
                    verify::Report { findings: verify::check_text(&out, &verify::needles(&doc)), ocr_checked: true };
                if checked(&mut rep, &report, t) {
                    let name = export::suggested_name(&file, Format::Txt);
                    let name = Path::new(&name).with_extension(path.extension().unwrap_or_default());
                    std::fs::write(out_dir.join(name), out.as_bytes()).map_err(|e| e.to_string())?;
                }
                Ok(doc)
            }
            Some(FileKind::Image) => {
                rep.kind = "image";
                let bytes = text_io::read_file(path, raster::MAX_IMAGE_BYTES)?;
                let image = raster::decode_image(&bytes)?;
                let ocr = crate::platform::ocr(&image);
                let mut doc = Document::from_image(file.clone(), image, Vec::new());
                doc.set_ocr_result(ocr, registry, |_| true);
                match &doc.image().expect("image document").ocr {
                    OcrState::Done { language, .. } => rep.language = language.clone(),
                    OcrState::Failed(e) => return Err(format!("OCR failed: {e}")),
                    OcrState::Running => {}
                }
                let format = Format::from_name(&file).unwrap_or(Format::Png);
                let img = doc.image().expect("image document");
                let burned = export::burn_boxes(&img.image, &doc.redaction_boxes(settings.hide_length), PADDING);
                let encoded = export::encode_image(&burned, format)?;
                let t = Instant::now();
                let written = raster::decode_image(&encoded)?;
                let report = verify::check_image(&written, &verify::needles(&doc), crate::platform::ocr)
                    .map_err(|e| e.to_string())?;
                if checked(&mut rep, &report, t) {
                    std::fs::write(out_dir.join(export::suggested_name(&file, format)), &*encoded)
                        .map_err(|e| e.to_string())?;
                }
                Ok(doc)
            }
            Some(FileKind::Pdf) => {
                rep.kind = "pdf";
                let bytes = text_io::read_file(path, crate::pdf::MAX_PDF_BYTES)?;
                let pages = crate::pdf::page_count(&bytes).map_err(|e| e.to_string())?;
                // Each page is stored as it arrives, like the app does, so
                // only one page image is held at a time.
                let mut doc = Document::from_pdf(file.clone(), bytes.clone(), pages);
                analyse::pdf_pages(&bytes, |i, r| {
                    doc.set_page_scan(i, r, registry, |_| true);
                    true
                })
                .map_err(|e| e.to_string())?;
                drop(bytes);
                for p in &doc.pdf().expect("pdf document").pages {
                    rep.pages.push(p.size.unwrap_or((0, 0)));
                    match &p.state {
                        PageState::Done { ocr: OcrState::Done { language, .. }, .. } if rep.language.is_empty() => {
                            rep.language = language.clone();
                        }
                        PageState::Failed(_) => rep.page_errors += 1,
                        _ => {}
                    }
                }
                // Like the app: no export while a page couldn't be read.
                if rep.page_errors == 0 {
                    let export_start = Instant::now();
                    let body = doc.pdf().expect("pdf document");
                    let boxes: Vec<flatten::PageBoxes> = (0..pages)
                        .map(|i| flatten::PageBoxes {
                            boxes: doc.redaction_boxes_on(i, settings.hide_length),
                            size: body.pages[i].size.unwrap_or((1, 1)),
                        })
                        .collect();
                    let out = if settings.keep_text {
                        let (out, kt) = crate::keep_text::keep_text(&body.bytes, &boxes, PADDING, true)
                            .map_err(|e| e.to_string())?;
                        let (plain, _) = crate::keep_text::keep_text(&body.bytes, &boxes, PADDING, false)
                            .map_err(|e| e.to_string())?;
                        rep.keep_text = Some(keep_text_checks(&body.bytes, &out, &plain, &boxes, &kt)?);
                        out
                    } else {
                        flatten::flatten(&body.bytes, &boxes, PADDING, settings.flatten, |_| ())
                            .map_err(|e| e.to_string())?
                    };
                    rep.output_bytes = out.len();
                    rep.export_millis = export_start.elapsed().as_millis();
                    let t = Instant::now();
                    let (needles, passes) = (verify::needles(&doc), doc.check_passes());
                    let threads = settings.verify_threads;
                    let report = verify::check_pdf(&out, &needles, &passes, threads, crate::platform::ocr_with, |_| ())
                        .map_err(|e| e.to_string())?;
                    if checked(&mut rep, &report, t) {
                        std::fs::write(out_dir.join(export::suggested_name(&file, Format::Pdf)), &*out)
                            .map_err(|e| e.to_string())?;
                    }
                }
                Ok(doc)
            }
            None => Err("unsupported file type".into()),
        }
    })();
    rep.millis = start.elapsed().as_millis();

    let doc = match result {
        Ok(d) => d,
        Err(e) => {
            rep.error = Some(e);
            return rep;
        }
    };
    let image_size = doc.image().map(|b| (b.image.width, b.image.height));
    for item in &doc.items {
        let size = if doc.pdf().is_some() { rep.pages.get(item.page).copied() } else { image_size };
        *rep.counts.entry(item.m.rule_id.to_string()).or_default() += 1;
        if item.m.rule_id == UNREAD_RULE {
            rep.unread += 1;
        } else if item.m.confidence == Confidence::Low {
            rep.low_confidence += 1;
        }
        let conf = if item.m.confidence == Confidence::High { "high" } else { "low" };
        let location = match size {
            // The area that is (or would be, if checked) burned in.
            Some((w, h)) => {
                let ctx = doc.length_context(item.page, settings.hide_length);
                let boxes: Vec<String> = item
                    .boxes
                    .iter()
                    .map(|b| {
                        let b = burned_box(item, *b, ctx.as_ref());
                        let (x0, y0, x1, y1) = b.padded_pixels(PADDING, w, h);
                        format!("[{x0},{y0},{},{}]", x1 - x0, y1 - y0)
                    })
                    .collect();
                format!("\"boxes\":[{}]", boxes.join(","))
            }
            None => format!("\"range\":[{},{}]", item.m.range.start, item.m.range.end),
        };
        // A copy of another detection: its index, and whether the two read
        // the same after folding (no text is written).
        let copy = item.copy_of.map_or(String::new(), |src| {
            let same = crate::fold::normalize(doc.matched_str(item)).0
                == crate::fold::normalize(doc.matched_str(&doc.items[src])).0;
            format!(",\"copy_of\":{src},\"copy_exact\":{same}")
        });
        rep.detections.push(format!(
            "{{\"rule\":{},\"kind\":{},\"confidence\":\"{conf}\",\"checked\":{},\"page\":{},{location}{copy}}}",
            json_str(item.m.rule_id),
            json_str(item.m.kind),
            item.checked,
            item.page
        ));
    }
    rep
}

/// Checks of a "keep text" export, per page, as a JSON object:
///
/// - `diff_px`: pixels outside the boxes that differ (any channel by more
///   than 64) between the original with the boxes burned in and the export
///   without moved text (`plain`): content lost, moved or exposed;
/// - `words`/`missing_words`: words of the original's text layer clear of
///   every box, and those no longer in the export's text (not selectable);
/// - `after_box`/`exact_plain`/`exact_moved`: boxes with text after them
///   on the line, and how often that text sits at exactly its original
///   position without and with moving (an exact position gives away the
///   exact width of what was removed).
fn keep_text_checks(
    original: &[u8],
    out: &[u8],
    plain: &[u8],
    boxes: &[flatten::PageBoxes],
    kt: &crate::keep_text::Report,
) -> Result<String, String> {
    use crate::pdf::PageScan;
    let scans = |b: &[u8]| -> Result<Vec<PageScan>, String> {
        let mut v = Vec::new();
        crate::pdf::scan_pages(b, analyse::ANALYSIS_DPI, |_, s| {
            v.push(s);
            true
        })
        .map_err(|e| e.to_string())?;
        v.into_iter().collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    };
    let (orig, moved, plain) = (scans(original)?, scans(out)?, scans(plain)?);
    let mut pages = Vec::new();
    let (mut t_diff, mut t_words, mut t_missing, mut t_after, mut t_exact_plain, mut t_exact_moved) =
        (0, 0, 0, 0, 0, 0);
    let (mut t_by_chance, mut t_far) = (0, 0);
    for (i, o) in orig.iter().enumerate() {
        let (Some(m), Some(p), Some(bx)) = (moved.get(i), plain.get(i), boxes.get(i)) else {
            return Err(format!("page {} missing from the export", i + 1));
        };
        let padded: Vec<PixelRect> = bx
            .boxes
            .iter()
            .map(|r| {
                let (x0, y0, x1, y1) = r.padded_pixels(PADDING, bx.size.0, bx.size.1);
                PixelRect::new(x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32)
            })
            .collect();
        // Render difference outside the boxes (1 px margin for antialiasing).
        let burned = export::burn_boxes(&o.image, &bx.boxes, PADDING);
        let (w, h) = (burned.width.min(p.image.width), burned.height.min(p.image.height));
        let (mut diff, mut far) = (0usize, 0usize);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                if padded
                    .iter()
                    .any(|r| fx > r.x - 1.0 && fx < r.right() + 1.0 && fy > r.y - 1.0 && fy < r.bottom() + 1.0)
                {
                    continue;
                }
                let a = ((y * burned.width + x) * 4) as usize;
                let c = ((y * p.image.width + x) * 4) as usize;
                if (0..3).any(|k| burned.pixels[a + k].abs_diff(p.image.pixels[c + k]) > 64) {
                    diff += 1;
                    // More than 4 px from every box: not a glyph partly under
                    // a box that was removed whole.
                    if !padded
                        .iter()
                        .any(|r| fx > r.x - 4.0 && fx < r.right() + 4.0 && fy > r.y - 4.0 && fy < r.bottom() + 4.0)
                    {
                        far += 1;
                    }
                }
            }
        }
        // Words clear of every box must still be in the text.
        let hit = |r: &PixelRect| {
            padded.iter().any(|b| r.x < b.right() && b.x < r.right() && r.y < b.bottom() && b.y < r.bottom())
        };
        let compact = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        let out_text = compact(&m.text);
        let (mut words, mut missing) = (0, 0);
        let mut start = 0;
        for word in o.text.split(char::is_whitespace) {
            let range = start..start + word.len();
            start += word.len() + o.text[start + word.len()..].chars().next().map_or(0, char::len_utf8);
            let rects: Vec<&PixelRect> =
                o.chars.iter().filter(|(off, _)| range.contains(off)).map(|(_, r)| r).collect();
            if word.is_empty() || rects.is_empty() || rects.iter().any(|r| hit(r)) {
                continue;
            }
            words += 1;
            if !out_text.contains(&compact(word)) {
                missing += 1;
            }
        }
        // The first visible character after each box in reading order (text
        // order, same line), and whether the export still has a character at
        // exactly that spot: works at any page rotation.
        let first_after = |b: &PixelRect| -> Option<(usize, PixelRect)> {
            let last = o
                .chars
                .iter()
                .filter(|(_, r)| {
                    let ov = |a: &PixelRect| {
                        (a.right().min(b.right()) - a.x.max(b.x)).max(0.0)
                            * (a.bottom().min(b.bottom()) - a.y.max(b.y)).max(0.0)
                    };
                    ov(r) > 0.5 * r.w * r.h
                })
                .map(|(off, _)| *off)
                .max()?;
            let rest = &o.text[last..];
            let line_end = rest.find(|c: char| c.is_control()).map_or(o.text.len(), |i| last + i);
            o.chars
                .iter()
                .filter(|(off, r)| *off > last && *off < line_end && !hit(r))
                .map(|(off, r)| (*off, *r))
                .next()
        };
        // The same character at exactly that spot (a monospaced line moved
        // by whole characters puts another letter there).
        let same = |s: &PageScan, (off, r): (usize, PixelRect)| {
            let want = o.text[off..].chars().next();
            s.chars.iter().any(|(co, c)| {
                (c.x - r.x).abs() < 0.05
                    && (c.y - r.y).abs() < 0.05
                    && (c.w - r.w).abs() < 0.05
                    && s.text[*co..].chars().next() == want
            })
        };
        let (mut after, mut exact_plain, mut exact_moved, mut by_chance) = (0, 0, 0, 0);
        let mut exact_where: Vec<String> = Vec::new();
        let moves = kt.moves.get(i).cloned().unwrap_or_default();
        for (k, b) in padded.iter().enumerate() {
            let Some(found) = first_after(b) else { continue };
            after += 1;
            exact_plain += usize::from(same(p, found));
            // Already a fixed gap after the box in the original: the move
            // was too small to see, and the position still says nothing
            // the box doesn't.
            let tiny = moves.get(k).copied().flatten().is_some_and(|d| d.abs() * analyse::ANALYSIS_DPI / 72.0 < 0.5);
            if same(m, found) && tiny {
                by_chance += 1;
            } else if same(m, found) {
                exact_moved += 1;
                exact_where.push(format!("[{:.0},{:.0},{:.0},{:.0}]", b.x, b.y, b.w, b.h));
            }
        }
        pages.push(format!(
            "{{\"diff_px\":{diff},\"diff_far_px\":{far},\"words\":{words},\"missing_words\":{missing},\"after_box\":{after},             \"exact_plain\":{exact_plain},\"exact_moved\":{exact_moved},\"by_chance\":{by_chance},\"exact_where\":[{}]}}",
            exact_where.join(",")
        ));
        t_diff += diff;
        t_far += far;
        t_words += words;
        t_missing += missing;
        t_after += after;
        t_exact_plain += exact_plain;
        t_exact_moved += exact_moved;
        t_by_chance += by_chance;
    }
    let problems: Vec<String> =
        kt.problems.iter().map(|(p, why)| format!("{{\"page\":{p},\"why\":{}}}", json_str(why))).collect();
    Ok(format!(
        "{{\"diff_px\":{t_diff},\"diff_far_px\":{t_far},\"words\":{t_words},\"missing_words\":{t_missing},\"after_box\":{t_after},         \"exact_plain\":{t_exact_plain},\"exact_moved\":{t_exact_moved},\"by_chance\":{t_by_chance},\"text_objects_split\":{},         \"glyphs_redrawn\":{},\"glyphs_removed\":{},\"glyphs_moved\":{},\"images_blanked\":{},         \"paths_removed\":{},\"paths_partly_covered\":{},\"problems\":[{}],\"pages\":[{}]}}",
        kt.text_objects_split,
        kt.glyphs_redrawn,
        kt.glyphs_removed,
        kt.glyphs_moved,
        kt.images_blanked,
        kt.paths_removed,
        kt.paths_partly_covered,
        problems.join(","),
        pages.join(",")
    ))
}

fn write_reports(out_dir: &Path, reports: &[FileReport]) -> Result<(), String> {
    let mut totals: BTreeMap<&str, usize> = BTreeMap::new();
    for r in reports {
        for (k, v) in &r.counts {
            *totals.entry(k).or_default() += v;
        }
    }
    let low: usize = reports.iter().map(|r| r.low_confidence).sum();
    let unread: usize = reports.iter().map(|r| r.unread).sum();
    let errors = reports.iter().filter(|r| r.error.is_some()).count();

    // report.json
    let mut j = String::from("{\n\"files\":[\n");
    for (i, r) in reports.iter().enumerate() {
        let counts: Vec<String> = r.counts.iter().map(|(k, v)| format!("{}:{v}", json_str(k))).collect();
        let _ = writeln!(
            j,
            "{{\"file\":{},\"kind\":\"{}\",\"error\":{},\"millis\":{},\"language\":{},\"counts\":{{{}}},\
             \"low_confidence\":{},\"unread\":{},\"dpi\":{},\"pages\":[{}],\"page_errors\":{},\
             \"output_bytes\":{},\"export_millis\":{},\"still_readable\":{},\"verify_millis\":{},\
             \"verify_ocr\":{},\"keep_text\":{},\"detections\":[{}]}}{}",
            json_str(&r.file),
            r.kind,
            r.error.as_deref().map_or("null".into(), json_str),
            r.millis,
            json_str(&r.language),
            counts.join(","),
            r.low_confidence,
            r.unread,
            analyse::ANALYSIS_DPI,
            r.pages.iter().map(|(w, h)| format!("[{w},{h}]")).collect::<Vec<_>>().join(","),
            r.page_errors,
            r.output_bytes,
            r.export_millis,
            r.still_readable,
            r.verify_millis,
            r.verify_ocr,
            r.keep_text.as_deref().unwrap_or("null"),
            r.detections.join(","),
            if i + 1 < reports.len() { "," } else { "" }
        );
    }
    let totals_json: Vec<String> = totals.iter().map(|(k, v)| format!("{}:{v}", json_str(k))).collect();
    let _ = write!(
        j,
        "],\n\"totals\":{{\"files\":{},\"errors\":{errors},\"counts\":{{{}}},\"low_confidence\":{low},\"unread\":{unread}}}\n}}\n",
        reports.len(),
        totals_json.join(",")
    );
    std::fs::write(out_dir.join("report.json"), j).map_err(|e| e.to_string())?;

    // report.html
    let mut h = String::from(
        "<!doctype html><meta charset=utf-8><title>ivred batch report</title>\
         <style>body{font:14px system-ui;margin:2em}table{border-collapse:collapse}\
         td,th{border:1px solid #ccc;padding:3px 8px;text-align:left}.err{color:#b00}</style>\
         <h1>ivred batch report</h1>",
    );
    let _ = write!(
        h,
        "<p>{} files, {errors} errors, {low} low-confidence matches, {unread} unread areas.</p><h2>Matches per category</h2><table><tr><th>Category<th>Matches",
        reports.len()
    );
    for (k, v) in &totals {
        let _ = write!(h, "<tr><td>{}<td>{v}", html_escape(k));
    }
    h.push_str("</table><h2>Files</h2><table><tr><th>File<th>Kind<th>ms<th>Matches<th>Low<th>Unread<th>Error");
    for r in reports {
        let counts: Vec<String> = r.counts.iter().map(|(k, v)| format!("{k}: {v}")).collect();
        let _ = write!(
            h,
            "<tr><td>{}<td>{}<td>{}<td>{}<td>{}<td>{}<td class=err>{}",
            html_escape(&r.file),
            r.kind,
            r.millis,
            html_escape(&counts.join(", ")),
            r.low_confidence,
            r.unread,
            html_escape(r.error.as_deref().unwrap_or(""))
        );
    }
    h.push_str("</table>\n");
    std::fs::write(out_dir.join("report.html"), h).map_err(|e| e.to_string())
}

/// Runs the batch. Returns a one-line summary.
pub fn run(in_dir: &Path, out_dir: &Path, settings: Settings) -> Result<String, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(in_dir)
        .map_err(|e| format!("Cannot read {}: {e}", in_dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .filter(|p| !p.to_string_lossy().ends_with(".truth.json"))
        .filter(|p| text_io::kind_of(p).is_some())
        .collect();
    files.sort();
    std::fs::create_dir_all(out_dir).map_err(|e| format!("Cannot create {}: {e}", out_dir.display()))?;

    let entries: Vec<crate::myinfo::Entry> =
        settings.my_info.iter().map(|(l, v)| crate::myinfo::Entry::new(l, v)).collect();
    let registry = Registry::with_my_info(&entries);
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<FileReport>>> = Mutex::new((0..files.len()).map(|_| None).collect());
    let workers = settings.jobs.unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()).min(8));
    let started = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = files.get(i) else { break };
                    let rep = process(path, out_dir, &registry, &settings);
                    results.lock().expect("no panics while locked")[i] = Some(rep);
                }
            });
        }
    });
    let reports: Vec<FileReport> =
        results.into_inner().expect("no panics while locked").into_iter().flatten().collect();
    write_reports(out_dir, &reports)?;
    let errors = reports.iter().filter(|r| r.error.is_some()).count();
    let blocked = reports.iter().filter(|r| r.still_readable > 0).count();
    Ok(format!(
        "{} files processed in {:.1} s ({errors} errors, {blocked} outputs blocked by verification). Reports: {}",
        reports.len(),
        started.elapsed().as_secs_f32(),
        out_dir.join("report.html").display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_args() {
        let args = |a: &[&str]| Settings::from_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let s = args(&[]).unwrap();
        assert_eq!((s.flatten, s.hide_length), (flatten::Options::default(), false));
        let s = args(&["--dpi", "300", "--lossless", "--hide-length"]).unwrap();
        assert_eq!(s.flatten, flatten::Options { dpi: 300, images: flatten::PageImages::Lossless });
        assert!(s.hide_length);
        assert!(args(&["--dpi", "250"]).is_err());
        assert!(args(&["--dpi"]).is_err());
        assert!(args(&["--bogus"]).is_err());
    }

    #[test]
    fn batch_on_text_fixtures() {
        let out = std::env::temp_dir().join(format!("ivred-batch-test-{}", std::process::id()));
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        // Only text files here, so the test is fast and OCR-independent.
        let input = out.join("in");
        std::fs::create_dir_all(&input).unwrap();
        std::fs::copy(fixtures.join("sample.txt"), input.join("sample.txt")).unwrap();
        run(&input, &out.join("out"), Settings::default()).unwrap();
        let report = std::fs::read_to_string(out.join("out/report.json")).unwrap();
        let redacted = std::fs::read_to_string(out.join("out/sample_redacted.txt")).unwrap();
        std::fs::remove_dir_all(&out).unwrap();
        assert!(report.contains("\"email\":"), "{report}");
        assert!(!report.contains("@example"), "report must not contain matched text");
        assert!(redacted.contains('█') && !redacted.contains("mario.rossi@"));
    }
}
