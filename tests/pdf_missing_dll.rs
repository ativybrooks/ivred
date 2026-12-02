//! Without pdfium.dll ivred keeps working: PDF calls fail with a clear
//! message and images are still redacted. (Own test binary, so PDFium has
//! never been loaded in this process.)

mod common;

use ivred::pdf::{self, PdfError};

#[test]
fn missing_dll_disables_pdfs_only() {
    // Nothing is loaded until the first PDF call.
    assert!(pdf::loaded().is_none());

    let missing = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("no-such-dir").join("pdfium.dll");
    let err = pdf::init(Some(&missing)).unwrap_err();
    let PdfError::Unavailable(why) = &err else { panic!("{err:?}") };
    assert!(why.contains("was not found") && why.contains("Images and text files still work"), "{why}");
    assert!(err.to_string().starts_with("PDF support is unavailable"));

    // Every later PDF call reports the same error instead of panicking.
    assert_eq!(pdf::page_sizes(b"%PDF-1.7").unwrap_err(), err);
    assert_eq!(pdf::page_text(b"%PDF-1.7", 0).err(), Some(err.clone()));
    assert_eq!(pdf::loaded(), Some(Err(err)));

    common::image_redaction_still_works();
}
