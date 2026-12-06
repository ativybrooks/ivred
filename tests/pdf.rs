//! PDF reading through the pinned PDFium build. Needs `vendor/pdfium`
//! (run `tools/fetch_pdfium.ps1` once). The PDFs are written by hand here,
//! with made-up data, so PDFium is tested on files it did not produce.

mod ocr_skip;

use ivred::analyse;
use ivred::detect::{Registry, Source};
use ivred::document::Document;
use ivred::flatten;
use ivred::ocr::{OcrError, OcrPage, Passes};
use ivred::pdf::{self, PdfError};
use ivred::verify::{self, FoundIn};

fn init() {
    let dll = pdf::vendored_dll();
    assert!(dll.is_file(), "{} missing: run tools/fetch_pdfium.ps1", dll.display());
    pdf::init(Some(&dll)).expect("pdfium loads");
}

struct Page<'a> {
    width: f32,
    height: f32,
    rotate: i32,
    /// (x, baseline y from the bottom, text), Helvetica 12 pt.
    lines: &'a [(f32, f32, &'a str)],
}

/// A minimal but valid PDF (correct xref offsets) with the base-14 Helvetica.
fn build_pdf(pages: &[Page]) -> Vec<u8> {
    let font_id = 3;
    let first_page = 4;
    let mut objects: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        {
            let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", first_page + 2 * i)).collect();
            format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len())
        },
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ];
    for (i, p) in pages.iter().enumerate() {
        let content_id = first_page + 2 * i + 1;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Rotate {} \
             /Resources << /Font << /F1 {font_id} 0 R >> >> /Contents {content_id} 0 R >>",
            p.width, p.height, p.rotate
        ));
        let mut stream = String::new();
        for (x, y, text) in p.lines {
            let escaped = text.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
            stream += &format!("BT /F1 12 Tf {x} {y} Td ({escaped}) Tj ET\n");
        }
        objects.push(format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()));
    }
    serialize(&objects)
}

/// Writes numbered objects (1, 2, ...) with a correct xref table; object 1
/// is the catalog.
fn serialize(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{obj}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes(),
    );
    out
}

const IBAN_LINE: &str = "Refund to IBAN IT60 X054 2811 1010 0000 0123 456 please";

fn a4(lines: &[(f32, f32, &str)]) -> Vec<u8> {
    build_pdf(&[Page { width: 595.0, height: 842.0, rotate: 0, lines }])
}

#[test]
fn vendored_dll_is_the_pinned_build() {
    pdf::check_dll(&pdf::vendored_dll()).expect("vendor/pdfium matches PDFIUM_SHA256");
}

#[test]
fn any_other_dll_is_refused() {
    let other = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    assert!(matches!(pdf::check_dll(&other), Err(PdfError::Unavailable(_))));
}

#[test]
fn page_sizes_follow_media_box_and_rotation() {
    init();
    let bytes = build_pdf(&[
        Page { width: 595.0, height: 842.0, rotate: 0, lines: &[] },
        Page { width: 612.0, height: 792.0, rotate: 90, lines: &[] },
    ]);
    let sizes = pdf::page_sizes(&bytes).unwrap();
    assert_eq!(sizes.len(), 2);
    assert_eq!((sizes[0].width, sizes[0].height), (595.0, 842.0));
    // Rotated pages are reported as displayed.
    assert_eq!((sizes[1].width, sizes[1].height), (792.0, 612.0));
}

#[test]
fn text_layer_has_text_and_positions() {
    init();
    let bytes = a4(&[(72.0, 700.0, IBAN_LINE), (72.0, 680.0, "Second line")]);
    let page = pdf::page_text(&bytes, 0).unwrap();
    assert!(page.text.contains(IBAN_LINE), "{:?}", page.text.as_str());
    assert!(page.text.contains("Second line"));
    assert_eq!(page.unmapped, 0);

    // First glyph "R" starts at x = 72; its box spans the baseline, which is
    // 842 - 700 = 142 pt from the top.
    let (offset, r) = page.chars[0];
    assert_eq!(&page.text[offset..offset + 1], "R");
    assert!((r.x - 72.0).abs() < 1.5, "{r:?}");
    assert!(r.y < 142.0 && r.bottom() > 140.0, "{r:?}");
    // Every non-space character has a box, in reading order.
    let drawn = page.text.chars().filter(|c| !c.is_whitespace()).count();
    assert_eq!(page.chars.len(), drawn);
    assert!(page.chars.windows(2).all(|w| w[0].0 < w[1].0));
}

#[test]
fn detectors_run_on_the_text_layer() {
    init();
    let bytes = a4(&[(72.0, 700.0, IBAN_LINE)]);
    let page = pdf::page_text(&bytes, 0).unwrap();
    let matches = Registry::with_default_rules().scan(&page.text, Source::Text, |_| true);
    let iban = matches.iter().find(|m| m.rule_id == "iban").expect("IBAN found");
    assert_eq!(&page.text[iban.range.clone()], "IT60 X054 2811 1010 0000 0123 456");
}

#[test]
fn renders_at_the_requested_resolution() {
    init();
    let bytes = a4(&[(72.0, 700.0, IBAN_LINE)]);
    let img = pdf::render_page(&bytes, 0, 144.0).unwrap();
    assert_eq!(img.width, 1190);
    assert!((img.height as i32 - 1684).abs() <= 1, "{}", img.height);
    let px = |x: u32, y: u32| {
        let i = ((y * img.width + x) * 4) as usize;
        [img.pixels[i], img.pixels[i + 1], img.pixels[i + 2]]
    };
    // Blank corner is white; the text line (x 72..450 pt, baseline 142 pt
    // from the top, so about y 266..284 px) has dark pixels.
    assert_eq!(px(5, 5), [255, 255, 255]);
    let dark = (150..900).flat_map(|x| (264..286).map(move |y| (x, y))).filter(|&(x, y)| px(x, y)[0] < 100).count();
    assert!(dark > 500, "only {dark} dark pixels");
}

#[test]
fn garbage_is_rejected() {
    init();
    assert!(matches!(pdf::page_sizes(b"not a pdf"), Err(PdfError::Invalid(_))));
    let bytes = a4(&[]);
    assert!(matches!(pdf::page_text(&bytes, 5), Err(PdfError::Invalid(_))));
}

/// Character boxes are mapped onto the rendered image for every page
/// rotation: each box covers dark (glyph) pixels, and the text runs along
/// the rotated direction.
#[test]
fn text_boxes_land_on_the_rendered_glyphs_at_every_rotation() {
    init();
    for rotate in [0, 90, 180, 270] {
        let bytes = build_pdf(&[Page { width: 595.0, height: 842.0, rotate, lines: &[(72.0, 700.0, IBAN_LINE)] }]);
        let mut scans = Vec::new();
        pdf::scan_pages(&bytes, 144.0, |_, s| {
            scans.push(s.unwrap());
            true
        })
        .unwrap();
        let scan = &scans[0];
        let img = &scan.image;
        let (w, h) = if rotate % 180 == 0 { (1190, 1684) } else { (1684, 1190) };
        assert!((img.width as i32 - w).abs() <= 1 && (img.height as i32 - h).abs() <= 1, "{rotate}");
        assert_eq!(scan.chars.len(), IBAN_LINE.chars().filter(|c| !c.is_whitespace()).count());
        for (offset, r) in &scan.chars {
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.right() <= img.width as f32 && r.bottom() <= img.height as f32);
            let mut dark = 0;
            for y in r.y as u32..r.bottom().ceil() as u32 {
                for x in r.x as u32..r.right().ceil() as u32 {
                    let i = ((y.min(img.height - 1) * img.width + x.min(img.width - 1)) * 4) as usize;
                    dark += usize::from(img.pixels[i] < 128);
                }
            }
            let ch = &scan.text[*offset..];
            assert!(dark > 0 || ch.starts_with(['.', ',']), "rotate {rotate}: no ink under {ch:.1}");
        }
        let (first, last) = (scan.chars[0].1, scan.chars.last().unwrap().1);
        let (dx, dy) = (last.x - first.x, last.y - first.y);
        match rotate {
            0 => assert!(dx > 500.0 && dy.abs() < 2.0),
            90 => assert!(dy > 500.0 && dx.abs() < 2.0),
            180 => assert!(dx < -500.0 && dy.abs() < 2.0),
            _ => assert!(dy < -500.0 && dx.abs() < 2.0),
        }
    }
}

/// One A4 page (optionally rotated) with an AcroForm text field holding
/// `value` at [300 600 500 620] (no appearance stream) and a label in the
/// page text.
fn form_pdf(label: &str, value: &str, rotate: i32) -> Vec<u8> {
    let stream = format!("BT /F1 12 Tf 72 605 Td ({label}) Tj ET\n");
    serialize(&[
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R] /NeedAppearances true >> >>".into(),
        "<< /Type /Pages /Kids [4 0 R] /Count 1 >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Rotate {rotate} \
             /Resources << /Font << /F1 3 0 R >> >> /Contents 5 0 R /Annots [6 0 R] >>"
        ),
        format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (contact) /V ({value}) /Rect [300 600 500 620] \
             /P 4 0 R /F 4 /DA (/Helv 10 Tf 0 g) >>"
        ),
    ])
}

/// Form field values are not in the text layer; they are added to the
/// scan, boxed with the whole field, at every rotation.
#[test]
fn form_field_values_are_scanned_with_the_field_box() {
    init();
    let registry = Registry::with_default_rules();
    for rotate in [0, 90] {
        let mut scans = Vec::new();
        pdf::scan_pages(&form_pdf("Contact:", "lia.ferri@example.org", rotate), 72.0, |_, s| {
            scans.push(s.unwrap());
            true
        })
        .unwrap();
        let scan = &scans[0];
        assert!(scan.text.contains("\nContact: lia.ferri@example.org"), "{:?}", scan.text.as_str());
        let found = registry.scan(&scan.text, Source::Text, |_| true);
        let email = found.iter().find(|m| m.rule_id == "email").expect("field value detected");
        assert_eq!(&scan.text[email.range.clone()], "lia.ferri@example.org");
        let boxes: Vec<_> = scan.chars.iter().filter(|(o, _)| email.range.contains(o)).map(|(_, r)| *r).collect();
        assert!(boxes.windows(2).all(|w| w[0] == w[1]), "every character has the field box");
        // 72 dpi: 1 px per point. The field is 200 x 20 pt at x 300, top 222;
        // turned 90 degrees clockwise its left edge is at 842 - 242 = 600.
        let r = boxes[0];
        let expect = if rotate == 0 { [300.0, 222.0, 200.0, 20.0] } else { [600.0, 300.0, 20.0, 200.0] };
        let got = [r.x, r.y, r.w, r.h];
        assert!(got.iter().zip(expect).all(|(g, e)| (g - e).abs() <= 1.0), "rotate {rotate}: {got:?} != {expect:?}");
    }
}

/// A password in a field is found through the label printed before it.
#[test]
fn form_field_label_gives_context() {
    init();
    let registry = Registry::with_default_rules();
    for rotate in [0, 90, 180, 270] {
        let mut scans = Vec::new();
        pdf::scan_pages(&form_pdf("Password:", "Vt7#kq2Lz9", rotate), 72.0, |_, s| {
            scans.push(s.unwrap());
            true
        })
        .unwrap();
        let scan = &scans[0];
        let found = registry.scan(&scan.text, Source::Text, |_| true);
        let pw = found.iter().find(|m| m.rule_id == "password");
        let pw = pw.unwrap_or_else(|| panic!("rotate {rotate}: no password in {:?}", scan.text.as_str()));
        assert_eq!(&scan.text[pw.range.clone()], "Vt7#kq2Lz9", "only the value is redacted");
    }
}

/// On rotated pages PDFium can return a line's words in display order
/// (reversed when the page is upside down); IVRed restores the order the
/// text was written in, so label rules ("Password: x") still work.
#[test]
fn rotated_pages_keep_reading_order() {
    init();
    let registry = Registry::with_default_rules();
    for rotate in [0, 90, 180, 270] {
        let lines: &[(f32, f32, &str)] =
            &[(72.0, 700.0, "Password:"), (150.0, 700.0, "Vt7#kq2Lz9"), (72.0, 680.0, "Tel: +39 347 1234567")];
        let bytes = build_pdf(&[Page { width: 595.0, height: 842.0, rotate, lines }]);
        let mut scans = Vec::new();
        pdf::scan_pages(&bytes, 72.0, |_, s| {
            scans.push(s.unwrap());
            true
        })
        .unwrap();
        let scan = &scans[0];
        assert!(scan.text.contains("Password: Vt7#kq2Lz9"), "rotate {rotate}: {:?}", scan.text.as_str());
        let found = registry.scan(&scan.text, Source::Text, |_| true);
        assert!(found.iter().any(|m| m.rule_id == "password"), "rotate {rotate}");
        assert!(scan.chars.windows(2).all(|w| w[0].0 < w[1].0), "offsets stay sorted");
        for (o, _) in &scan.chars {
            assert!(!scan.text[*o..].starts_with(char::is_whitespace));
        }
    }
}

/// One A4 page with Helvetica as /F1 and the given content stream.
fn page_with(stream: &str) -> Vec<u8> {
    serialize(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [4 0 R] /Count 1 >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] \
         /Resources << /Font << /F1 3 0 R >> >> /Contents 5 0 R >>"
            .into(),
        format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()),
    ])
}

fn first_scan(bytes: &[u8]) -> pdf::PageScan {
    let mut scans = Vec::new();
    pdf::scan_pages(bytes, 200.0, |_, s| {
        scans.push(s.unwrap());
        true
    })
    .unwrap();
    scans.remove(0)
}

/// OCR is skipped only when the text layer explains everything on the page.
#[test]
fn ocr_runs_only_where_the_text_layer_falls_short() {
    init();
    let text = "BT /F1 12 Tf 72 700 Td (Invoice 2024-117 for Lia Ferri) Tj ET\n";
    let plain = first_scan(&page_with(text));
    assert!(!analyse::needs_ocr(&plain), "a page of real text needs no OCR");

    // Letter-like shapes with no text behind them (text drawn as outlines):
    // three "words" of glyph-sized marks of varying width and height.
    let mut shapes = String::from(text);
    let mut x = 72.0;
    for word in 0..3 {
        for letter in 0..5 + word {
            let (w, h) = ([5.0, 3.5, 6.0, 4.5][letter % 4], [9.0, 12.0, 7.0, 9.0][(letter + word) % 4]);
            shapes += &format!("0.9 w {x} 600 {w} {h} re S\n");
            x += w + 1.5;
        }
        x += 6.0;
    }
    let shapes = first_scan(&page_with(&shapes));
    assert_eq!(shapes.images, 0);
    assert!(analyse::needs_ocr(&shapes), "ink outside the text layer needs OCR");

    // An inline image (2 x 2 gray) scaled onto the page.
    let image = format!("{text}q 200 0 0 100 72 400 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x00\x7f\x7f\x00 EI Q\n");
    let image = first_scan(&page_with(&image));
    assert_eq!(image.images, 1);
    assert!(analyse::needs_ocr(&image), "images always get OCR");
}

#[test]
fn images_are_cropped_for_their_own_ocr() {
    init();
    // 200 x 100 pt at (72, 400) from the bottom-left of a 595 x 842 page,
    // plus a 20 x 10 pt icon too small to hold a value.
    let stream = "q 200 0 0 100 72 400 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x00\x7f\x7f\x00 EI Q\n\
                  q 20 0 0 10 400 100 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x00\x7f\x7f\x00 EI Q\n";
    let scan = first_scan(&page_with(stream));
    assert_eq!(scan.images, 2);
    assert_eq!(scan.crops.len(), 1, "icons are not cropped");
    let c = &scan.crops[0];
    let px = 200.0 / 72.0;
    let want = [72.0 * px, (842.0 - 500.0) * px, 200.0 * px, 100.0 * px];
    let got = [c.region.x, c.region.y, c.region.w, c.region.h];
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() <= 2.0, "region {got:?}, want {want:?}");
    }
    assert!(c.image.width.abs_diff(c.region.w as u32) <= 2 && c.image.height.abs_diff(c.region.h as u32) <= 2);
    // The crop holds the page's pixels: the image is dark at its top-left.
    let top_left = &c.image.pixels[(4 * c.image.width as usize + 4) * 4..][..3];
    assert!(top_left.iter().all(|&v| v < 40), "{top_left:?}");
}

/// Every page's scan at the analysis resolution.
fn all_scans(bytes: &[u8]) -> Vec<pdf::PageScan> {
    let mut scans = Vec::new();
    pdf::scan_pages(bytes, analyse::ANALYSIS_DPI, |_, s| {
        scans.push(s.unwrap());
        true
    })
    .unwrap();
    scans
}

/// Boxes for `value` on each page, as the app would burn them.
fn boxes_for(scans: &[pdf::PageScan], value: &str) -> Vec<flatten::PageBoxes> {
    scans
        .iter()
        .map(|s| {
            let boxes = s
                .text
                .find(value)
                .map_or_else(Vec::new, |start| ivred::document::layer_boxes(&s.chars, &(start..start + value.len())));
            flatten::PageBoxes { boxes, size: (s.image.width, s.image.height) }
        })
        .collect()
}

fn pixel(img: &ivred::raster::Rgba, x: f32, y: f32) -> [u8; 3] {
    let i = (y as usize * img.width as usize + x as usize) * 4;
    [img.pixels[i], img.pixels[i + 1], img.pixels[i + 2]]
}

fn has_ink(img: &ivred::raster::Rgba, r: &ivred::raster::PixelRect) -> bool {
    let (x0, y0, x1, y1) = r.padded_pixels(0.0, img.width, img.height);
    (y0..y1).any(|y| (x0..x1).any(|x| pixel(img, x as f32, y as f32).iter().all(|&v| v < 128)))
}

/// The export is a new file of page images only: same pages and sizes (as
/// displayed, rotation included), the box burned in black, the rest of the
/// page still visible, and no text, fonts or structure from the original.
#[test]
fn flatten_writes_page_images_only() {
    init();
    let value = "lia.ferri@example.org";
    let original = build_pdf(&[
        Page { width: 595.0, height: 842.0, rotate: 0, lines: &[(72.0, 700.0, "Contact"), (150.0, 700.0, value)] },
        Page { width: 595.0, height: 842.0, rotate: 90, lines: &[(72.0, 500.0, "Reach me at"), (200.0, 500.0, value)] },
    ]);
    let scans = all_scans(&original);
    let pages = boxes_for(&scans, value);
    assert!(pages.iter().all(|p| !p.boxes.is_empty()), "the value is on both pages");

    for images in [flatten::PageImages::Auto, flatten::PageImages::Jpeg, flatten::PageImages::Lossless] {
        for dpi in [150, 300] {
            let mut done = Vec::new();
            let options = flatten::Options { dpi, images };
            let out = flatten::flatten(&original, &pages, 2.0, options, |n| done.push(n)).unwrap();
            assert_eq!(done, [1, 2]);

            // Same page count and displayed sizes; nothing left to extract.
            let (a, b) = (pdf::page_sizes(&original).unwrap(), pdf::page_sizes(&out).unwrap());
            assert_eq!(a.len(), b.len());
            for (a, b) in a.iter().zip(&b) {
                assert!((a.width - b.width).abs() < 0.01 && (a.height - b.height).abs() < 0.01);
            }
            assert!(b[1].width > b[1].height, "the rotated page stays landscape");
            for i in 0..2 {
                let text = pdf::page_text(&out, i).unwrap();
                assert!(text.text.trim().is_empty(), "{images:?} {dpi}: text left: {:?}", text.text);
            }
            let raw = String::from_utf8_lossy(&out);
            for gone in ["example", "Helvetica", "Font", "/Info", "/Annots", "/AcroForm", "/Rotate"] {
                assert!(!raw.contains(gone), "{images:?} {dpi}: {gone} in the output");
            }

            // Rendered back at the analysis resolution: black under every
            // box, the label next to it still readable.
            for (i, (scan, page)) in scans.iter().zip(&pages).enumerate() {
                let img = pdf::render_page(&out, i, analyse::ANALYSIS_DPI).unwrap();
                assert_eq!((img.width, img.height), page.size);
                for b in &page.boxes {
                    for (fx, fy) in [(0.1, 0.2), (0.5, 0.5), (0.9, 0.8)] {
                        let p = pixel(&img, b.x + b.w * fx, b.y + b.h * fy);
                        assert!(p.iter().all(|&v| v < 30), "{images:?} {dpi} page {i}: {p:?} under the box");
                    }
                }
                let label: Vec<_> = scan.chars.iter().take(5).map(|(_, r)| *r).collect();
                assert!(label.iter().any(|r| has_ink(&img, r)), "{images:?} {dpi} page {i}: label gone");
            }
        }
    }
}

/// Form fields, their values and the AcroForm are not copied; the value
/// stays visible only as pixels unless it is boxed.
#[test]
fn flatten_drops_form_fields() {
    init();
    let value = "lia.ferri@example.org";
    let original = form_pdf("Contact:", value, 0);
    let scans = all_scans(&original);
    let pages = boxes_for(&scans, value);
    let out = flatten::flatten(&original, &pages, 0.0, flatten::Options::default(), |_| ()).unwrap();
    let raw = String::from_utf8_lossy(&out);
    for gone in ["example", "contact", "/Widget", "/AcroForm", "/Annots", "NeedAppearances"] {
        assert!(!raw.contains(gone), "{gone} in the output");
    }
    let img = pdf::render_page(&out, 0, analyse::ANALYSIS_DPI).unwrap();
    let b = pages[0].boxes[0];
    assert!(pixel(&img, b.x + b.w / 2.0, b.y + b.h / 2.0).iter().all(|&v| v < 30));
}

#[test]
fn flatten_refuses_boxes_for_another_document() {
    init();
    let original = a4(&[(72.0, 700.0, "one page")]);
    let err = flatten::flatten(&original, &[], 0.0, flatten::Options::default(), |_| ()).unwrap_err();
    assert!(matches!(err, flatten::FlattenError::PageMismatch));
}

/// M5: the verification re-scan finds a ticked value still in the output:
/// in a PDF's text layer and streams, or by OCR of the flattened pages (on
/// the right page, at the value's spot). A properly boxed export passes.
#[test]
fn verification_finds_values_left_in_the_output() {
    init();
    let value = "lia.ferri@example.org";
    let original = build_pdf(&[
        Page { width: 595.0, height: 842.0, rotate: 0, lines: &[(72.0, 700.0, "Contact"), (150.0, 700.0, value)] },
        Page { width: 595.0, height: 842.0, rotate: 0, lines: &[(72.0, 500.0, "Reach me at"), (200.0, 500.0, value)] },
    ]);
    let needles = [verify::Needle::new(7, value)];
    let no_ocr = |_: &ivred::raster::Rgba, _| Err(OcrError::NoLanguage);
    let ocr = ivred::platform::ocr_with;

    // The original: the value is in its text layer and its content streams.
    let r = verify::check_pdf(&original, &needles, &[], 2, no_ocr, |_| ()).unwrap();
    assert!(!r.ocr_checked);
    let places: Vec<(usize, FoundIn)> = r.findings.iter().map(|f| (f.page, f.found_in)).collect();
    assert!(places.contains(&(0, FoundIn::FileData)), "{places:?}");
    assert!(places.contains(&(0, FoundIn::TextLayer)) && places.contains(&(1, FoundIn::TextLayer)), "{places:?}");
    assert!(r.findings.iter().all(|f| f.item == 7));

    let scans = all_scans(&original);
    let boxed = boxes_for(&scans, value);
    let out = flatten::flatten(&original, &boxed, 2.0, flatten::Options::default(), |_| ()).unwrap();
    let mut done = Vec::new();
    let r = verify::check_pdf(&out, &needles, &[], 2, ocr, |n| done.push(n)).unwrap();
    assert_eq!(done, [1, 2]);
    if !r.ocr_checked {
        ocr_skip::no_ocr_language("OCR half of the PDF output check");
        return;
    }
    assert!(r.findings.is_empty(), "boxed export flagged: {:?}", r.findings);

    // The box on page 2 left out: found there, by OCR, where the value is.
    let mut leaky = boxes_for(&scans, value);
    leaky[1].boxes.clear();
    let out = flatten::flatten(&original, &leaky, 2.0, flatten::Options::default(), |_| ()).unwrap();
    // Read in full and in a single pass (as text pages are), on 1 or 2 threads.
    for (passes, threads) in [(Passes::Full, 2), (Passes::One, 2), (Passes::One, 1)] {
        let r = verify::check_pdf(&out, &needles, &[passes; 2], threads, ocr, |_| ()).unwrap();
        assert_eq!(r.findings.len(), 1, "{passes:?}: {:?}", r.findings);
        let f = &r.findings[0];
        assert_eq!((f.item, f.page, f.found_in), (7, 1, FoundIn::Ocr));
        let (want, got) = (boxed[1].boxes[0], f.rect.expect("OCR findings have a place"));
        let overlap = got.x < want.right() && want.x < got.right() && got.y < want.bottom() && want.y < got.bottom();
        assert!(overlap, "found at {got:?}, value at {want:?}");
    }
}

/// The re-scan OCRs pages on several threads, each page with the passes
/// asked for, reports every page once, and stops at an OCR failure.
#[test]
fn verification_ocrs_pages_in_parallel_with_their_passes() {
    init();
    let pages: Vec<Page> =
        (0..7).map(|_| Page { width: 300.0, height: 300.0, rotate: 0, lines: &[(20.0, 200.0, "Notes")] }).collect();
    let bytes = build_pdf(&pages);
    let needles = [verify::Needle::new(0, "lia.ferri@example.org")];
    let asked: Vec<Passes> = (0..7).map(|i| if i % 3 == 0 { Passes::Full } else { Passes::One }).collect();
    let seen = std::sync::Mutex::new(Vec::new());
    let ocr = |img: &ivred::raster::Rgba, p: Passes| {
        seen.lock().unwrap().push((img.width, p));
        std::thread::sleep(std::time::Duration::from_millis(20));
        let page = OcrPage { language: "en-US".into(), lines: Vec::new(), passes: Vec::new(), unread: Vec::new() };
        Ok(page)
    };
    let mut done = Vec::new();
    let r = verify::check_pdf(&bytes, &needles, &asked, 3, ocr, |n| done.push(n)).unwrap();
    assert!(r.ocr_checked && r.findings.is_empty());
    assert_eq!(done, (1..=7).collect::<Vec<_>>());
    let seen = seen.into_inner().unwrap();
    assert_eq!(seen.len(), 7);
    let mut modes: Vec<Passes> = seen.iter().map(|s| s.1).collect();
    let mut want = asked.clone();
    let key = |p: &Passes| *p == Passes::One;
    modes.sort_by_key(key);
    want.sort_by_key(key);
    assert_eq!(modes, want);

    let failing = |_: &ivred::raster::Rgba, _| Err(OcrError::Failed("engine crashed".into()));
    let r = verify::check_pdf(&bytes, &needles, &asked, 3, failing, |_| ());
    assert!(matches!(r, Err(verify::VerifyError::Ocr(OcrError::Failed(_)))));
}

/// Pages drawn entirely from their text layer are re-scanned with one OCR
/// pass; pages with images (or anything else the layer doesn't explain) with
/// every pass.
#[test]
fn text_layer_pages_get_one_check_pass() {
    init();
    let registry = Registry::with_default_rules();
    let passes = |bytes: Vec<u8>| {
        let mut doc = Document::from_pdf("t.pdf".into(), zeroize::Zeroizing::new(bytes.clone()), 1);
        analyse::pdf_pages(&bytes, |i, r| {
            doc.set_page_scan(i, r, &registry, |_| true);
            true
        })
        .unwrap();
        doc.check_passes()
    };
    let text = "BT /F1 12 Tf 72 700 Td (Invoice 2024-117 for Lia Ferri) Tj ET\n";
    assert_eq!(passes(page_with(text)), [Passes::One]);
    let image = format!("{text}q 200 0 0 100 72 400 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x00\x7f\x7f\x00 EI Q\n");
    assert_eq!(passes(page_with(&image)), [Passes::Full]);
}

/// A ticked value on page 1 printed again on page 2, where no rule finds it,
/// is listed there as a ticked copy with its own box.
#[test]
fn copies_are_found_on_every_page() {
    init();
    let bytes = build_pdf(&[
        Page { width: 595.0, height: 842.0, rotate: 0, lines: &[(72.0, 700.0, "password: Kp9xL2vQ7mZt")] },
        Page { width: 595.0, height: 842.0, rotate: 0, lines: &[(72.0, 500.0, "Kp9xL2vQ7mZt")] },
    ]);
    let registry = Registry::with_default_rules();
    let scans = all_scans(&bytes);
    let mut doc = Document::from_pdf("a.pdf".into(), zeroize::Zeroizing::new(bytes.clone()), scans.len());
    for (i, s) in scans.into_iter().enumerate() {
        let none = OcrPage { language: String::new(), lines: Vec::new(), passes: Vec::new(), unread: Vec::new() };
        doc.set_page_scan(i, Ok((s, Ok(none))), &registry, |_| true);
    }
    let pw = doc.items.iter().position(|i| i.m.rule_id == "password").unwrap();
    assert_eq!(doc.items[pw].page, 0);
    let copies: Vec<_> = doc.items.iter().filter(|i| i.copy_of == Some(pw)).collect();
    assert_eq!(copies.len(), 1);
    assert!(copies[0].checked && copies[0].page == 1 && copies[0].boxes.len() == 1);
    assert_eq!(doc.matched_str(copies[0]), "Kp9xL2vQ7mZt");
    assert_eq!(doc.redaction_boxes_on(1, false).len(), 1);
}

/// When a PDF is first opened, low-confidence items (random-looking strings,
/// failed checksums) start unticked and normal matches (a URL) ticked, and
/// no unticked value gets a ticked copy.
#[test]
fn low_confidence_items_start_unticked_in_a_pdf() {
    use ivred::detect::Confidence;
    init();
    let bytes = build_pdf(&[Page {
        width: 595.0,
        height: 842.0,
        rotate: 0,
        lines: &[
            (72.0, 760.0, "Docs: https://example.org/docs?id=42"),
            (72.0, 730.0, "ref Xq7vL2pT9mRk4sWzA1bN8cYd for the build"),
            (72.0, 700.0, "Card 4111 1111 1111 1112"),
            (72.0, 670.0, "IBAN IT61 X054 2811 1010 0000 0123 456"),
            (72.0, 640.0, "again ref Xq7vL2pT9mRk4sWzA1bN8cYd"),
        ],
    }]);
    let registry = Registry::with_default_rules();
    let scans = all_scans(&bytes);
    let mut doc = Document::from_pdf("a.pdf".into(), zeroize::Zeroizing::new(bytes.clone()), scans.len());
    for (i, s) in scans.into_iter().enumerate() {
        let none = OcrPage { language: String::new(), lines: Vec::new(), passes: Vec::new(), unread: Vec::new() };
        doc.set_page_scan(i, Ok((s, Ok(none))), &registry, |_| true);
    }
    let all: Vec<_> =
        doc.items.iter().map(|i| (i.m.rule_id, doc.matched_str(i).to_string(), i.m.confidence, i.checked)).collect();
    let url = doc.items.iter().find(|i| i.m.rule_id == "url").unwrap_or_else(|| panic!("{all:#?}"));
    assert!(url.checked, "{all:#?}");
    for rule in ["entropy", "card", "iban"] {
        let low: Vec<_> = doc.items.iter().filter(|i| i.m.rule_id == rule).collect();
        assert!(!low.is_empty(), "no {rule} item: {all:#?}");
        for i in low {
            assert_eq!(i.m.confidence, Confidence::Low, "{all:#?}");
            assert!(!i.checked, "{rule} starts ticked: {all:#?}");
        }
    }
    assert_eq!(doc.items.iter().filter(|i| i.m.rule_id == "entropy").count(), 2, "{all:#?}");
    // Copies exist only of ticked values, never of the unticked ones.
    for c in doc.items.iter().filter(|i| i.copy_of.is_some()) {
        assert!(doc.items[c.copy_of.unwrap()].checked, "{all:#?}");
        assert_ne!(c.m.rule_id, "entropy", "{all:#?}");
    }
    // Only the ticked items are burned in: the URL (and anything high
    // confidence), never the random string.
    let ticked: Vec<_> = doc.items.iter().filter(|i| i.checked).map(|i| i.m.rule_id).collect();
    assert!(!ticked.contains(&"entropy") && !ticked.contains(&"card"), "{all:#?}");
}

/// Same for a PDF: My info saved after the PDF was read is found on the
/// pages already analysed, with boxes.
#[test]
fn my_info_added_after_opening_a_pdf_is_found_on_rescan() {
    use ivred::myinfo::{Entry, RULE_ID};
    init();
    let bytes = build_pdf(&[
        Page { width: 595.0, height: 842.0, rotate: 0, lines: &[(72.0, 700.0, "Conduttrice: Giulia Ferraresi")] },
        Page { width: 595.0, height: 842.0, rotate: 0, lines: &[(72.0, 500.0, "Email: giulia.ferraresi@example.com")] },
    ]);
    let scans = all_scans(&bytes);
    let mut doc = Document::from_pdf("a.pdf".into(), zeroize::Zeroizing::new(bytes.clone()), scans.len());
    for (i, s) in scans.into_iter().enumerate() {
        let none = OcrPage { language: String::new(), lines: Vec::new(), passes: Vec::new(), unread: Vec::new() };
        doc.set_page_scan(i, Ok((s, Ok(none))), &Registry::with_my_info(&[]), |_| true);
    }
    assert!(doc.items.iter().all(|i| i.m.rule_id != RULE_ID));
    let entries = [Entry::new("", "Giulia Ferraresi"), Entry::new("", "giulia.ferraresi@example.com")];
    doc.rescan(&Registry::with_my_info(&entries), |_| true);
    let mine: Vec<_> = doc.items.iter().filter(|i| i.m.rule_id == RULE_ID).collect();
    assert_eq!(mine.len(), 2);
    assert!(mine.iter().all(|i| i.checked && i.boxes.len() == 1));
    assert_eq!((mine[0].page, mine[1].page), (0, 1));
    assert_eq!(doc.redaction_boxes_on(0, false).len(), 1);
    assert_eq!(doc.redaction_boxes_on(1, false).len(), 1);
}
