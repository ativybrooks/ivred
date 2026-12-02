//! PDF reading through the pinned PDFium build. Needs `vendor/pdfium`
//! (run `tools/fetch_pdfium.ps1` once). The PDFs are written by hand here,
//! with made-up data, so PDFium is tested on files it did not produce.

use ivred::detect::{Registry, Source};
use ivred::pdf::{self, PdfError};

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
