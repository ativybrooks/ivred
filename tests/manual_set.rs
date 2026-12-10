//! The manual test set (tests/fixtures/manual-set): seven PDFs with made-up
//! data, each with a truth file listing every value that must be found,
//! its rule and whether it starts ticked, and values that must not be
//! found. Run with default settings, as a new user would. Needs
//! `vendor/pdfium` (run `tools/fetch_pdfium.ps1` once); the scanned page
//! is skipped with a note where Windows has no OCR language.
//!
//! Every file is also checked with Hide length off and on: no burned box
//! may end inside a word, and no My info mark may sit inside a longer word.

mod ocr_skip;

use ivred::analyse;
use ivred::detect::Registry;
use ivred::document::{Document, OcrState, PageState};
use ivred::myinfo::Entry;
use ivred::ocr::OcrError;
use ivred::pdf;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

enum Line {
    MyInfo(String),
    Find {
        rule: String,
        ticked: bool,
        value: String,
    },
    Not {
        rule: Option<String>,
        value: String,
    },
    /// The band's counts: blacked out, left visible, to check, not read.
    Band([usize; 4]),
}

fn parse(truth: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for (n, line) in truth.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = || -> ! { panic!("truth line {}: {line}", n + 1) };
        let (word, rest) = line.split_once(' ').unwrap_or_else(|| bad());
        out.push(match word {
            "myinfo" => Line::MyInfo(rest.into()),
            "find" => {
                let mut p = rest.splitn(3, ' ');
                let (Some(rule), Some(tick), Some(value)) = (p.next(), p.next(), p.next()) else { bad() };
                let ticked = match tick {
                    "ticked" => true,
                    "unticked" => false,
                    _ => bad(),
                };
                Line::Find { rule: rule.into(), ticked, value: unescape(value) }
            }
            "band" => {
                let n: Vec<usize> = rest.split(' ').map(|n| n.parse().unwrap_or_else(|_| bad())).collect();
                Line::Band(n.try_into().unwrap_or_else(|_| bad()))
            }
            "not" => {
                let (rule, value) = rest.split_once(' ').unwrap_or_else(|| bad());
                Line::Not { rule: (rule != "any").then(|| rule.into()), value: unescape(value) }
            }
            _ => bad(),
        });
    }
    out
}

/// `\xHH` is the character with that hex code: fake tokens are written so
/// in the truth files, which secret scanners read.
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("\\x") {
        out.push_str(&rest[..i]);
        let code = rest.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok()).expect("\\xHH escape");
        out.push(char::from(code));
        rest = &rest[i + 4..];
    }
    out.push_str(rest);
    out
}

/// Case, spaces and the characters OCR confuses don't count.
fn fold(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'o' => '0',
            'i' | 'l' | '|' => '1',
            's' => '5',
            c => c,
        })
        .collect()
}

struct Found {
    rule: String,
    value: String,
    ticked: bool,
    page: usize,
}

/// Opens a PDF the way the app does (pages analysed in order, each added
/// as it arrives) with default settings. `None` when a page needs OCR and
/// Windows has no OCR language.
fn scan(path: &Path, my_info: &[Entry]) -> Option<(Document, Vec<Found>, [usize; 4])> {
    let registry = Registry::with_my_info(my_info);
    let bytes = std::fs::read(path).unwrap();
    let pages = pdf::page_count(&bytes).unwrap();
    let mut doc = Document::from_pdf(path.display().to_string(), Zeroizing::new(bytes.clone()), pages);
    analyse::pdf_pages(&bytes, |i, r| {
        doc.set_page_scan(i, r, &registry, |_| true);
        true
    })
    .unwrap();
    let pdf = doc.pdf().unwrap();
    for p in &pdf.pages {
        match &p.state {
            PageState::Done { ocr: OcrState::Failed(OcrError::NoLanguage), .. } => return None,
            PageState::Done { ocr: OcrState::Failed(e), .. } => panic!("OCR failed: {e:?}"),
            PageState::Done { .. } => {}
            _ => panic!("page not read"),
        }
    }
    let found = doc
        .items
        .iter()
        .map(|i| Found {
            rule: i.m.rule_id.into(),
            value: doc.matched_str(i).into(),
            ticked: i.checked,
            page: i.page + 1,
        })
        .collect();
    let c = doc.counts();
    let band = [c.redacted, c.visible, c.check, c.unread];
    Some((doc, found, band))
}

/// The words of a page's text layer (runs of letters and digits) and their boxes.
fn layer_words(doc: &Document, page: usize) -> Vec<(String, ivred::raster::PixelRect)> {
    let Some(PageState::Done { layer, .. }) = doc.pdf().and_then(|p| p.pages.get(page)).map(|p| &p.state) else {
        return Vec::new();
    };
    let mut words: Vec<(String, ivred::raster::PixelRect)> = Vec::new();
    let mut prev_end = usize::MAX;
    for (i, r) in &layer.chars {
        let Some(c) = layer.text[*i..].chars().next() else { continue };
        if !c.is_alphanumeric() {
            prev_end = usize::MAX;
            continue;
        }
        match words.last_mut() {
            Some((w, b)) if prev_end == *i => {
                w.push(c);
                *b = b.union(r);
            }
            _ => words.push((c.to_string(), *r)),
        }
        prev_end = i + c.len_utf8();
    }
    words
}

/// Burned boxes ending inside a word, and My info marks inside a longer
/// word, with Hide length `hide`.
fn cut_words(doc: &Document, hide: bool) -> Vec<String> {
    let mut problems = Vec::new();
    let pages = doc.pdf().map_or(0, |p| p.pages.len());
    for page in 0..pages {
        let words = layer_words(doc, page);
        for b in doc.redaction_boxes_on(page, hide) {
            for (w, r) in &words {
                let same_line = r.bottom().min(b.bottom()) - r.y.max(b.y) > 0.5 * r.h.min(b.h);
                // The edge falls inside the word, past its first letter and before its last.
                let inside = |x: f32| x > r.x + 1.0 && x < r.right() - 1.0;
                if same_line && (inside(b.right()) || inside(b.x)) {
                    problems.push(format!(
                        "Hide length {}: a box cuts {w:?} on page {}",
                        if hide { "on" } else { "off" },
                        page + 1
                    ));
                }
            }
        }
    }
    for item in doc.items.iter().filter(|i| i.m.rule_id == "myinfo" && i.text_idx == 0) {
        let Some(PageState::Done { layer, .. }) = doc.pdf().and_then(|p| p.pages.get(item.page)).map(|p| &p.state)
        else {
            continue;
        };
        let r = &item.m.range;
        let letter = |c: Option<char>| c.is_some_and(char::is_alphabetic);
        let before = layer.text[..r.start].chars().next_back();
        let first = layer.text[r.start..].chars().next();
        let last = layer.text[..r.end].chars().next_back();
        let after = layer.text[r.end..].chars().next();
        if letter(before) && letter(first) || letter(last) && letter(after) {
            let word = layer.text[r.start..].split(|c: char| !c.is_alphanumeric()).next().unwrap_or("");
            problems.push(format!("My info {:?} found inside {word:?}", doc.matched_str(item)));
        }
    }
    problems
}

/// Every problem with one file, as lines for the failure message.
fn check(found: &[Found], band: [usize; 4], truth: &[Line]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut used = vec![false; found.len()];
    for line in truth {
        match line {
            Line::Find { rule, ticked, value } => {
                let want = fold(value);
                let hit =
                    (0..found.len()).find(|&i| !used[i] && found[i].rule == *rule && fold(&found[i].value) == want);
                match hit {
                    Some(i) => {
                        used[i] = true;
                        if found[i].ticked != *ticked {
                            problems.push(format!(
                                "{rule} {value:?} starts {}, should start {}",
                                tick_word(found[i].ticked),
                                tick_word(*ticked)
                            ));
                        }
                    }
                    None => {
                        let near: Vec<String> = found
                            .iter()
                            .filter(|f| fold(&f.value).contains(&want) || want.contains(&fold(&f.value)))
                            .map(|f| format!("{} {:?}", f.rule, f.value))
                            .collect();
                        problems.push(format!("missed: {rule} {value:?} (found instead: {near:?})"));
                    }
                }
            }
            Line::Not { rule, value } => {
                let not = fold(value);
                for f in found.iter().filter(|f| rule.as_ref().is_none_or(|r| *r == f.rule)) {
                    if not.contains(&fold(&f.value)) {
                        problems.push(format!("must not be found: {} {:?} (in {value:?})", f.rule, f.value));
                    }
                }
            }
            Line::Band(want) if *want != band => {
                problems.push(format!(
                    "band shows {band:?} (blacked out, left visible, to check, not read), should show {want:?}"
                ));
            }
            Line::Band(_) | Line::MyInfo(_) => {}
        }
    }
    for (f, _) in found.iter().zip(&used).filter(|(_, u)| !**u) {
        problems.push(format!(
            "not in the truth file: {} {:?} on page {}, {}",
            f.rule,
            f.value,
            f.page,
            tick_word(f.ticked)
        ));
    }
    problems
}

fn tick_word(t: bool) -> &'static str {
    if t { "ticked" } else { "unticked" }
}

#[test]
fn manual_set_finds_exactly_what_it_should() {
    let dll = pdf::vendored_dll();
    assert!(dll.is_file(), "{} missing: run tools/fetch_pdfium.ps1", dll.display());
    pdf::init(Some(&dll)).expect("pdfium loads");

    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/manual-set");
    let mut pdfs: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "pdf"))
        .collect();
    pdfs.sort();
    assert_eq!(pdfs.len(), 7, "the manual set has seven PDFs");

    let mut report = Vec::new();
    for pdf in &pdfs {
        let name = pdf.file_name().unwrap().to_string_lossy().into_owned();
        let truth_path = pdf.with_extension("truth.txt");
        let truth = parse(&std::fs::read_to_string(&truth_path).unwrap_or_else(|_| panic!("{name}: no truth file")));
        let my_info: Vec<Entry> = truth
            .iter()
            .filter_map(|l| match l {
                Line::MyInfo(v) => {
                    Some(Entry { label: Zeroizing::new(String::new()), value: Zeroizing::new(v.clone()) })
                }
                _ => None,
            })
            .collect();
        let Some((doc, found, band)) = scan(pdf, &my_info) else {
            ocr_skip::no_ocr_language(&format!("manual set, {name}"));
            continue;
        };
        let problems =
            check(&found, band, &truth).into_iter().chain([false, true].into_iter().flat_map(|h| cut_words(&doc, h)));
        for p in problems {
            report.push(format!("{name}: {p}"));
        }
    }
    assert!(report.is_empty(), "manual set:\n{}", report.join("\n"));
}

/// 04_my_info.pdf with a single-word entry: "Giulia" is found in the user's
/// own name, never inside "Giuliana" on the near-miss line, and with Hide
/// length on its box takes all of "Ferraresi" or none of it.
#[test]
fn single_word_my_info_on_04() {
    let dll = pdf::vendored_dll();
    assert!(dll.is_file(), "{} missing: run tools/fetch_pdfium.ps1", dll.display());
    pdf::init(Some(&dll)).expect("pdfium loads");
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/manual-set/04_my_info.pdf");
    let entry = Entry { label: Zeroizing::new(String::new()), value: Zeroizing::new("Giulia".into()) };
    let (doc, found, _) = scan(&path, &[entry]).expect("a text PDF needs no OCR");
    let mine: Vec<&str> = found.iter().filter(|f| f.rule == "myinfo").map(|f| f.value.as_str()).collect();
    assert!(!mine.is_empty(), "Giulia is found");
    assert!(mine.iter().all(|v| v.eq_ignore_ascii_case("giulia")), "only Giulia itself: {mine:?}");
    let problems: Vec<String> = [false, true].into_iter().flat_map(|h| cut_words(&doc, h)).collect();
    assert!(
        problems.is_empty(),
        "{}",
        problems.join(
            "
"
        )
    );
}
