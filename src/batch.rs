//! Batch mode for the test harness (cargo feature `harness`, never in
//! release builds of the app): `ivred --batch <in_dir> <out_dir>`.
//!
//! Redacts every supported file in `in_dir` (not recursive) with default
//! settings, writes the outputs to `out_dir`, plus `report.json` and
//! `report.html`. The reports hold locations, categories and counts, never
//! matched text. Files ending in `.truth.json` (ground truth written by
//! `tools/gen_synth.py`) are skipped.

use crate::analyse;
use crate::detect::{Confidence, Registry};
use crate::document::{Document, OcrState, PageState, UNREAD_RULE};
use crate::export::{self, Format};
use crate::raster;
use crate::text_io::{self, FileKind};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

/// Same default as the app.
const PADDING: f32 = 3.0;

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

fn process(path: &Path, out_dir: &Path, registry: &Registry) -> FileReport {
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
    };
    let result = (|| -> Result<Document, String> {
        match text_io::kind_of(path) {
            Some(FileKind::Text) => {
                let text = text_io::decode_text(&text_io::read_file(path, text_io::MAX_TEXT_BYTES)?)?;
                let doc = Document::from_text(file.clone(), text, registry, |_| true);
                let out = doc.redacted_text().unwrap_or_default();
                let name = export::suggested_name(&file, Format::Txt);
                let name = Path::new(&name).with_extension(path.extension().unwrap_or_default());
                std::fs::write(out_dir.join(name), out.as_bytes()).map_err(|e| e.to_string())?;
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
                let burned = export::burn_boxes(&img.image, &doc.redaction_boxes(false), PADDING);
                let encoded = export::encode_image(&burned, format)?;
                std::fs::write(out_dir.join(export::suggested_name(&file, format)), &*encoded)
                    .map_err(|e| e.to_string())?;
                Ok(doc)
            }
            Some(FileKind::Pdf) => {
                // Export arrives in M4; for now PDFs are analysed and reported.
                rep.kind = "pdf";
                let bytes = text_io::read_file(path, crate::pdf::MAX_PDF_BYTES)?;
                let pages = crate::pdf::page_count(&bytes).map_err(|e| e.to_string())?;
                let mut results = Vec::with_capacity(pages);
                analyse::pdf_pages(&bytes, |_, r| {
                    results.push(r);
                    true
                })
                .map_err(|e| e.to_string())?;
                let mut doc = Document::from_pdf(file.clone(), bytes, pages);
                for (i, r) in results.into_iter().enumerate() {
                    doc.set_page_scan(i, r, registry, |_| true);
                }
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
                let boxes: Vec<String> = item
                    .boxes
                    .iter()
                    .map(|b| {
                        let (x0, y0, x1, y1) = b.padded_pixels(PADDING, w, h);
                        format!("[{x0},{y0},{},{}]", x1 - x0, y1 - y0)
                    })
                    .collect();
                format!("\"boxes\":[{}]", boxes.join(","))
            }
            None => format!("\"range\":[{},{}]", item.m.range.start, item.m.range.end),
        };
        rep.detections.push(format!(
            "{{\"rule\":{},\"kind\":{},\"confidence\":\"{conf}\",\"checked\":{},\"page\":{},{location}}}",
            json_str(item.m.rule_id),
            json_str(item.m.kind),
            item.checked,
            item.page
        ));
    }
    rep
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
             \"low_confidence\":{},\"unread\":{},\"dpi\":{},\"pages\":[{}],\"page_errors\":{},\"detections\":[{}]}}{}",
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
pub fn run(in_dir: &Path, out_dir: &Path) -> Result<String, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(in_dir)
        .map_err(|e| format!("Cannot read {}: {e}", in_dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .filter(|p| !p.to_string_lossy().ends_with(".truth.json"))
        .filter(|p| text_io::kind_of(p).is_some())
        .collect();
    files.sort();
    std::fs::create_dir_all(out_dir).map_err(|e| format!("Cannot create {}: {e}", out_dir.display()))?;

    let registry = Registry::with_default_rules();
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<FileReport>>> = Mutex::new((0..files.len()).map(|_| None).collect());
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let started = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = files.get(i) else { break };
                    let rep = process(path, out_dir, &registry);
                    results.lock().expect("no panics while locked")[i] = Some(rep);
                }
            });
        }
    });
    let reports: Vec<FileReport> =
        results.into_inner().expect("no panics while locked").into_iter().flatten().collect();
    write_reports(out_dir, &reports)?;
    let errors = reports.iter().filter(|r| r.error.is_some()).count();
    Ok(format!(
        "{} files processed in {:.1} s ({errors} errors). Reports: {}",
        reports.len(),
        started.elapsed().as_secs_f32(),
        out_dir.join("report.html").display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_on_text_fixtures() {
        let out = std::env::temp_dir().join(format!("ivred-batch-test-{}", std::process::id()));
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        // Only text files here, so the test is fast and OCR-independent.
        let input = out.join("in");
        std::fs::create_dir_all(&input).unwrap();
        std::fs::copy(fixtures.join("sample.txt"), input.join("sample.txt")).unwrap();
        run(&input, &out.join("out")).unwrap();
        let report = std::fs::read_to_string(out.join("out/report.json")).unwrap();
        let redacted = std::fs::read_to_string(out.join("out/sample_redacted.txt")).unwrap();
        std::fs::remove_dir_all(&out).unwrap();
        assert!(report.contains("\"email\":"), "{report}");
        assert!(!report.contains("@example"), "report must not contain matched text");
        assert!(redacted.contains('█') && !redacted.contains("mario.rossi@"));
    }
}
