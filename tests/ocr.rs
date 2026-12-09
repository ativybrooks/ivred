//! End-to-end OCR on rendered fixtures (fake data). Windows only. Each test
//! passes with a note when the machine has no OCR language installed, which
//! is common on CI images.

#![cfg(windows)]

mod ocr_skip;

use ivred::detect::{Confidence, Registry};
use ivred::document::{Document, OcrState, UNREAD_RULE};
use ivred::ocr::OcrError;
use ivred::raster::{PixelRect, decode_image};

/// Runs the full OCR + detection pipeline on a fixture. `None` = no OCR language.
fn scan(fixture: &str) -> Option<Document> {
    let path = format!("{}/tests/fixtures/{fixture}", env!("CARGO_MANIFEST_DIR"));
    let image = decode_image(&std::fs::read(path).unwrap()).unwrap();
    let result = ivred::platform::ocr(&image);
    if matches!(result, Err(OcrError::NoLanguage)) {
        ocr_skip::no_ocr_language(fixture);
        return None;
    }
    let mut doc = Document::from_image(fixture.into(), image, Vec::new());
    doc.set_ocr_result(result, &Registry::with_default_rules(), |_| true);
    assert!(matches!(doc.image().unwrap().ocr, OcrState::Done { .. }));
    Some(doc)
}

fn describe(doc: &Document) -> Vec<(String, String, bool)> {
    doc.items.iter().map(|i| (i.m.rule_id.to_string(), doc.matched_str(i).to_string(), i.checked)).collect()
}

fn find<'a>(doc: &'a Document, rule: &str) -> &'a ivred::document::Item {
    doc.items
        .iter()
        .find(|i| i.m.rule_id == rule)
        .unwrap_or_else(|| panic!("{rule} not found; found {:?}", describe(doc)))
}

#[test]
fn finds_and_boxes_sensitive_data() {
    let Some(doc) = scan("ocr_sample.png") else { return };
    let (w, h) = doc.image().map(|b| (b.image.width as f32, b.image.height as f32)).unwrap();
    for rule in ["email", "iban", "card", "password"] {
        let item = find(&doc, rule);
        assert!(item.checked, "{rule} should be high confidence");
        for b in &item.boxes {
            assert!(b.w > 10.0 && b.h > 5.0 && b.right() <= w + 1.0 && b.bottom() <= h + 1.0, "{rule}: bad box {b:?}");
        }
    }
    // The password box covers the value, not the start of the key.
    let pw = find(&doc, "password");
    assert_eq!(doc.matched_str(pw), "hunter2");
    assert!(pw.boxes[0].x > 100.0, "{:?}", pw.boxes);
    assert!(doc.items.iter().all(|i| i.m.rule_id != UNREAD_RULE), "nothing should be unread: {:?}", describe(&doc));
}

/// Windows OCR skips the line "Card: 4111 1111 1111 1111" entirely (every
/// scale and preprocessing tried). The line must at least be flagged as
/// unread text so it is never silently left visible.
#[test]
fn skipped_4111_line_is_flagged_as_unread() {
    let Some(doc) = scan("ocr_card_4111.png") else { return };
    // The card line is the second text line: roughly y 60..95, x 20..400.
    let card_line = PixelRect::new(20.0, 60.0, 380.0, 35.0);
    let caught = doc.items.iter().any(|i| {
        (i.m.rule_id == "card" || i.m.rule_id == UNREAD_RULE)
            && i.boxes.iter().any(|b| b.y < card_line.bottom() && card_line.y < b.bottom() && b.w > 200.0)
    });
    assert!(caught, "card line neither detected nor flagged: {:?}", describe(&doc));
}

/// Windows OCR alone doesn't read runs of 1111; the second engine
/// (PaddleOCR, built in when the models are present) does.
#[test]
fn card_4111_is_read_by_the_second_engine() {
    assert!(ivred::paddle::available(), "PaddleOCR models not built in: run tools/fetch_ocr_models.ps1");
    let Some(doc) = scan("ocr_card_4111.png") else { return };
    assert!(find(&doc, "card").checked);
}

#[test]
fn small_text_in_large_screenshot() {
    let Some(doc) = scan("ocr_small_text.png") else { return };
    assert!(find(&doc, "email").checked);
    // OCR misreads parts of the 9 px IBAN; it must still be reported.
    let iban = find(&doc, "iban");
    assert!(iban.boxes[0].w > 100.0, "{:?}", iban.boxes);
}

#[test]
fn dark_mode_screenshot() {
    let Some(doc) = scan("ocr_dark.png") else { return };
    assert!(find(&doc, "email").checked);
    let token = find(&doc, "api_keys");
    assert_eq!(token.m.confidence, Confidence::High);
    assert!(token.boxes[0].w > 300.0, "token box should span the token: {:?}", token.boxes);
}

/// From pdf_014 (generated, fake token): OCR reads only the start of a
/// Telegram bot token, "3342116195:AAnVE1", and the digits match as an
/// Italian mobile number. Every pixel of the token must still end up under
/// a box that is on by default: the read part through the token box, the
/// unread rest through the unread area that continues it.
#[test]
fn token_cut_short_by_ocr_is_fully_redacted() {
    let Some(doc) = scan("ocr_truncated_token.png") else { return };
    let image = &doc.image().unwrap().image;
    let boxes = doc.redaction_boxes(false);
    // The token's line; its light text (> 110) on the dark background. The
    // "key:" label is dimmer and isn't part of it.
    let (rows, cols) = (388..420u32, 200..760u32);
    let mut ink = 0;
    for y in rows {
        for x in cols.clone() {
            let i = ((y * image.width + x) * 4) as usize;
            if image.pixels[i] > 110 {
                ink += 1;
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                assert!(
                    boxes.iter().any(|b| b.contains(px, py)),
                    "token pixel ({x}, {y}) left visible; boxes {boxes:?}; items {:?}",
                    describe(&doc)
                );
            }
        }
    }
    assert!(ink > 500, "the token's text was found ({ink} pixels)");
}

/// The export check OCRs pages on several threads, one engine per call.
/// Engines running at once must read exactly what one engine reads alone:
/// same words, same boxes, in every pass.
#[test]
fn ocr_on_several_threads_reads_the_same_as_alone() {
    use ivred::ocr::{OcrPage, Passes};
    let path = format!("{}/tests/fixtures/ocr_sample.png", env!("CARGO_MANIFEST_DIR"));
    let image = decode_image(&std::fs::read(path).unwrap()).unwrap();
    let words = |p: &OcrPage| -> Vec<(String, [i32; 4])> {
        std::iter::once(&p.lines)
            .chain(&p.passes)
            .flatten()
            .flatten()
            .map(|w| (w.text.to_string(), [w.rect.x, w.rect.y, w.rect.w, w.rect.h].map(|v| v.round() as i32)))
            .collect()
    };
    for passes in [Passes::Full, Passes::One] {
        let alone = match ivred::platform::ocr_with(&image, passes) {
            Err(OcrError::NoLanguage) => return ocr_skip::no_ocr_language("OCR on several threads"),
            r => words(&r.unwrap()),
        };
        assert!(!alone.is_empty());
        let together: Vec<Vec<_>> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..6)
                .map(|_| {
                    s.spawn(|| {
                        (0..3).map(|_| words(&ivred::platform::ocr_with(&image, passes).unwrap())).collect::<Vec<_>>()
                    })
                })
                .collect();
            threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(together.len(), 18);
        for reading in together {
            assert_eq!(reading, alone, "{passes:?}");
        }
    }
}
