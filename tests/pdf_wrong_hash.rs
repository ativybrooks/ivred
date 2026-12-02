//! A pdfium.dll that is not the pinned build is never loaded; PDFs are
//! disabled with a clear message and images are still redacted. (Own test
//! binary, so PDFium has never been loaded in this process.)

mod common;

use ivred::pdf::{self, PdfError};

#[test]
fn wrong_dll_is_refused_and_pdfs_are_disabled() {
    assert!(pdf::loaded().is_none());

    // Any file with another SHA-256 stands in for a different DLL.
    let impostor = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let err = pdf::init(Some(&impostor)).unwrap_err();
    let PdfError::Unavailable(why) = &err else { panic!("{err:?}") };
    assert!(why.contains("not the PDFium build") && why.contains(pdf::PDFIUM_VERSION), "{why}");
    assert!(why.contains("Images and text files still work"), "{why}");

    assert_eq!(pdf::render_page(b"%PDF-1.7", 0, 72.0).err(), Some(err.clone()));
    assert_eq!(pdf::loaded(), Some(Err(err)));

    common::image_redaction_still_works();
}
